use std::collections::{BTreeMap, HashSet};

use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_security::identity::{Action, Permission, Principal, Resource, Role};
use phoenix_storage_surrealdb::capability_ledger::{CapabilityLedger, LedgerRecord};

use super::{
    bad, conflict, created, journal, ledger_for, load, map_error, mutate, new_id, not_found, ok,
    record_json, record_with_events_json, require_state, required_str,
};
use crate::AppState;

const BUNDLES: &str = "harness_bundle";
const CANDIDATES: &str = "harness_candidate";
const EXPERIENCES: &str = "harness_experience";
const RUNS: &str = "harness_run_control";
const ACTIVE: &str = "harness_active";
const ACTIVE_ID: &str = "active";

#[derive(Debug, Default, Deserialize)]
struct ExperienceListQuery {
    #[serde(default)]
    task_type: String,
    #[serde(default)]
    scope: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    domain_tag: Vec<String>,
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Debug, Default, Deserialize)]
struct ExperienceMaintenanceRequest {
    #[serde(default)]
    apply: bool,
}

/// Query accepted by `GET /api/harness/runs`.
///
/// The ledger-backed surface can only page; richer filters belong to a typed
/// harness repository, which this composition does not have.
#[derive(Debug, Default, Deserialize)]
struct RunListQuery {
    #[serde(default)]
    limit: Option<usize>,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/harness/status", get(status))
        .route(
            "/api/harness/bundles",
            get(list_bundles).post(create_bundle),
        )
        .route("/api/harness/promotions", get(list_promotions))
        .route(
            "/api/harness/candidates/{candidate_id}/approve",
            post(approve_candidate),
        )
        .route(
            "/api/harness/candidates/{candidate_id}/reject",
            post(reject_candidate),
        )
        .route(
            "/api/harness/experiences/{experience_id}",
            get(get_experience),
        )
        .route("/api/harness/runs/{run_id}/cancel", post(cancel_run))
        .route("/api/harness/runs/{run_id}/resume", post(resume_run))
        .route("/api/harness/active/{bundle_id}/activate", post(activate))
        .route("/api/harness/active/{bundle_id}/rollback", post(rollback))
        .route("/api/harness/runs", get(list_runs).post(create_run))
        .route("/api/harness/runs/{run_id}", get(get_run))
        .route("/api/harness/runs/{run_id}/events", get(run_events))
        .route("/api/harness/bundles/{bundle_id}", get(get_bundle))
        .route("/api/harness/bundles/{bundle_id}/diff", get(diff_bundle))
        .route("/api/harness/experiences", get(list_experiences))
        .route(
            "/api/harness/experiences/maintain",
            post(maintain_experiences),
        )
        .route("/api/harness/budgets", get(budgets))
        .route("/api/harness/{*rest}", get(unknown_surface))
}

const BUDGET: &str = "harness_budget";
const BUDGET_ID: &str = "budget";

fn active_initial() -> Value {
    json!({"active": Value::Null, "history": []})
}

async fn status(State(state): State<AppState>, principal: Principal) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for collection in [BUNDLES, CANDIDATES, EXPERIENCES, RUNS] {
        match ledger.list(collection, None, 500).await {
            Ok(rows) => {
                counts.insert(collection.to_owned(), rows.len());
            }
            Err(error) => return map_error(error),
        }
    }
    let active = match ledger.get(ACTIVE, ACTIVE_ID).await {
        Ok(Some(record)) => record.body.get("active").cloned().unwrap_or(Value::Null),
        Ok(None) => Value::Null,
        Err(error) => return map_error(error),
    };
    ok(json!({
        "backend": "surrealdb",
        "counts": counts,
        "active_bundle": active,
    }))
}

async fn list_bundles(State(state): State<AppState>, principal: Principal) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    match ledger.list(BUNDLES, None, 200).await {
        Ok(bundles) => {
            let rows: Vec<Value> = bundles.iter().map(record_json).collect();
            ok(json!({"bundles": rows, "count": rows.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn create_bundle(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let label = match required_str(&body, "label") {
        Ok(label) => label,
        Err(response) => return response,
    };
    let id = new_id("bundle");
    let bundle = json!({
        "label": label,
        "contents": body.get("contents").cloned().unwrap_or(Value::Null),
        "notes": body.get("notes").cloned().unwrap_or(Value::Null),
    });
    match ledger.put(BUNDLES, &id, "draft", bundle, Some(0)).await {
        Ok(record) => {
            let _ = journal(
                &ledger,
                BUNDLES,
                &id,
                "bundle_created",
                json!({"label": label}),
            )
            .await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn list_promotions(State(state): State<AppState>, principal: Principal) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let promoted = match ledger.list(BUNDLES, Some("promoted"), 200).await {
        Ok(rows) => rows,
        Err(error) => return map_error(error),
    };
    let active = match ledger.get(ACTIVE, ACTIVE_ID).await {
        Ok(Some(record)) => record.body,
        Ok(None) => active_initial(),
        Err(error) => return map_error(error),
    };
    let rows: Vec<Value> = promoted.iter().map(record_json).collect();
    ok(json!({
        "promotions": rows,
        "count": rows.len(),
        "active": active.get("active").cloned().unwrap_or(Value::Null),
        "history": active.get("history").cloned().unwrap_or_else(|| json!([])),
    }))
}

async fn load_active(ledger: &std::sync::Arc<dyn CapabilityLedger>) -> Result<Value, Response> {
    match ledger.get(ACTIVE, ACTIVE_ID).await.map_err(map_error)? {
        Some(record) => Ok(record.body),
        None => Ok(active_initial()),
    }
}

async fn write_active(
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
    body: Value,
) -> Result<(), Response> {
    let current = ledger.get(ACTIVE, ACTIVE_ID).await.map_err(map_error)?;
    match current {
        Some(record) => {
            ledger
                .put(ACTIVE, ACTIVE_ID, "active", body, Some(record.version))
                .await
                .map_err(map_error)?;
        }
        None => {
            ledger
                .put(ACTIVE, ACTIVE_ID, "active", body, Some(0))
                .await
                .map_err(map_error)?;
        }
    }
    Ok(())
}

async fn approve_candidate(
    State(state): State<AppState>,
    principal: Principal,
    Path(candidate_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let candidate = match load(&ledger, CANDIDATES, &candidate_id).await {
        Ok(candidate) => candidate,
        Err(response) => return response,
    };
    if let Err(response) = require_state(&candidate, &["pending"]) {
        return response;
    }
    let approver = body
        .get("approver")
        .and_then(Value::as_str)
        .unwrap_or("operator")
        .to_owned();
    let bundle_id = candidate
        .body
        .get("bundle_id")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let updated = match mutate(&ledger, CANDIDATES, &candidate_id, |current| {
        current["state"] = json!("approved");
        current["approver"] = json!(approver);
        current["approved_at"] = json!(crate::routes::iso_now());
        Ok(())
    })
    .await
    {
        Ok(updated) => updated,
        Err(response) => return response,
    };
    let mut promoted = Value::Null;
    if let Some(bundle_id) = &bundle_id {
        if let Ok(bundle) = load(&ledger, BUNDLES, bundle_id).await {
            let _ = mutate_with_state_for_bundle(&ledger, bundle_id, &bundle).await;
            let mut active = match load_active(&ledger).await {
                Ok(active) => active,
                Err(response) => return response,
            };
            let previous = active.get("active").cloned().unwrap_or(Value::Null);
            if !previous.is_null() {
                if !active.get("history").map(Value::is_array).unwrap_or(false) {
                    active["history"] = json!([]);
                }
                active["history"]
                    .as_array_mut()
                    .expect("array is ensured above")
                    .push(json!({"bundle_id": previous, "replaced_by": bundle_id, "at": crate::routes::iso_now()}));
            }
            active["active"] = json!(bundle_id);
            if let Err(response) = write_active(&ledger, active).await {
                return response;
            }
            promoted = json!(bundle_id);
        }
    }
    let _ = journal(
        &ledger,
        CANDIDATES,
        &candidate_id,
        "candidate_approved",
        json!({"approver": approver, "promoted": promoted}),
    )
    .await;
    let events = match ledger.events(CANDIDATES, &candidate_id, 0, 100).await {
        Ok(events) => events,
        Err(error) => return map_error(error),
    };
    let mut value = record_json(&updated);
    value["events"] = json!(events.iter().map(super::event_json).collect::<Vec<_>>());
    value["promoted"] = promoted;
    ok(value)
}

async fn mutate_with_state_for_bundle(
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
    bundle_id: &str,
    bundle: &phoenix_storage_surrealdb::capability_ledger::LedgerRecord,
) -> Result<(), Response> {
    ledger
        .put(
            BUNDLES,
            bundle_id,
            "promoted",
            bundle.body.clone(),
            Some(bundle.version),
        )
        .await
        .map_err(map_error)?;
    let _ = journal(ledger, BUNDLES, bundle_id, "bundle_promoted", json!({})).await;
    Ok(())
}

async fn reject_candidate(
    State(state): State<AppState>,
    principal: Principal,
    Path(candidate_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let candidate = match load(&ledger, CANDIDATES, &candidate_id).await {
        Ok(candidate) => candidate,
        Err(response) => return response,
    };
    if let Err(response) = require_state(&candidate, &["pending"]) {
        return response;
    }
    let reason = body
        .get("reason")
        .and_then(Value::as_str)
        .map(str::to_owned);
    match mutate(&ledger, CANDIDATES, &candidate_id, |current| {
        current["state"] = json!("rejected");
        current["rejected_reason"] = json!(reason);
        current["rejected_at"] = json!(crate::routes::iso_now());
        Ok(())
    })
    .await
    {
        Ok(updated) => {
            let _ = journal(
                &ledger,
                CANDIDATES,
                &candidate_id,
                "candidate_rejected",
                json!({"reason": reason}),
            )
            .await;
            ok(record_json(&updated))
        }
        Err(response) => response,
    }
}

async fn get_experience(
    State(state): State<AppState>,
    principal: Principal,
    Path(experience_id): Path<String>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    match load(&ledger, EXPERIENCES, &experience_id).await {
        Ok(record) => {
            let events = ledger
                .events(EXPERIENCES, &experience_id, 0, 100)
                .await
                .map_err(map_error);
            match events {
                Ok(events) => {
                    let now = crate::routes::iso_now();
                    let metadata = experience_projection(&record, &now);
                    let staleness = experience_staleness(&metadata, &now);
                    let markdown = record
                        .body
                        .get("markdown")
                        .and_then(Value::as_str)
                        .or_else(|| record.body.get("lesson").and_then(Value::as_str));
                    let redactor = phoenix_security::Redactor::new();
                    let clean_markdown = markdown.map(|markdown| redactor.redact(markdown));
                    let mut redactions = Vec::new();
                    if clean_markdown.as_deref() != markdown {
                        redactions.push("markdown: secret-like content redacted".to_owned());
                    }
                    let clean_metadata = redactor.redact_json(&metadata);
                    if clean_metadata != metadata {
                        redactions.push("metadata: secret-like content redacted".to_owned());
                    }
                    let raw_events = events.iter().map(super::event_json).collect::<Vec<_>>();
                    let clean_events = raw_events
                        .iter()
                        .map(|event| redactor.redact_json(event))
                        .collect::<Vec<_>>();
                    if clean_events != raw_events {
                        redactions.push("events: secret-like content redacted".to_owned());
                    }
                    ok(json!({
                        "metadata": clean_metadata,
                        "markdown": clean_markdown,
                        "staleness": staleness,
                        "redactions": redactions,
                        "events": clean_events,
                    }))
                }
                Err(response) => response,
            }
        }
        Err(response) => response,
    }
}

async fn cancel_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let reason = body
        .get("reason")
        .and_then(Value::as_str)
        .unwrap_or("operator request")
        .to_owned();
    let existing = match ledger.get(RUNS, &run_id).await {
        Ok(existing) => existing,
        Err(error) => return map_error(error),
    };
    let body_value = match &existing {
        Some(record) => {
            if record.state == "cancelled" {
                return ok(json!({"run_id": run_id, "state": "cancelled", "changed": false}));
            }
            let mut value = record.body.clone();
            value["cancel_reason"] = json!(reason);
            value["cancelled_at"] = json!(crate::routes::iso_now());
            value
        }
        None => json!({
            "run_id": run_id,
            "cancel_reason": reason,
            "cancelled_at": crate::routes::iso_now(),
        }),
    };
    let version = existing.as_ref().map(|record| record.version);
    match ledger
        .put(RUNS, &run_id, "cancelled", body_value, version)
        .await
    {
        Ok(_) => match journal(
            &ledger,
            RUNS,
            &run_id,
            "run_cancel_requested",
            json!({"reason": reason}),
        )
        .await
        {
            Ok(result) => ok(record_with_events_json(&result)),
            Err(response) => response,
        },
        Err(error) => map_error(error),
    }
}

async fn resume_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let existing = match load(&ledger, RUNS, &run_id).await {
        Ok(existing) => existing,
        Err(response) => return response,
    };
    if existing.state != "cancelled" {
        return conflict("only a cancelled run control record can be resumed");
    }
    match ledger
        .put(
            RUNS,
            &run_id,
            "resumed",
            existing.body.clone(),
            Some(existing.version),
        )
        .await
    {
        Ok(_) => match journal(&ledger, RUNS, &run_id, "run_resumed", json!({})).await {
            Ok(result) => ok(record_with_events_json(&result)),
            Err(response) => response,
        },
        Err(error) => map_error(error),
    }
}

async fn activate(
    State(state): State<AppState>,
    principal: Principal,
    Path(bundle_id): Path<String>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    if let Err(response) = load(&ledger, BUNDLES, &bundle_id).await {
        return response;
    }
    let mut active = match load_active(&ledger).await {
        Ok(active) => active,
        Err(response) => return response,
    };
    let previous = active.get("active").cloned().unwrap_or(Value::Null);
    if previous.as_str() == Some(bundle_id.as_str()) {
        return ok(json!({"active": bundle_id, "changed": false}));
    }
    if !previous.is_null() {
        if !active.get("history").map(Value::is_array).unwrap_or(false) {
            active["history"] = json!([]);
        }
        active["history"]
            .as_array_mut()
            .expect("array is ensured above")
            .push(json!({"bundle_id": previous, "replaced_by": bundle_id, "at": crate::routes::iso_now()}));
    }
    active["active"] = json!(bundle_id);
    if let Err(response) = write_active(&ledger, active).await {
        return response;
    }
    let _ = journal(
        &ledger,
        ACTIVE,
        ACTIVE_ID,
        "bundle_activated",
        json!({"bundle_id": bundle_id}),
    )
    .await;
    ok(json!({"active": bundle_id, "previous": previous}))
}

async fn rollback(
    State(state): State<AppState>,
    principal: Principal,
    Path(bundle_id): Path<String>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let mut active = match load_active(&ledger).await {
        Ok(active) => active,
        Err(response) => return response,
    };
    let history = active
        .get("history")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let previous = history
        .iter()
        .rev()
        .find(|entry| entry.get("replaced_by").and_then(Value::as_str) == Some(bundle_id.as_str()))
        .and_then(|entry| entry.get("bundle_id").and_then(Value::as_str))
        .map(str::to_owned);
    let Some(previous) = previous else {
        return bad(format!("no rollback target recorded for `{bundle_id}`"));
    };
    active["active"] = json!(previous);
    active["history"] = json!(history);
    if let Err(response) = write_active(&ledger, active).await {
        return response;
    }
    let _ = journal(
        &ledger,
        ACTIVE,
        ACTIVE_ID,
        "bundle_rolled_back",
        json!({"from": bundle_id, "to": previous}),
    )
    .await;
    ok(json!({"active": previous, "rolled_back_from": bundle_id}))
}

async fn unknown_surface(Path(rest): Path<String>) -> Response {
    not_found(format!("harness surface `/api/harness/{rest}`"))
}

/// Project one run-control ledger record onto the timeline row shape.
///
/// The ledger record is the authority for identity, stage and timestamps; the
/// stored body is spread underneath so no field the record carries is lost.
fn run_row_json(record: &LedgerRecord) -> Value {
    let mut row = if record.body.is_object() {
        record.body.clone()
    } else {
        json!({})
    };
    if let Some(object) = row.as_object_mut() {
        object.insert("run_id".to_owned(), json!(record.record_id));
        object.insert("stage".to_owned(), json!(record.state));
        object.insert("created_at".to_owned(), json!(record.created_at));
        object.insert("updated_at".to_owned(), json!(record.updated_at));
        object.insert("version".to_owned(), json!(record.version));
    }
    row
}

async fn list_runs(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<RunListQuery>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    match ledger.list(RUNS, None, 500).await {
        Ok(mut records) => {
            records.sort_by(|left, right| {
                right
                    .updated_at
                    .cmp(&left.updated_at)
                    .then_with(|| right.record_id.cmp(&left.record_id))
            });
            let complete = records.len() < 500;
            let total = records.len();
            records.truncate(limit);
            let rows = records.iter().map(run_row_json).collect::<Vec<_>>();
            ok(json!({
                "runs": rows,
                "unreadable": [],
                "complete": complete,
                "total": total,
                "limit": limit,
                "durability": "surrealdb",
            }))
        }
        Err(error) => map_error(error),
    }
}

async fn get_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let record = match load(&ledger, RUNS, &run_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let events = match ledger.events(RUNS, &run_id, 0, 500).await {
        Ok(events) => events,
        Err(error) => return map_error(error),
    };
    // `resume_run` only accepts a cancelled control record; report the same
    // rule instead of re-deriving it in the UI.
    let resumable = record.state == "cancelled";
    ok(json!({
        "run": run_row_json(&record),
        "events": events.iter().map(super::event_json).collect::<Vec<_>>(),
        "unreadable_event_lines": [],
        "resumable": resumable,
        // A stage name would be a guess: the ledger stores no stage plan.
        "next_stage": Value::Null,
        "durability": "surrealdb",
    }))
}

async fn create_run(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let bundle_id = match body.get("bundle_id").and_then(Value::as_str) {
        Some(bundle_id) => bundle_id.to_owned(),
        None => return bad("`bundle_id` is required"),
    };
    if let Err(response) = load(&ledger, BUNDLES, &bundle_id).await {
        return response;
    }
    let run_id = body
        .get("run_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| new_id("hrun"));
    let record = json!({
        "run_id": run_id,
        "bundle_id": bundle_id,
        "note": body.get("note").cloned().unwrap_or(Value::Null),
        "started_at": crate::routes::iso_now(),
    });
    match ledger.put(RUNS, &run_id, "running", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(
                &ledger,
                RUNS,
                &run_id,
                "harness_run_created",
                json!({"bundle_id": bundle_id}),
            )
            .await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn run_events(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    if let Err(response) = load(&ledger, RUNS, &run_id).await {
        return response;
    }
    match ledger.events(RUNS, &run_id, 0, 500).await {
        Ok(events) => ok(json!({
            "run_id": run_id,
            "events": events.iter().map(super::event_json).collect::<Vec<_>>(),
            "count": events.len(),
        })),
        Err(error) => map_error(error),
    }
}

async fn get_bundle(
    State(state): State<AppState>,
    principal: Principal,
    Path(bundle_id): Path<String>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    match load(&ledger, BUNDLES, &bundle_id).await {
        Ok(record) => {
            let events = ledger.events(BUNDLES, &bundle_id, 0, 200).await;
            let mut value = record_json(&record);
            if let Ok(events) = events {
                value["events"] = json!(events.iter().map(super::event_json).collect::<Vec<_>>());
            }
            ok(value)
        }
        Err(response) => response,
    }
}

fn diff_contents(left: &Value, right: &Value) -> Value {
    let left = left.as_object().cloned().unwrap_or_default();
    let right = right.as_object().cloned().unwrap_or_default();
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut changed = Vec::new();
    for (key, value) in &right {
        match left.get(key) {
            None => added.push(json!({"key": key, "value": value})),
            Some(previous) if previous != value => {
                changed.push(json!({"key": key, "from": previous, "to": value}))
            }
            Some(_) => {}
        }
    }
    for (key, value) in &left {
        if !right.contains_key(key) {
            removed.push(json!({"key": key, "value": value}));
        }
    }
    json!({"added": added, "removed": removed, "changed": changed})
}

async fn diff_bundle(
    State(state): State<AppState>,
    principal: Principal,
    Path(bundle_id): Path<String>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let bundle = match load(&ledger, BUNDLES, &bundle_id).await {
        Ok(bundle) => bundle,
        Err(response) => return response,
    };
    let active = match load_active(&ledger).await {
        Ok(active) => active,
        Err(response) => return response,
    };
    let active_id = active.get("active").cloned().unwrap_or(Value::Null);
    let Some(active_id) = active_id.as_str() else {
        return ok(json!({
            "bundle_id": bundle_id,
            "against": Value::Null,
            "diff": diff_contents(&Value::Null, bundle.body.get("contents").unwrap_or(&Value::Null)),
            "note": "no active bundle; the diff is against an empty baseline",
        }));
    };
    let baseline = match load(&ledger, BUNDLES, active_id).await {
        Ok(baseline) => baseline,
        Err(response) => return response,
    };
    ok(json!({
        "bundle_id": bundle_id,
        "against": active_id,
        "diff": diff_contents(
            baseline.body.get("contents").unwrap_or(&Value::Null),
            bundle.body.get("contents").unwrap_or(&Value::Null),
        ),
    }))
}

fn experience_status(record: &LedgerRecord) -> &str {
    record
        .body
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or(&record.state)
}

fn experience_staleness(body: &Value, now: &str) -> Vec<String> {
    let mut reasons = Vec::new();
    let status = body
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let superseded_by = body.get("superseded_by").and_then(Value::as_str);
    if status == "superseded" || superseded_by.is_some() {
        reasons.push(format!(
            "superseded by {}",
            superseded_by.unwrap_or("a newer entry")
        ));
    }
    if status == "stale" {
        reasons.push("entry is marked stale".to_owned());
    }
    if status == "retracted" {
        reasons.push("entry was retracted".to_owned());
    }
    if let Some(expires_at) = body.get("expires_at").and_then(Value::as_str) {
        if experience_expired(expires_at, now) {
            reasons.push(format!("expired at {expires_at}"));
        }
    }
    reasons
}

fn experience_expired(expires_at: &str, now: &str) -> bool {
    match (
        chrono::DateTime::parse_from_rfc3339(expires_at),
        chrono::DateTime::parse_from_rfc3339(now),
    ) {
        (Ok(expires_at), Ok(now)) => expires_at <= now,
        _ => false,
    }
}

fn experience_projection(record: &LedgerRecord, now: &str) -> Value {
    let mut row = record
        .body
        .as_object()
        .cloned()
        .map(Value::Object)
        .unwrap_or_else(|| json!({}));
    if row.get("experience_id").and_then(Value::as_str).is_none() {
        row["experience_id"] = json!(record.record_id);
    }
    if row.get("created_at").and_then(Value::as_str).is_none() {
        row["created_at"] = json!(record.created_at);
    }
    if row.get("status").and_then(Value::as_str).is_none() {
        row["status"] = json!(experience_status(record));
    }
    row["staleness"] = json!(experience_staleness(&row, now));
    row
}

async fn list_experiences(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<ExperienceListQuery>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    match ledger.list(EXPERIENCES, None, 500).await {
        Ok(mut records) => {
            records.sort_by(|left, right| {
                let left_created = left
                    .body
                    .get("created_at")
                    .and_then(Value::as_str)
                    .unwrap_or(&left.created_at);
                let right_created = right
                    .body
                    .get("created_at")
                    .and_then(Value::as_str)
                    .unwrap_or(&right.created_at);
                right_created
                    .cmp(left_created)
                    .then_with(|| right.record_id.cmp(&left.record_id))
            });
            let now = crate::routes::iso_now();
            let mut filtered = records
                .iter()
                .filter(|record| {
                    let body = &record.body;
                    (query.task_type.is_empty()
                        || body.get("task_type").and_then(Value::as_str)
                            == Some(query.task_type.as_str()))
                        && (query.scope.is_empty()
                            || body.get("scope").and_then(Value::as_str)
                                == Some(query.scope.as_str()))
                        && (query.status.is_empty() || experience_status(record) == query.status)
                        && (query.domain_tag.is_empty() || {
                            let tags = body.get("domain_tags").and_then(Value::as_array);
                            query.domain_tag.iter().any(|tag| {
                                tags.is_some_and(|tags| {
                                    tags.iter()
                                        .any(|value| value.as_str() == Some(tag.as_str()))
                                })
                            })
                        })
                })
                .collect::<Vec<_>>();
            let total = filtered.len();
            let complete = records.len() < 500;
            filtered.truncate(limit);
            let redactor = phoenix_security::Redactor::new();
            let rows = filtered
                .into_iter()
                .map(|record| redactor.redact_json(&experience_projection(record, &now)))
                .collect::<Vec<_>>();
            ok(json!({
                "experiences": rows,
                "unreadable": [],
                "complete": complete,
                "total": total,
                "total_complete": complete,
                "limit": limit,
            }))
        }
        Err(error) => map_error(error),
    }
}

async fn maintain_experiences(
    State(state): State<AppState>,
    principal: Principal,
    body: Option<Json<ExperienceMaintenanceRequest>>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let apply = body.map(|Json(body)| body.apply).unwrap_or(false);
    if !principal.has_role(Role::Owner)
        && !principal.has_role(Role::Admin)
        && !state.auth.allows(
            &principal,
            Permission::new(Resource::Workflows, Action::Admin),
        )
    {
        return (
            axum::http::StatusCode::FORBIDDEN,
            axum::Json(json!({"error":"experience maintenance requires an administrator"})),
        )
            .into_response();
    }
    let now = crate::routes::iso_now();
    let experiences = match ledger.list(EXPERIENCES, None, 500).await {
        Ok(experiences) => experiences,
        Err(error) => return map_error(error),
    };
    let scan_complete = experiences.len() < 500;
    let plan = analyze_experience_maintenance(&experiences, &now);
    let actions = plan
        .get("actions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut applied = Vec::new();
    if apply && !scan_complete {
        applied.extend(actions.iter().filter_map(|action| {
            Some(json!({
                "experience_id":action.get("experience_id")?,
                "action":action.get("action")?,
                "status":"refused",
                "detail":"the experience scan reached the 500-record limit; no changes were applied"
            }))
        }));
    } else if apply {
        for action in actions {
            let Some(experience_id) = action.get("experience_id").and_then(Value::as_str) else {
                continue;
            };
            let Some(action_name) = action.get("action").and_then(Value::as_str) else {
                continue;
            };
            let current = match ledger.get(EXPERIENCES, experience_id).await {
                Ok(Some(record)) => record,
                Ok(None) => {
                    applied.push(json!({"experience_id":experience_id,"action":action_name,"status":"refused","detail":"experience disappeared after analysis"}));
                    continue;
                }
                Err(error) => return map_error(error),
            };
            if action.get("expected_version").and_then(Value::as_u64) != Some(current.version) {
                applied.push(json!({"experience_id":experience_id,"action":action_name,"status":"refused","detail":"experience changed after analysis; reload the maintenance report"}));
                continue;
            }
            let current_status = experience_status(&current).to_owned();
            let mut next = current.body.clone();
            let mut reverse_link = None;
            let reason = action
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or_default();
            match action_name {
                "stale" if matches!(current_status.as_str(), "proposed" | "active") => {
                    next["status"] = json!("stale");
                    next["last_reviewed_at"] = json!(now);
                    append_maintenance_note(&mut next, &now, reason);
                }
                "supersede"
                    if matches!(current_status.as_str(), "proposed" | "active" | "stale") =>
                {
                    let Some(target_id) = action.get("target_id").and_then(Value::as_str) else {
                        applied.push(json!({"experience_id":experience_id,"action":action_name,"status":"refused","detail":"supersede action has no target"}));
                        continue;
                    };
                    let target = match ledger.get(EXPERIENCES, target_id).await {
                        Ok(Some(target))
                            if matches!(experience_status(&target), "proposed" | "active") =>
                        {
                            target
                        }
                        Ok(_) => {
                            applied.push(json!({"experience_id":experience_id,"action":action_name,"status":"refused","detail":"the proposed keeper is missing or no longer current"}));
                            continue;
                        }
                        Err(error) => return map_error(error),
                    };
                    let previous_supersedes = target
                        .body
                        .get("supersedes")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    let had_supersedes = target.body.get("supersedes").is_some();
                    let already_linked = previous_supersedes
                        .iter()
                        .any(|value| value.as_str() == Some(experience_id));
                    if !already_linked {
                        let mut target_body = target.body.clone();
                        let mut supersedes = previous_supersedes
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect::<Vec<_>>();
                        supersedes.push(experience_id.to_owned());
                        supersedes.sort();
                        supersedes.dedup();
                        target_body["supersedes"] = json!(supersedes);
                        reverse_link =
                            Some((target, target_body, previous_supersedes, had_supersedes));
                    }
                    next["status"] = json!("superseded");
                    next["superseded_by"] = json!(target_id);
                    next["last_reviewed_at"] = json!(now);
                    append_maintenance_note(&mut next, &now, reason);
                }
                _ => {
                    applied.push(json!({"experience_id":experience_id,"action":action_name,"status":"refused","detail":"experience changed after analysis; no update was applied"}));
                    continue;
                }
            }
            let next_state = next
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or(&current.state)
                .to_owned();
            let previous_status = experience_status(&current).to_owned();
            let previous_superseded_by = current
                .body
                .get("superseded_by")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let previous_last_reviewed_at = current.body.get("last_reviewed_at").cloned();
            let previous_maintenance_notes = current.body.get("maintenance_notes").cloned();
            match ledger
                .put_and_append_event(
                    EXPERIENCES,
                    experience_id,
                    &next_state,
                    next,
                    Some(current.version),
                    "experience_maintenance_applied",
                    json!({
                        "action":action_name,
                        "reason":reason,
                        "before":{
                            "status":previous_status,
                            "superseded_by":previous_superseded_by,
                            "last_reviewed_at":previous_last_reviewed_at,
                            "maintenance_notes":previous_maintenance_notes
                        }
                    }),
                )
                .await
            {
                Ok((_, _)) => {
                    if let Some((target, target_body, previous_supersedes, had_supersedes)) =
                        reverse_link
                    {
                        match ledger
                            .put_and_append_event(
                                EXPERIENCES,
                                &target.record_id,
                                &target.state,
                                target_body,
                                Some(target.version),
                                "experience_supersedes_linked",
                                json!({
                                    "experience_id":experience_id,
                                    "before":{"supersedes":previous_supersedes,"field_was_present":had_supersedes}
                                }),
                            )
                            .await
                        {
                            Ok((_, _)) => applied.push(json!({"experience_id":experience_id,"action":action_name,"status":"applied","detail":reason})),
                            Err(error) => {
                                tracing::warn!(
                                    experience_id,
                                    target_id = %target.record_id,
                                    error = %error,
                                    "experience supersede reverse link was not applied"
                                );
                                applied.push(json!({
                                    "experience_id":experience_id,
                                    "action":action_name,
                                    "status":"partial",
                                    "detail":"the record was marked superseded, but the keeper's reverse link failed; reload the library and reconcile the supersedes pointer"
                                }));
                            }
                        }
                    } else {
                        applied.push(json!({"experience_id":experience_id,"action":action_name,"status":"applied","detail":reason}));
                    }
                }
                Err(error) => {
                    tracing::warn!(
                        experience_id,
                        action = action_name,
                        error = %error,
                        "experience maintenance update was not applied"
                    );
                    applied.push(json!({"experience_id":experience_id,"action":action_name,"status":"refused","detail":"concurrent update or storage failure; reload the maintenance report before retrying"}));
                }
            }
        }
    }
    ok(json!({
        "generated_at": now,
        "apply": apply,
        "reviewed": experiences.len(),
        "complete": scan_complete,
        "unreadable": [],
        "plan": plan,
        "applied": applied,
    }))
}

fn append_maintenance_note(body: &mut Value, at: &str, reason: &str) {
    if !body.get("maintenance_notes").is_some_and(Value::is_array) {
        body["maintenance_notes"] = json!([]);
    }
    if let Some(notes) = body["maintenance_notes"].as_array_mut() {
        notes.push(json!(format!(
            "{at} marked by library maintenance: {reason}"
        )));
    }
}

fn analyze_experience_maintenance(records: &[LedgerRecord], now: &str) -> Value {
    let mut groups: BTreeMap<(String, Vec<String>), Vec<&LedgerRecord>> = BTreeMap::new();
    for record in records {
        if !matches!(experience_status(record), "proposed" | "active" | "stale") {
            continue;
        }
        let finding = record
            .body
            .get("finding")
            .and_then(Value::as_str)
            .unwrap_or("benefit")
            .to_owned();
        let mut components = record
            .body
            .get("component_ids")
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        components.sort();
        components.dedup();
        if !components.is_empty() {
            groups
                .entry((finding, components))
                .or_default()
                .push(record);
        }
    }

    let mut actions = Vec::new();
    let mut superseded_ids = HashSet::new();
    let mut duplicate_groups = Vec::new();
    for ((finding, components), mut members) in groups {
        if members.len() < 2 {
            continue;
        }
        members.sort_by(|left, right| {
            let left_created = left
                .body
                .get("created_at")
                .and_then(Value::as_str)
                .unwrap_or(&left.created_at);
            let right_created = right
                .body
                .get("created_at")
                .and_then(Value::as_str)
                .unwrap_or(&right.created_at);
            left_created
                .cmp(right_created)
                .then_with(|| left.record_id.cmp(&right.record_id))
        });
        let newest = members[members.len() - 1];
        if !matches!(experience_status(newest), "proposed" | "active") {
            duplicate_groups.push(json!({
                "finding":finding,"component_ids":components,"kept_id":Value::Null,"superseded_ids":[],
                "note":"the newest entry is not current; electing an older lesson requires human review"
            }));
            continue;
        }
        let old_ids = members[..members.len() - 1]
            .iter()
            .map(|record| record.record_id.clone())
            .collect::<Vec<_>>();
        duplicate_groups.push(json!({
            "finding":finding,"component_ids":components,"kept_id":newest.record_id,
            "superseded_ids":old_ids,"note":""
        }));
        for old in &members[..members.len() - 1] {
            superseded_ids.insert(old.record_id.clone());
            actions.push(json!({
                "action":"supersede","experience_id":old.record_id,"expected_version":old.version,"target_id":newest.record_id,
                "reason":format!("duplicate {finding} lesson; newest entry {} kept", newest.record_id)
            }));
        }
    }

    for record in records {
        let status = experience_status(record);
        if matches!(status, "proposed" | "active")
            && !superseded_ids.contains(&record.record_id)
            && record
                .body
                .get("expires_at")
                .and_then(Value::as_str)
                .is_some_and(|expires| experience_expired(expires, now))
        {
            let expires = record
                .body
                .get("expires_at")
                .and_then(Value::as_str)
                .unwrap_or_default();
            actions.push(json!({
                "action":"stale","experience_id":record.record_id,"expected_version":record.version,"target_id":Value::Null,
                "reason":format!("expired at {expires}")
            }));
        }
    }
    actions.sort_by(|left, right| {
        left.get("experience_id")
            .and_then(Value::as_str)
            .cmp(&right.get("experience_id").and_then(Value::as_str))
            .then_with(|| {
                left.get("action")
                    .and_then(Value::as_str)
                    .cmp(&right.get("action").and_then(Value::as_str))
            })
    });
    let actioned: HashSet<&str> = actions
        .iter()
        .filter_map(|action| action.get("experience_id").and_then(Value::as_str))
        .collect();
    let mut conflicts = Vec::new();
    let candidates = records
        .iter()
        .filter(|record| {
            matches!(experience_status(record), "proposed" | "active")
                && !superseded_ids.contains(&record.record_id)
        })
        .collect::<Vec<_>>();
    for (index, left) in candidates.iter().enumerate() {
        for right in candidates.iter().skip(index + 1) {
            let left_components = left.body.get("component_ids").and_then(Value::as_array);
            let right_components = right.body.get("component_ids").and_then(Value::as_array);
            let shared = left_components
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|component| {
                    right_components
                        .is_some_and(|rows| rows.iter().any(|row| row.as_str() == Some(component)))
                })
                .collect::<HashSet<_>>();
            let left_finding = left
                .body
                .get("finding")
                .and_then(Value::as_str)
                .unwrap_or("benefit");
            let right_finding = right
                .body
                .get("finding")
                .and_then(Value::as_str)
                .unwrap_or("benefit");
            if !shared.is_empty() && left_finding != right_finding {
                let mut component_ids = shared.into_iter().collect::<Vec<_>>();
                component_ids.sort();
                let shared_component_names = component_ids.join(", ");
                conflicts.push(json!({
                    "left_id":left.record_id,"right_id":right.record_id,"component_ids":component_ids,
                    "reason":format!("opposing findings recorded for {shared_component_names}: {left_finding} vs {right_finding}")
                }));
            }
        }
    }
    conflicts.sort_by(|left, right| {
        left.get("left_id")
            .and_then(Value::as_str)
            .cmp(&right.get("left_id").and_then(Value::as_str))
            .then_with(|| {
                left.get("right_id")
                    .and_then(Value::as_str)
                    .cmp(&right.get("right_id").and_then(Value::as_str))
            })
    });
    let mut current = records
        .iter()
        .filter(|record| !actioned.contains(record.record_id.as_str()))
        .map(|record| record.record_id.clone())
        .collect::<Vec<_>>();
    current.sort();
    json!({
        "reviewed":records.len(),"actions":actions,"duplicate_groups":duplicate_groups,
        "conflicts":conflicts,"current":current
    })
}

async fn budgets(State(state): State<AppState>, principal: Principal) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    match ledger.get(BUDGET, BUDGET_ID).await {
        Ok(Some(record)) => ok(json!({
            "configured": true,
            "budget": record.body,
            "record": record_json(&record),
        })),
        Ok(None) => {
            let runs = ledger
                .list(RUNS, None, 500)
                .await
                .map(|rows| rows.len())
                .ok();
            ok(json!({
                "configured": false,
                "reason": "no harness budget has been recorded for this owner",
                "runs": runs,
                "detail": "record a budget at collection `harness_budget` id `budget` to enforce one",
            }))
        }
        Err(error) => map_error(error),
    }
}

#[cfg(test)]
mod experience_maintenance_tests {
    use super::*;

    fn record(id: &str, status: &str, created_at: &str, body: Value) -> LedgerRecord {
        LedgerRecord {
            collection: EXPERIENCES.to_owned(),
            record_id: id.to_owned(),
            owner_id: "test-owner".to_owned(),
            state: status.to_owned(),
            version: 1,
            body,
            created_at: created_at.to_owned(),
            updated_at: created_at.to_owned(),
        }
    }

    #[test]
    fn duplicate_analysis_is_additive_and_points_to_newest_record() {
        let first = record(
            "old",
            "active",
            "2026-01-01T00:00:00Z",
            json!({"status":"active","finding":"benefit","component_ids":["planner"]}),
        );
        let newest = record(
            "new",
            "active",
            "2026-02-01T00:00:00Z",
            json!({"status":"active","finding":"benefit","component_ids":["planner"]}),
        );

        let plan = analyze_experience_maintenance(&[first, newest], "2026-03-01T00:00:00Z");
        let actions = plan["actions"].as_array().expect("actions array");
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0]["action"], "supersede");
        assert_eq!(actions[0]["experience_id"], "old");
        assert_eq!(actions[0]["target_id"], "new");
        assert_eq!(actions[0]["expected_version"], 1);
    }

    #[test]
    fn expired_entries_are_marked_for_staleness_without_deletion() {
        let expired = record(
            "expired",
            "active",
            "2026-01-01T00:00:00Z",
            json!({
                "status":"active",
                "finding":"benefit",
                "component_ids":["retriever"],
                "expires_at":"2026-02-01T00:00:00Z"
            }),
        );

        let plan = analyze_experience_maintenance(&[expired], "2026-03-01T00:00:00Z");
        let actions = plan["actions"].as_array().expect("actions array");
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0]["action"], "stale");
        assert_eq!(actions[0]["experience_id"], "expired");
    }

    #[test]
    fn invalid_expiry_does_not_trigger_a_mutation() {
        assert!(!experience_expired("not-a-date", "2026-03-01T00:00:00Z"));
    }

    #[test]
    fn opposing_findings_are_reported_without_choosing_a_winner() {
        let benefit = record(
            "benefit",
            "active",
            "2026-01-01T00:00:00Z",
            json!({"status":"active","finding":"benefit","component_ids":["planner"]}),
        );
        let regression = record(
            "regression",
            "active",
            "2026-02-01T00:00:00Z",
            json!({"status":"active","finding":"regression","component_ids":["planner"]}),
        );

        let plan = analyze_experience_maintenance(&[benefit, regression], "2026-03-01T00:00:00Z");
        assert_eq!(plan["actions"].as_array().expect("actions array").len(), 0);
        assert_eq!(
            plan["conflicts"].as_array().expect("conflicts array").len(),
            1
        );
        assert_eq!(plan["conflicts"][0]["left_id"], "benefit");
        assert_eq!(plan["conflicts"][0]["right_id"], "regression");
    }
}

#[cfg(test)]
mod run_surface_tests {
    use super::*;

    fn record(id: &str, state: &str, body: Value) -> LedgerRecord {
        LedgerRecord {
            collection: RUNS.to_owned(),
            record_id: id.to_owned(),
            owner_id: "test-owner".to_owned(),
            state: state.to_owned(),
            version: 3,
            body,
            created_at: "2026-01-01T00:00:00Z".to_owned(),
            updated_at: "2026-01-02T00:00:00Z".to_owned(),
        }
    }

    #[test]
    fn a_run_row_projects_the_ledger_envelope_over_the_stored_body() {
        let row = run_row_json(&record(
            "hrun_1",
            "running",
            json!({"bundle_id": "bundle_1", "note": "first"}),
        ));
        assert_eq!(row["run_id"], "hrun_1");
        assert_eq!(row["stage"], "running");
        assert_eq!(row["bundle_id"], "bundle_1");
        assert_eq!(row["note"], "first");
        assert_eq!(row["created_at"], "2026-01-01T00:00:00Z");
        assert_eq!(row["updated_at"], "2026-01-02T00:00:00Z");
        assert_eq!(row["version"], 3);
    }

    #[test]
    fn an_opaque_run_body_still_yields_a_readable_row() {
        let row = run_row_json(&record("hrun_2", "cancelled", json!("opaque")));
        assert_eq!(row["run_id"], "hrun_2");
        assert_eq!(row["stage"], "cancelled");
        assert_eq!(row["created_at"], "2026-01-01T00:00:00Z");
    }

    /// Axum does not expose its route table, so ownership is pinned through
    /// axum's own overlap check: registering the same method+path twice
    /// panics. Both run reads must be owned here - this router is the
    /// authority the Harness Lab timeline and run detail call, and the
    /// evolution router must not shadow them with a 501 static route.
    #[test]
    #[should_panic(
        expected = "Overlapping method route. Handler for `GET /api/harness/runs` already exists"
    )]
    fn the_run_list_route_is_owned_by_this_router() {
        drop(router().route("/api/harness/runs", get(|| async {})));
    }

    #[test]
    #[should_panic(
        expected = "Overlapping method route. Handler for `GET /api/harness/runs/{run_id}` already exists"
    )]
    fn the_run_detail_route_is_owned_by_this_router() {
        drop(router().route("/api/harness/runs/{run_id}", get(|| async {})));
    }
}
