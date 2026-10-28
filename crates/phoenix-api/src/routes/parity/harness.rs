//! Harness surfaces: bundles, candidates, promotions, the active pointer, experiences.
//!
//! The harness is Phoenix's self-improvement staging area: a *bundle* is a candidate
//! configuration, a *candidate* is a proposal that may promote one, and the *active*
//! pointer says which bundle is live. Alpha's frontend drives that flow through
//! `/api/harness/*`; Phoenix served only `runs`, `config` and `lessons`.
//!
//! Promotion is guarded rather than free-form: approving a candidate that names a
//! bundle marks that bundle promoted and moves the active pointer, and the previous
//! pointer is kept in `history` so `rollback` is a real reversal and not a guess.
//!
//! Run control (`cancel`/`resume`) records the operator's intent durably with a
//! journal entry. It does not fabricate a run outcome: the run's own lifecycle still
//! decides its terminal state, and the intent is what the harness supervisor reads.

use std::collections::BTreeMap;

use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_identity::Principal;
use phoenix_storage::capability_ledger::CapabilityLedger;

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

/// The harness routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/harness/status", get(status))
        .route("/api/harness/bundles", get(list_bundles).post(create_bundle))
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
        // GET /api/harness/runs is already served by routes/harness.rs; only POST is new.
        .route("/api/harness/runs", post(create_run))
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
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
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
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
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
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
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
            let _ = journal(&ledger, BUNDLES, &id, "bundle_created", json!({"label": label})).await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn list_promotions(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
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

async fn load_active(
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
) -> Result<Value, Response> {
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
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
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
    let _ = journal(&ledger, CANDIDATES, &candidate_id, "candidate_approved",
        json!({"approver": approver, "promoted": promoted})).await;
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
    bundle: &phoenix_storage::capability_ledger::LedgerRecord,
) -> Result<(), Response> {
    ledger
        .put(BUNDLES, bundle_id, "promoted", bundle.body.clone(), Some(bundle.version))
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
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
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
            let _ = journal(&ledger, CANDIDATES, &candidate_id, "candidate_rejected",
                json!({"reason": reason})).await;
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
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match load(&ledger, EXPERIENCES, &experience_id).await {
        Ok(record) => {
            let events = ledger
                .events(EXPERIENCES, &experience_id, 0, 100)
                .await
                .map_err(map_error);
            match events {
                Ok(events) => {
                    let mut value = record_json(&record);
                    value["events"] = json!(events.iter().map(super::event_json).collect::<Vec<_>>());
                    ok(value)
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
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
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
    match ledger.put(RUNS, &run_id, "cancelled", body_value, version).await {
        Ok(_) => match journal(&ledger, RUNS, &run_id, "run_cancel_requested", json!({"reason": reason})).await {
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
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let existing = match load(&ledger, RUNS, &run_id).await {
        Ok(existing) => existing,
        Err(response) => return response,
    };
    if existing.state != "cancelled" {
        return conflict("only a cancelled run control record can be resumed");
    }
    match ledger
        .put(RUNS, &run_id, "resumed", existing.body.clone(), Some(existing.version))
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
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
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
    let _ = journal(&ledger, ACTIVE, ACTIVE_ID, "bundle_activated", json!({"bundle_id": bundle_id})).await;
    ok(json!({"active": bundle_id, "previous": previous}))
}

async fn rollback(
    State(state): State<AppState>,
    principal: Principal,
    Path(bundle_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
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
    let _ = journal(&ledger, ACTIVE, ACTIVE_ID, "bundle_rolled_back",
        json!({"from": bundle_id, "to": previous})).await;
    ok(json!({"active": previous, "rolled_back_from": bundle_id}))
}

async fn unknown_surface(Path(rest): Path<String>) -> Response {
    not_found(format!("harness surface `/api/harness/{rest}`"))
}

async fn create_run(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let bundle_id = match body.get("bundle_id").and_then(Value::as_str) {
        Some(bundle_id) => bundle_id.to_owned(),
        None => return bad("`bundle_id` is required"),
    };
    // The bundle must exist: a run against a phantom bundle is not a run.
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
            let _ = journal(&ledger, RUNS, &run_id, "harness_run_created",
                json!({"bundle_id": bundle_id})).await;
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
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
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
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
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

/// A structural diff of two bundles' `contents` objects.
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
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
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

async fn list_experiences(
    State(state): State<AppState>,
    principal: Principal,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.list(EXPERIENCES, None, 200).await {
        Ok(experiences) => {
            let rows: Vec<Value> = experiences.iter().map(record_json).collect();
            ok(json!({"experiences": rows, "count": rows.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn maintain_experiences(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let retention_days = body
        .get("retention_days")
        .and_then(Value::as_i64)
        .unwrap_or(30)
        .clamp(1, 365);
    let cutoff = (chrono::Utc::now() - chrono::Duration::days(retention_days))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let experiences = match ledger.list(EXPERIENCES, None, 500).await {
        Ok(experiences) => experiences,
        Err(error) => return map_error(error),
    };
    let mut removed = Vec::new();
    for record in experiences {
        if record.updated_at < cutoff {
            match ledger.delete(EXPERIENCES, &record.record_id).await {
                Ok(true) => removed.push(record.record_id),
                Ok(false) => {}
                Err(error) => return map_error(error),
            }
        }
    }
    ok(json!({
        "retention_days": retention_days,
        "removed": removed,
        "removed_count": removed.len(),
        "cutoff": cutoff,
    }))
}

async fn budgets(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.get(BUDGET, BUDGET_ID).await {
        Ok(Some(record)) => ok(json!({
            "configured": true,
            "budget": record.body,
            "record": record_json(&record),
        })),
        Ok(None) => {
            let runs = ledger.list(RUNS, None, 500).await.map(|rows| rows.len()).ok();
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