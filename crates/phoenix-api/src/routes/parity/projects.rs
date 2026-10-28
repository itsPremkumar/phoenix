//! Project autonomy surfaces: perpetual loops, meta-compiler, self-config, RSI, AVO.
//!
//! Alpha exposes five long-running project capabilities that the frontend drives:
//! a perpetual loop (discover -> consolidate -> heartbeat), a meta-compiler that
//! versions and hot-swaps compiled bundles, a self-configuration profiler, an RSI
//! cycle counter and an AVO iteration ledger. Phoenix had none of these routes.
//!
//! What is durable here: the loop's lifecycle and heartbeat, every discovery and
//! consolidation, every compiled revision with its benchmark and activation history,
//! every inference and tuning, every RSI cycle and every AVO iteration - all in the
//! capability ledger, one record per project per capability, journalled per change.
//!
//! What is *not* claimed: these routes do not run a model to generate a bundle, an
//! inference or an RSI proposal. They own the planning state and its provenance.
//! Execution belongs to the engines (`phoenix-evolution`, `phoenix-brain`,
//! `phoenix-learning`); until a route is wired to one, the parity ledger marks the
//! capability "state-only" rather than "functional".
//!
//! Concurrency: every mutation is optimistic on the record version, and loop
//! transitions are guarded (`start` requires stopped, `heartbeat` requires running),
//! so two operators cannot fork a project's lifecycle.

use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_identity::Principal;
use phoenix_storage::capability_ledger::{CapabilityLedger, LedgerRecord};

use super::{
    bad, conflict, journal, ledger_for, load, map_error, mutate, mutate_with_state, new_id, ok,
    record_json, record_with_events_json, required_str,
};
use crate::AppState;

const PERPETUAL: &str = "project_perpetual";
const META: &str = "project_meta_compiler";
const SELF_CONFIG: &str = "project_self_config";
const RSI: &str = "project_rsi";
const AVO: &str = "project_avo";

/// The project autonomy routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/projects/{project_id}/perpetual/status",
            get(perpetual_status),
        )
        .route(
            "/api/projects/{project_id}/perpetual/start",
            post(perpetual_start),
        )
        .route(
            "/api/projects/{project_id}/perpetual/stop",
            post(perpetual_stop),
        )
        .route(
            "/api/projects/{project_id}/perpetual/heartbeat",
            post(perpetual_heartbeat),
        )
        .route(
            "/api/projects/{project_id}/perpetual/discover",
            post(perpetual_discover),
        )
        .route(
            "/api/projects/{project_id}/perpetual/consolidate",
            post(perpetual_consolidate),
        )
        .route(
            "/api/projects/{project_id}/perpetual/goals",
            get(perpetual_goals),
        )
        .route(
            "/api/projects/{project_id}/meta-compiler/compile",
            post(meta_compile),
        )
        .route(
            "/api/projects/{project_id}/meta-compiler/lineage",
            get(meta_lineage),
        )
        .route(
            "/api/projects/{project_id}/meta-compiler/benchmark",
            post(meta_benchmark),
        )
        .route(
            "/api/projects/{project_id}/meta-compiler/hotswap",
            post(meta_hotswap),
        )
        .route(
            "/api/projects/{project_id}/meta-compiler/rollback",
            post(meta_rollback),
        )
        .route(
            "/api/projects/{project_id}/self-config/status",
            get(self_config_status),
        )
        .route(
            "/api/projects/{project_id}/self-config/infer",
            post(self_config_infer),
        )
        .route(
            "/api/projects/{project_id}/self-config/tune",
            post(self_config_tune),
        )
        .route("/api/projects/{project_id}/rsi/cycle", post(rsi_cycle))
        .route("/api/projects/{project_id}/rsi/status", get(rsi_status))
        .route("/api/projects/{project_id}/avo/lineage", get(avo_lineage))
        .route(
            "/api/projects/{project_id}/perpetual/goals",
            get(perpetual_goals).post(add_perpetual_goal),
        )
        .route("/api/projects/{project_id}/avo/iterate", post(avo_iterate))
}

/// Load a project capability record, creating its documented initial state when absent.
async fn load_or_init(
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
    collection: &str,
    project_id: &str,
    state: &str,
    initial: Value,
) -> Result<LedgerRecord, Response> {
    for attempt in 0..2 {
        match ledger.get(collection, project_id).await.map_err(map_error)? {
            Some(record) => return Ok(record),
            None => match ledger
                .put(collection, project_id, state, initial.clone(), Some(0))
                .await
            {
                Ok(record) => return Ok(record),
                Err(phoenix_core::PhoenixError::Invalid(message))
                    if message.starts_with("version_conflict") && attempt == 0 =>
                {
                    continue;
                }
                Err(error) => return Err(map_error(error)),
            },
        }
    }
    Err(conflict(
        "the project capability record was created concurrently; retry the request",
    ))
}

fn entries(record: &LedgerRecord, key: &str) -> Vec<Value> {
    record
        .body
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn push(body: &mut Value, key: &str, entry: Value) {
    if !body.get(key).map(Value::is_array).unwrap_or(false) {
        body[key] = Value::Array(Vec::new());
    }
    body[key]
        .as_array_mut()
        .expect("array is ensured above")
        .push(entry);
}

fn perpetual_initial(project_id: &str) -> Value {
    json!({
        "project_id": project_id,
        "interval_seconds": 900,
        "started_at": Value::Null,
        "stopped_at": Value::Null,
        "heartbeat_at": Value::Null,
        "heartbeats": 0,
        "goals": [],
        "discoveries": [],
        "consolidations": [],
    })
}

async fn perpetual_status(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match load_or_init(
        &ledger,
        PERPETUAL,
        &project_id,
        "stopped",
        perpetual_initial(&project_id),
    )
    .await
    {
        Ok(record) => {
            let mut value = record_json(&record);
            value["running"] = json!(record.state == "running");
            value["discoveries"] = json!(entries(&record, "discoveries").len());
            value["consolidations"] = json!(entries(&record, "consolidations").len());
            value["goals"] = json!(entries(&record, "goals").len());
            ok(value)
        }
        Err(response) => response,
    }
}

async fn perpetual_start(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let interval = body
        .get("interval_seconds")
        .and_then(Value::as_i64)
        .unwrap_or(900);
    if interval < 30 {
        return bad("`interval_seconds` must be at least 30");
    }
    let goals: Vec<String> = body
        .get("goals")
        .and_then(Value::as_array)
        .map(|goals| {
            goals
                .iter()
                .filter_map(|goal| goal.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    if let Err(response) = load_or_init(
        &ledger,
        PERPETUAL,
        &project_id,
        "stopped",
        perpetual_initial(&project_id),
    )
    .await
    {
        return response;
    }
    let current = match load(&ledger, PERPETUAL, &project_id).await {
        Ok(current) => current,
        Err(response) => return response,
    };
    if current.state == "running" {
        return conflict("the perpetual loop is already running");
    }
    let started = match mutate_with_state(
        &ledger,
        PERPETUAL,
        &project_id,
        Some("running"),
        |value| {
            value["started_at"] = json!(crate::routes::iso_now());
            value["stopped_at"] = Value::Null;
            value["heartbeat_at"] = json!(crate::routes::iso_now());
            value["heartbeats"] = json!(1);
            value["interval_seconds"] = json!(interval);
            if !goals.is_empty() {
                let merged: Vec<Value> = goals.iter().map(|goal| json!({"title": goal, "state": "active"})).collect();
                value["goals"] = json!(merged);
            }
            Ok(())
        },
    )
    .await
    {
        Ok(started) => started,
        Err(response) => return response,
    };
    match journal(&ledger, PERPETUAL, &project_id, "perpetual_started",
        json!({"interval_seconds": interval, "goals": goals})).await
    {
        Ok(result) => ok(record_with_events_json(&result)),
        Err(response) => response,
    }
}

async fn perpetual_stop(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let reason = body.get("reason").and_then(Value::as_str).unwrap_or("operator request").to_owned();
    let current = match load(&ledger, PERPETUAL, &project_id).await {
        Ok(current) => current,
        Err(response) => return response,
    };
    if current.state != "running" {
        return conflict("the perpetual loop is not running");
    }
    if let Err(response) = mutate_with_state(&ledger, PERPETUAL, &project_id, Some("stopped"), |value| {
        value["stopped_at"] = json!(crate::routes::iso_now());
        value["stop_reason"] = json!(reason);
        Ok(())
    })
    .await
    {
        return response;
    }
    match journal(&ledger, PERPETUAL, &project_id, "perpetual_stopped", json!({"reason": reason})).await {
        Ok(result) => ok(record_with_events_json(&result)),
        Err(response) => response,
    }
}

async fn perpetual_heartbeat(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let note = body.get("note").and_then(Value::as_str).map(str::to_owned);
    let current = match load(&ledger, PERPETUAL, &project_id).await {
        Ok(current) => current,
        Err(response) => return response,
    };
    if current.state != "running" {
        return conflict("heartbeat requires a running perpetual loop; start it first");
    }
    let mut beats = 0i64;
    let updated = match mutate(&ledger, PERPETUAL, &project_id, |value| {
        beats = value.get("heartbeats").and_then(Value::as_i64).unwrap_or(0) + 1;
        value["heartbeats"] = json!(beats);
        value["heartbeat_at"] = json!(crate::routes::iso_now());
        if let Some(note) = &note {
            push(value, "heartbeat_notes", json!({"note": note, "at": crate::routes::iso_now()}));
        }
        Ok(())
    })
    .await
    {
        Ok(updated) => updated,
        Err(response) => return response,
    };
    let _ = journal(&ledger, PERPETUAL, &project_id, "perpetual_heartbeat",
        json!({"beats": beats, "note": note})).await;
    ok(record_json(&updated))
}
async fn perpetual_discover(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let note = match required_str(&body, "note") {
        Ok(note) => note,
        Err(response) => return response,
    };
    let source = body.get("source").and_then(Value::as_str).unwrap_or("operator").to_owned();
    let current = match load(&ledger, PERPETUAL, &project_id).await {
        Ok(current) => current,
        Err(response) => return response,
    };
    if current.state != "running" {
        return conflict("discovery requires a running perpetual loop");
    }
    let discovery_id = new_id("disc");
    let entry = json!({
        "id": discovery_id,
        "note": note,
        "source": source,
        "state": "open",
        "at": crate::routes::iso_now(),
    });
    let updated = match mutate(&ledger, PERPETUAL, &project_id, |value| {
        push(value, "discoveries", entry.clone());
        Ok(())
    })
    .await
    {
        Ok(updated) => updated,
        Err(response) => return response,
    };
    let _ = journal(&ledger, PERPETUAL, &project_id, "perpetual_discovery",
        json!({"discovery_id": discovery_id, "source": source})).await;
    ok(record_json(&updated))
}

async fn perpetual_consolidate(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let note = body.get("note").and_then(Value::as_str).map(str::to_owned);
    let current = match load(&ledger, PERPETUAL, &project_id).await {
        Ok(current) => current,
        Err(response) => return response,
    };
    if current.state != "running" {
        return conflict("consolidation requires a running perpetual loop");
    }
    let mut consolidated = 0usize;
    let consolidation_id = new_id("cons");
    let updated = match mutate(&ledger, PERPETUAL, &project_id, |value| {
        if let Some(discoveries) = value.get_mut("discoveries").and_then(Value::as_array_mut) {
            for discovery in discoveries {
                if discovery.get("state").and_then(Value::as_str) == Some("open") {
                    discovery["state"] = json!("consolidated");
                    discovery["consolidated_at"] = json!(crate::routes::iso_now());
                    consolidated += 1;
                }
            }
        }
        push(
            value,
            "consolidations",
            json!({
                "id": consolidation_id,
                "note": note,
                "discoveries": consolidated,
                "at": crate::routes::iso_now(),
            }),
        );
        Ok(())
    })
    .await
    {
        Ok(updated) => updated,
        Err(response) => return response,
    };
    let _ = journal(&ledger, PERPETUAL, &project_id, "perpetual_consolidation",
        json!({"consolidation_id": consolidation_id, "discoveries": consolidated})).await;
    let mut value = record_json(&updated);
    value["consolidated"] = json!(consolidated);
    ok(value)
}

async fn perpetual_goals(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match load_or_init(
        &ledger,
        PERPETUAL,
        &project_id,
        "stopped",
        perpetual_initial(&project_id),
    )
    .await
    {
        Ok(record) => ok(json!({
            "project_id": project_id,
            "running": record.state == "running",
            "goals": entries(&record, "goals"),
        })),
        Err(response) => response,
    }
}

fn meta_initial(project_id: &str) -> Value {
    json!({
        "project_id": project_id,
        "active_revision": Value::Null,
        "next_revision": 1,
        "revisions": [],
        "benchmarks": [],
        "hotswaps": [],
    })
}

async fn meta_compile(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Err(response) = load_or_init(&ledger, META, &project_id, "uncompiled", meta_initial(&project_id)).await {
        return response;
    }
    let bundle = body.get("bundle").cloned().unwrap_or(Value::Null);
    let label = body.get("label").and_then(Value::as_str).map(str::to_owned);
    let mut revision = 0i64;
    let updated = match mutate_with_state(&ledger, META, &project_id, Some("compiled"), |value| {
        revision = value.get("next_revision").and_then(Value::as_i64).unwrap_or(1);
        value["next_revision"] = json!(revision + 1);
        push(
            value,
            "revisions",
            json!({
                "revision": revision,
                "label": label,
                "bundle": bundle,
                "state": "compiled",
                "compiled_at": crate::routes::iso_now(),
            }),
        );
        Ok(())
    })
    .await
    {
        Ok(updated) => updated,
        Err(response) => return response,
    };
    let _ = journal(&ledger, META, &project_id, "meta_compiled", json!({"revision": revision})).await;
    let mut value = record_json(&updated);
    value["compiled_revision"] = json!(revision);
    ok(value)
}

async fn meta_lineage(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match load_or_init(&ledger, META, &project_id, "uncompiled", meta_initial(&project_id)).await {
        Ok(record) => ok(json!({
            "project_id": project_id,
            "active_revision": record.body.get("active_revision").cloned().unwrap_or(Value::Null),
            "revisions": entries(&record, "revisions"),
            "benchmarks": entries(&record, "benchmarks"),
            "hotswaps": entries(&record, "hotswaps"),
        })),
        Err(response) => response,
    }
}

async fn meta_benchmark(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let revision = match body.get("revision").and_then(Value::as_i64) {
        Some(revision) => revision,
        None => return bad("`revision` is required"),
    };
    let score = match body.get("score").and_then(Value::as_f64) {
        Some(score) => score,
        None => return bad("`score` is required"),
    };
    let record = match load_or_init(&ledger, META, &project_id, "uncompiled", meta_initial(&project_id)).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let known = record
        .body
        .get("revisions")
        .and_then(Value::as_array)
        .map(|revisions| {
            revisions
                .iter()
                .any(|entry| entry.get("revision").and_then(Value::as_i64) == Some(revision))
        })
        .unwrap_or(false);
    if !known {
        return bad(format!("revision {revision} has not been compiled"));
    }
    let updated = match mutate(&ledger, META, &project_id, |value| {
        push(
            value,
            "benchmarks",
            json!({
                "revision": revision,
                "score": score,
                "detail": body.get("detail").cloned().unwrap_or(Value::Null),
                "at": crate::routes::iso_now(),
            }),
        );
        Ok(())
    })
    .await
    {
        Ok(updated) => updated,
        Err(response) => return response,
    };
    let _ = journal(&ledger, META, &project_id, "meta_benchmarked",
        json!({"revision": revision, "score": score})).await;
    ok(record_json(&updated))
}

async fn meta_hotswap(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let revision = match body.get("revision").and_then(Value::as_i64) {
        Some(revision) => revision,
        None => return bad("`revision` is required"),
    };
    let record = match load_or_init(&ledger, META, &project_id, "uncompiled", meta_initial(&project_id)).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let benchmarked = record
        .body
        .get("benchmarks")
        .and_then(Value::as_array)
        .map(|benchmarks| {
            benchmarks
                .iter()
                .any(|entry| entry.get("revision").and_then(Value::as_i64) == Some(revision))
        })
        .unwrap_or(false);
    if !benchmarked {
        return conflict("hotswap requires a benchmark for the target revision");
    }
    let updated = match mutate(&ledger, META, &project_id, |value| {
        value["active_revision"] = json!(revision);
        push(
            value,
            "hotswaps",
            json!({"revision": revision, "at": crate::routes::iso_now()}),
        );
        Ok(())
    })
    .await
    {
        Ok(updated) => updated,
        Err(response) => return response,
    };
    let _ = journal(&ledger, META, &project_id, "meta_hotswapped", json!({"revision": revision})).await;
    ok(record_json(&updated))
}

async fn meta_rollback(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let target = match body.get("to_revision").and_then(Value::as_i64) {
        Some(target) => target,
        None => return bad("`to_revision` is required"),
    };
    let record = match load_or_init(&ledger, META, &project_id, "uncompiled", meta_initial(&project_id)).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let known = record
        .body
        .get("revisions")
        .and_then(Value::as_array)
        .map(|revisions| {
            revisions
                .iter()
                .any(|entry| entry.get("revision").and_then(Value::as_i64) == Some(target))
        })
        .unwrap_or(false);
    if !known {
        return bad(format!("revision {target} has never been compiled"));
    }
    let updated = match mutate(&ledger, META, &project_id, |value| {
        value["active_revision"] = json!(target);
        push(
            value,
            "hotswaps",
            json!({"revision": target, "rollback": true, "at": crate::routes::iso_now()}),
        );
        Ok(())
    })
    .await
    {
        Ok(updated) => updated,
        Err(response) => return response,
    };
    let _ = journal(&ledger, META, &project_id, "meta_rolled_back", json!({"revision": target})).await;
    ok(record_json(&updated))
}
fn self_config_initial(project_id: &str) -> Value {
    json!({
        "project_id": project_id,
        "profile": {},
        "inferences": [],
        "tunings": [],
        "tune_version": 0,
    })
}

async fn self_config_status(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match load_or_init(
        &ledger,
        SELF_CONFIG,
        &project_id,
        "observed",
        self_config_initial(&project_id),
    )
    .await
    {
        Ok(record) => ok(json!({
            "project_id": project_id,
            "state": record.state,
            "version": record.version,
            "profile": record.body.get("profile").cloned().unwrap_or_else(|| json!({})),
            "tune_version": record.body.get("tune_version").cloned().unwrap_or(json!(0)),
            "inferences": entries(&record, "inferences").len(),
            "tunings": entries(&record, "tunings").len(),
        })),
        Err(response) => response,
    }
}

async fn self_config_infer(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let observation = match required_str(&body, "observation") {
        Ok(observation) => observation,
        Err(response) => return response,
    };
    let mut proposal = body.get("proposal").cloned().unwrap_or_else(|| json!({}));
    if !proposal.is_object() {
        return bad("`proposal` must be an object of profile keys");
    }
    let inference_id = new_id("infer");
    if let Err(response) = load_or_init(
        &ledger,
        SELF_CONFIG,
        &project_id,
        "observed",
        self_config_initial(&project_id),
    )
    .await
    {
        return response;
    }
    let updated = match mutate(&ledger, SELF_CONFIG, &project_id, |value| {
        push(
            value,
            "inferences",
            json!({
                "id": inference_id,
                "observation": observation,
                "proposal": proposal,
                "state": "proposed",
                "at": crate::routes::iso_now(),
            }),
        );
        Ok(())
    })
    .await
    {
        Ok(updated) => updated,
        Err(response) => return response,
    };
    let _ = journal(&ledger, SELF_CONFIG, &project_id, "self_config_inference",
        json!({"inference_id": inference_id})).await;
    let mut value = record_json(&updated);
    value["inference_id"] = json!(inference_id);
    ok(value)
}

async fn self_config_tune(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let key = match required_str(&body, "key") {
        Ok(key) => key,
        Err(response) => return response,
    };
    let value_json = body.get("value").cloned().unwrap_or(Value::Null);
    if value_json.is_null() {
        return bad("`value` is required");
    }
    let reason = body.get("reason").and_then(Value::as_str).map(str::to_owned);
    if let Err(response) = load_or_init(
        &ledger,
        SELF_CONFIG,
        &project_id,
        "observed",
        self_config_initial(&project_id),
    )
    .await
    {
        return response;
    }
    let mut applied_version = 0i64;
    let updated = match mutate_with_state(&ledger, SELF_CONFIG, &project_id, Some("tuned"), |current| {
        applied_version = current.get("tune_version").and_then(Value::as_i64).unwrap_or(0) + 1;
        current["tune_version"] = json!(applied_version);
        if !current.get("profile").map(Value::is_object).unwrap_or(false) {
            current["profile"] = json!({});
        }
        current["profile"][&key] = value_json.clone();
        push(
            current,
            "tunings",
            json!({
                "version": applied_version,
                "key": key,
                "value": value_json,
                "reason": reason,
                "at": crate::routes::iso_now(),
            }),
        );
        Ok(())
    })
    .await
    {
        Ok(updated) => updated,
        Err(response) => return response,
    };
    let _ = journal(&ledger, SELF_CONFIG, &project_id, "self_config_tuned",
        json!({"key": key, "version": applied_version})).await;
    let mut value = record_json(&updated);
    value["tune_version"] = json!(applied_version);
    ok(value)
}

fn rsi_initial(project_id: &str) -> Value {
    json!({"project_id": project_id, "cycles": [], "next_step": 1})
}

async fn rsi_cycle(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let signal = body.get("signal").and_then(Value::as_str).map(str::to_owned);
    let metric = body.get("metric").and_then(Value::as_f64);
    if let Err(response) = load_or_init(&ledger, RSI, &project_id, "idle", rsi_initial(&project_id)).await {
        return response;
    }
    let mut step = 0i64;
    let updated = match mutate(&ledger, RSI, &project_id, |value| {
        step = value.get("next_step").and_then(Value::as_i64).unwrap_or(1);
        value["next_step"] = json!(step + 1);
        push(
            value,
            "cycles",
            json!({
                "step": step,
                "signal": signal,
                "metric": metric,
                "state": "recorded",
                "at": crate::routes::iso_now(),
            }),
        );
        Ok(())
    })
    .await
    {
        Ok(updated) => updated,
        Err(response) => return response,
    };
    let _ = journal(&ledger, RSI, &project_id, "rsi_cycle", json!({"step": step, "metric": metric})).await;
    let mut value = record_json(&updated);
    value["step"] = json!(step);
    ok(value)
}

fn avo_initial(project_id: &str) -> Value {
    json!({"project_id": project_id, "iterations": [], "next_iteration": 1, "best_score": Value::Null})
}

async fn avo_iterate(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let objective = body.get("objective").and_then(Value::as_str).map(str::to_owned);
    let score = body.get("score").and_then(Value::as_f64);
    let mutation = body.get("mutation").cloned().unwrap_or(Value::Null);
    if let Err(response) = load_or_init(&ledger, AVO, &project_id, "idle", avo_initial(&project_id)).await {
        return response;
    }
    let mut iteration = 0i64;
    let mut improved = false;
    let updated = match mutate(&ledger, AVO, &project_id, |value| {
        iteration = value.get("next_iteration").and_then(Value::as_i64).unwrap_or(1);
        value["next_iteration"] = json!(iteration + 1);
        let best = value.get("best_score").and_then(Value::as_f64);
        improved = match (score, best) {
            (Some(score), Some(best)) => score > best,
            (Some(_), None) => true,
            _ => false,
        };
        if improved {
            if let Some(score) = score {
                value["best_score"] = json!(score);
            }
        }
        push(
            value,
            "iterations",
            json!({
                "iteration": iteration,
                "objective": objective,
                "score": score,
                "mutation": mutation,
                "improved": improved,
                "at": crate::routes::iso_now(),
            }),
        );
        Ok(())
    })
    .await
    {
        Ok(updated) => updated,
        Err(response) => return response,
    };
    let _ = journal(&ledger, AVO, &project_id, "avo_iteration",
        json!({"iteration": iteration, "score": score, "improved": improved})).await;
    let mut value = record_json(&updated);
    value["iteration"] = json!(iteration);
    value["improved"] = json!(improved);
    ok(value)
}
async fn rsi_status(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match load_or_init(&ledger, RSI, &project_id, "idle", rsi_initial(&project_id)).await {
        Ok(record) => {
            let cycles = entries(&record, "cycles");
            let latest = cycles.last().cloned().unwrap_or(Value::Null);
            let best = cycles
                .iter()
                .filter_map(|cycle| cycle.get("metric").and_then(Value::as_f64))
                .fold(None::<f64>, |best, metric| match best {
                    Some(best) if best >= metric => Some(best),
                    _ => Some(metric),
                });
            ok(json!({
                "project_id": project_id,
                "state": record.state,
                "cycles": cycles.len(),
                "next_step": record.body.get("next_step").cloned().unwrap_or(json!(1)),
                "latest": latest,
                "best_metric": best,
            }))
        }
        Err(response) => response,
    }
}

async fn avo_lineage(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match load_or_init(&ledger, AVO, &project_id, "idle", avo_initial(&project_id)).await {
        Ok(record) => {
            let iterations = entries(&record, "iterations");
            let improving = iterations
                .iter()
                .filter(|iteration| iteration.get("improved").and_then(Value::as_bool) == Some(true))
                .count();
            ok(json!({
                "project_id": project_id,
                "iterations": iterations,
                "count": iterations.len(),
                "improving": improving,
                "best_score": record.body.get("best_score").cloned().unwrap_or(Value::Null),
            }))
        }
        Err(response) => response,
    }
}

async fn add_perpetual_goal(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let title = match required_str(&body, "title") {
        Ok(title) => title,
        Err(response) => return response,
    };
    if let Err(response) = load_or_init(
        &ledger,
        PERPETUAL,
        &project_id,
        "stopped",
        perpetual_initial(&project_id),
    )
    .await
    {
        return response;
    }
    let goal_id = new_id("goal");
    match mutate(&ledger, PERPETUAL, &project_id, |current| {
        push(
            current,
            "goals",
            json!({"id": goal_id, "title": title, "state": "active", "added_at": crate::routes::iso_now()}),
        );
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(&ledger, PERPETUAL, &project_id, "perpetual_goal_added",
                json!({"goal_id": goal_id})).await;
            let goals = entries(&record, "goals");
            created(json!({"goal_id": goal_id, "goals": goals}))
        }
        Err(response) => response,
    }
}