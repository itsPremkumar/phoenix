//! Completion scopes: contract, tasks, gates, dispatches, finalization.
//!
//! A completion scope is the unit of "this work is done when ...". It carries the
//! acceptance contract, the task list that must be verified, the review gates that must
//! be approved, and the dispatches handed to other agents. The scope is the only place
//! that decides when work is complete, which is why finalization is a gate check rather
//! than a caller's assertion.
//!
//! State machine: `draft -> scheduled -> active -> completed`, with `cancelled`
//! reachable from any non-terminal state. Gates move `pending -> running -> reviewed ->
//! approved`, with `revoked` and `failed` as terminal sides. Tasks move
//! `pending -> in_progress -> verified`, with `blocked` as a recoverable side state.
//!
//! All of it lives in one durable ledger record per scope: the body is the whole scope,
//! so a single optimistic write can never leave a gate approved and its task unverified.

use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use std::collections::BTreeMap;

use phoenix_identity::Principal;

use super::{
    bad, conflict, created, journal, ledger_for, limit_from, load, mutate, mutate_with_state,
    new_id, not_found, ok, record_json, required_str, transition, unprocessable,
};
use crate::AppState;

const COLLECTION: &str = "completion_scope";

/// The completion routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/completion/health", get(health))
        .route("/api/completion/checks", get(checks))
        .route(
            "/api/completion/scopes",
            get(list_scopes).post(create_scope),
        )
        .route("/api/completion/scopes/{scope_id}", get(get_scope))
        .route("/api/completion/scopes/{scope_id}/start", post(start_scope))
        .route(
            "/api/completion/scopes/{scope_id}/cancel",
            post(cancel_scope),
        )
        .route(
            "/api/completion/scopes/{scope_id}/contract",
            get(get_contract).post(set_contract),
        )
        .route(
            "/api/completion/scopes/{scope_id}/contract/revise",
            post(revise_contract),
        )
        .route(
            "/api/completion/scopes/{scope_id}/dispatch",
            post(create_dispatch),
        )
        .route(
            "/api/completion/scopes/{scope_id}/dispatches/{dispatch_id}/confirm",
            post(confirm_dispatch),
        )
        .route(
            "/api/completion/scopes/{scope_id}/dispatches/{dispatch_id}/return",
            post(return_dispatch),
        )
        .route(
            "/api/completion/scopes/{scope_id}/dispatches/{dispatch_id}/launch-failed",
            post(failed_dispatch),
        )
        .route(
            "/api/completion/scopes/{scope_id}/tasks",
            get(list_tasks).post(add_task),
        )
        .route(
            "/api/completion/scopes/{scope_id}/tasks/{task_id}/block",
            post(block_task),
        )
        .route(
            "/api/completion/scopes/{scope_id}/tasks/{task_id}/verify",
            post(verify_task),
        )
        .route("/api/completion/scopes/{scope_id}/gates", get(list_gates))
        .route(
            "/api/completion/scopes/{scope_id}/gates/{gate}/run",
            post(run_gate),
        )
        .route(
            "/api/completion/scopes/{scope_id}/gates/{gate}/review",
            post(review_gate),
        )
        .route(
            "/api/completion/scopes/{scope_id}/gates/{gate}/approve",
            post(approve_gate),
        )
        .route(
            "/api/completion/scopes/{scope_id}/gates/{gate}/revoke",
            post(revoke_gate),
        )
        .route(
            "/api/completion/scopes/{scope_id}/gates/{gate}/approval",
            get(gate_approval),
        )
        .route(
            "/api/completion/scopes/{scope_id}/schedule",
            post(schedule_scope),
        )
        .route(
            "/api/completion/scopes/{scope_id}/recover",
            post(recover_scope),
        )
        .route(
            "/api/completion/scopes/{scope_id}/reconciliation",
            get(reconciliation),
        )
        .route(
            "/api/completion/scopes/{scope_id}/finalization/preview",
            get(finalization_preview),
        )
        .route(
            "/api/completion/scopes/{scope_id}/finalize",
            post(finalize_scope),
        )
}

fn array_mut<'a>(body: &'a mut Value, key: &str) -> &'a mut Vec<Value> {
    if !body.get(key).map(Value::is_array).unwrap_or(false) {
        body[key] = Value::Array(Vec::new());
    }
    body[key].as_array_mut().expect("array is ensured above")
}

fn child_mut<'a>(body: &'a mut Value, key: &str, id: &str) -> Option<&'a mut Value> {
    array_mut(body, key)
        .iter_mut()
        .find(|child| child.get("id").and_then(Value::as_str) == Some(id))
}

fn child<'a>(body: &'a Value, key: &str, id: &str) -> Option<&'a Value> {
    body.get(key)?
        .as_array()?
        .iter()
        .find(|child| child.get("id").and_then(Value::as_str) == Some(id))
}

fn find_child_mut<'a>(body: &'a mut Value, key: &str, id: &str) -> Result<&'a mut Value, Response> {
    let not_found_message = format!("{key} entry `{id}`");
    child_mut(body, key, id).ok_or_else(|| not_found(not_found_message))
}

fn gate_state<'a>(body: &'a Value, gate: &str) -> Option<&'a str> {
    child(body, "gates", gate)
        .and_then(|entry| entry.get("state"))
        .and_then(Value::as_str)
}

fn tasks_verified(body: &Value) -> bool {
    body.get("tasks")
        .and_then(Value::as_array)
        .map(|tasks| {
            !tasks.is_empty()
                && tasks
                    .iter()
                    .all(|task| task.get("state").and_then(Value::as_str) == Some("verified"))
        })
        .unwrap_or(false)
}

fn gates_approved(body: &Value) -> bool {
    body.get("gates")
        .and_then(Value::as_array)
        .map(|gates| {
            !gates.is_empty()
                && gates
                    .iter()
                    .all(|gate| gate.get("state").and_then(Value::as_str) == Some("approved"))
        })
        .unwrap_or(false)
}

fn contract_present(body: &Value) -> bool {
    body.get("contract")
        .map(|contract| !contract.is_null())
        .unwrap_or(false)
}

fn block_reasons(body: &Value) -> Vec<String> {
    let mut reasons = Vec::new();
    if !contract_present(body) {
        reasons.push("acceptance contract is not set".to_string());
    }
    if !tasks_verified(body) {
        reasons.push("not every task is verified".to_string());
    }
    if !gates_approved(body) {
        reasons.push("not every gate is approved".to_string());
    }
    reasons
}

fn summary(record: &phoenix_storage::capability_ledger::LedgerRecord) -> Value {
    let mut value = record_json(record);
    value["task_count"] = json!(record
        .body
        .get("tasks")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0));
    value["gate_count"] = json!(record
        .body
        .get("gates")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0));
    value["dispatch_count"] = json!(record
        .body
        .get("dispatches")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0));
    value["blocked_by"] = json!(block_reasons(&record.body));
    value
}

async fn health(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let scopes = match ledger.list(COLLECTION, None, 500).await {
        Ok(scopes) => scopes,
        Err(error) => return super::map_error(error),
    };
    let mut by_state: BTreeMap<String, usize> = BTreeMap::new();
    let mut open_gates = 0usize;
    for scope in &scopes {
        *by_state.entry(scope.state.clone()).or_default() += 1;
        open_gates += scope
            .body
            .get("gates")
            .and_then(Value::as_array)
            .map(|gates| {
                gates
                    .iter()
                    .filter(|gate| gate.get("state").and_then(Value::as_str) != Some("approved"))
                    .count()
            })
            .unwrap_or(0);
    }
    ok(json!({
        "backend": "surrealdb",
        "durable": true,
        "collection": COLLECTION,
        "scopes": scopes.len(),
        "by_state": by_state,
        "open_gates": open_gates,
    }))
}

async fn checks(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let scopes = match ledger.list(COLLECTION, None, 200).await {
        Ok(scopes) => scopes,
        Err(error) => return super::map_error(error),
    };
    let rows: Vec<Value> = scopes
        .iter()
        .map(|scope| {
            json!({
                "scope_id": scope.record_id,
                "state": scope.state,
                "contract_present": contract_present(&scope.body),
                "tasks_verified": tasks_verified(&scope.body),
                "gates_approved": gates_approved(&scope.body),
                "blocked_by": block_reasons(&scope.body),
            })
        })
        .collect();
    ok(json!({"checks": rows, "count": rows.len()}))
}

async fn list_scopes(
    State(state): State<AppState>,
    principal: Principal,
    Query(params): Query<BTreeMap<String, String>>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let limit = limit_from(params.get("limit").map(String::as_str));
    let filter = params.get("state").map(String::as_str);
    match ledger.list(COLLECTION, filter, limit).await {
        Ok(scopes) => {
            let rows: Vec<Value> = scopes.iter().map(summary).collect();
            ok(json!({"scopes": rows, "count": rows.len()}))
        }
        Err(error) => super::map_error(error),
    }
}

async fn create_scope(
    State(state): State<AppState>,
    principal: Principal,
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
    let id = new_id("scope");
    let tasks: Vec<Value> = body
        .get("tasks")
        .and_then(Value::as_array)
        .map(|tasks| {
            tasks
                .iter()
                .filter_map(|task| {
                    task.as_str()
                        .or_else(|| task.get("title").and_then(Value::as_str))
                })
                .map(|title| {
                    json!({"id": new_id("task"), "title": title, "state": "pending",
                           "evidence": null, "blocked_reason": null})
                })
                .collect()
        })
        .unwrap_or_default();
    let gates: Vec<Value> = body
        .get("gates")
        .and_then(Value::as_array)
        .map(|gates| {
            gates
                .iter()
                .filter_map(|gate| {
                    gate.as_str()
                        .or_else(|| gate.get("name").and_then(Value::as_str))
                })
                .map(|name| {
                    json!({"id": name, "name": name, "state": "pending", "reviewer": null,
                           "verdict": null, "note": null, "approval": null})
                })
                .collect()
        })
        .unwrap_or_default();
    let scope = json!({
        "title": title,
        "description": body.get("description").cloned().unwrap_or(Value::Null),
        "contract": Value::Null,
        "tasks": tasks,
        "gates": gates,
        "dispatches": [],
        "schedule": Value::Null,
        "reconciliation": Value::Null,
        "finalization": Value::Null,
    });
    match ledger.put(COLLECTION, &id, "draft", scope, Some(0)).await {
        Ok(record) => {
            let _ = journal(
                &ledger,
                COLLECTION,
                &id,
                "scope_created",
                json!({"title": record.body["title"]}),
            )
            .await;
            created(summary(&record))
        }
        Err(error) => super::map_error(error),
    }
}

async fn get_scope(
    State(state): State<AppState>,
    principal: Principal,
    Path(scope_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => ok(summary(&record)),
        Err(response) => response,
    }
}

async fn start_scope(
    State(state): State<AppState>,
    principal: Principal,
    Path(scope_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    if !contract_present(&record.body) {
        return unprocessable("set the acceptance contract before starting the scope");
    }
    match transition(
        &ledger,
        COLLECTION,
        &scope_id,
        &["draft", "scheduled"],
        "active",
        "scope_started",
        |_| Ok(()),
    )
    .await
    {
        Ok(result) => ok(super::record_with_events_json(&result)),
        Err(response) => response,
    }
}

async fn cancel_scope(
    State(state): State<AppState>,
    principal: Principal,
    Path(scope_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match transition(
        &ledger,
        COLLECTION,
        &scope_id,
        &["draft", "scheduled", "active"],
        "cancelled",
        "scope_cancelled",
        |body| {
            body["cancelled_at"] = json!(crate::routes::iso_now());
            Ok(())
        },
    )
    .await
    {
        Ok(result) => ok(super::record_with_events_json(&result)),
        Err(response) => response,
    }
}

async fn get_contract(
    State(state): State<AppState>,
    principal: Principal,
    Path(scope_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => ok(json!({
            "scope_id": scope_id,
            "contract": record.body.get("contract").cloned().unwrap_or(Value::Null),
        })),
        Err(response) => response,
    }
}

async fn set_contract(
    State(state): State<AppState>,
    principal: Principal,
    Path(scope_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let acceptance = body
        .get("acceptance")
        .and_then(Value::as_array)
        .map(|items| items.len())
        .unwrap_or(0);
    if acceptance == 0 {
        return bad("`acceptance` must list at least one acceptance criterion");
    }
    let contract = json!({
        "scope": body.get("scope").cloned().unwrap_or(Value::Null),
        "acceptance": body["acceptance"].clone(),
        "revision": 1,
        "set_at": crate::routes::iso_now(),
    });
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    if !matches!(record.state.as_str(), "draft" | "scheduled") {
        return conflict("the contract can only be set before the scope starts");
    }
    match mutate(&ledger, COLLECTION, &scope_id, |body| {
        body["contract"] = contract.clone();
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                COLLECTION,
                &scope_id,
                "contract_set",
                json!({"revision": 1}),
            )
            .await;
            ok(summary(&record))
        }
        Err(response) => response,
    }
}

async fn revise_contract(
    State(state): State<AppState>,
    principal: Principal,
    Path(scope_id): Path<String>,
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
    let acceptance = body
        .get("acceptance")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if acceptance.is_empty() {
        return bad("`acceptance` must list at least one acceptance criterion");
    }
    let mut revision = 0i64;
    let result = mutate(&ledger, COLLECTION, &scope_id, |current| {
        let previous = current
            .get("contract")
            .and_then(|contract| contract.get("revision"))
            .and_then(Value::as_i64)
            .unwrap_or(0);
        revision = previous + 1;
        current["contract"] = json!({
            "scope": current.get("contract").and_then(|c| c.get("scope")).cloned().unwrap_or(Value::Null),
            "acceptance": acceptance.clone(),
            "revision": revision,
            "note": note.clone(),
            "set_at": crate::routes::iso_now(),
        });
        Ok(())
    })
    .await;
    match result {
        Ok(record) => {
            let _ = journal(
                &ledger,
                COLLECTION,
                &scope_id,
                "contract_revised",
                json!({"revision": revision, "note": note}),
            )
            .await;
            ok(summary(&record))
        }
        Err(response) => response,
    }
}
async fn create_dispatch(
    State(state): State<AppState>,
    principal: Principal,
    Path(scope_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let target = match required_str(&body, "target") {
        Ok(target) => target,
        Err(response) => return response,
    };
    let dispatch_id = new_id("dispatch");
    let entry = json!({
        "id": dispatch_id,
        "target": target,
        "state": "queued",
        "detail": body.get("detail").cloned().unwrap_or(Value::Null),
        "created_at": crate::routes::iso_now(),
    });
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    if matches!(record.state.as_str(), "completed" | "cancelled") {
        return conflict("a terminal scope cannot dispatch new work");
    }
    match mutate(&ledger, COLLECTION, &scope_id, |current| {
        array_mut(current, "dispatches").push(entry.clone());
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                COLLECTION,
                &scope_id,
                "dispatch_queued",
                json!({"dispatch_id": dispatch_id, "target": target}),
            )
            .await;
            created(record_json(&record))
        }
        Err(response) => response,
    }
}

async fn set_dispatch_state(
    state: AppState,
    principal: Principal,
    scope_id: String,
    dispatch_id: String,
    next: &'static str,
    detail: Option<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Err(response) = load(&ledger, COLLECTION, &scope_id).await {
        return response;
    }
    match mutate(&ledger, COLLECTION, &scope_id, |body| {
        let dispatch = find_child_mut(body, "dispatches", &dispatch_id)?;
        dispatch["state"] = json!(next);
        dispatch["updated_at"] = json!(crate::routes::iso_now());
        if let Some(detail) = &detail {
            dispatch["detail"] = json!(detail);
        }
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                COLLECTION,
                &scope_id,
                "dispatch_updated",
                json!({"dispatch_id": dispatch_id, "state": next, "detail": detail}),
            )
            .await;
            ok(record_json(&record))
        }
        Err(response) => response,
    }
}

async fn confirm_dispatch(
    State(state): State<AppState>,
    principal: Principal,
    Path((scope_id, dispatch_id)): Path<(String, String)>,
) -> Response {
    set_dispatch_state(state, principal, scope_id, dispatch_id, "confirmed", None).await
}

async fn return_dispatch(
    State(state): State<AppState>,
    principal: Principal,
    Path((scope_id, dispatch_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let detail = body
        .get("detail")
        .and_then(Value::as_str)
        .map(str::to_owned);
    set_dispatch_state(state, principal, scope_id, dispatch_id, "returned", detail).await
}

async fn failed_dispatch(
    State(state): State<AppState>,
    principal: Principal,
    Path((scope_id, dispatch_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let detail = body
        .get("detail")
        .and_then(Value::as_str)
        .map(str::to_owned);
    set_dispatch_state(
        state,
        principal,
        scope_id,
        dispatch_id,
        "launch_failed",
        detail,
    )
    .await
}

async fn list_tasks(
    State(state): State<AppState>,
    principal: Principal,
    Path(scope_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => {
            let tasks = record
                .body
                .get("tasks")
                .cloned()
                .unwrap_or_else(|| json!([]));
            ok(json!({"scope_id": scope_id, "tasks": tasks}))
        }
        Err(response) => response,
    }
}

async fn add_task(
    State(state): State<AppState>,
    principal: Principal,
    Path(scope_id): Path<String>,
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
    let task_id = new_id("task");
    let entry = json!({
        "id": task_id,
        "title": title,
        "state": "pending",
        "evidence": Value::Null,
        "blocked_reason": Value::Null,
        "created_at": crate::routes::iso_now(),
    });
    if let Err(response) = load(&ledger, COLLECTION, &scope_id).await {
        return response;
    }
    match mutate(&ledger, COLLECTION, &scope_id, |current| {
        array_mut(current, "tasks").push(entry.clone());
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                COLLECTION,
                &scope_id,
                "task_added",
                json!({"task_id": task_id, "title": title}),
            )
            .await;
            created(summary(&record))
        }
        Err(response) => response,
    }
}

async fn block_task(
    State(state): State<AppState>,
    principal: Principal,
    Path((scope_id, task_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let reason = match required_str(&body, "reason") {
        Ok(reason) => reason,
        Err(response) => return response,
    };
    if let Err(response) = load(&ledger, COLLECTION, &scope_id).await {
        return response;
    }
    match mutate(&ledger, COLLECTION, &scope_id, |current| {
        let task = find_child_mut(current, "tasks", &task_id)?;
        task["state"] = json!("blocked");
        task["blocked_reason"] = json!(reason);
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                COLLECTION,
                &scope_id,
                "task_blocked",
                json!({"task_id": task_id, "reason": reason}),
            )
            .await;
            ok(record_json(&record))
        }
        Err(response) => response,
    }
}

async fn verify_task(
    State(state): State<AppState>,
    principal: Principal,
    Path((scope_id, task_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let evidence = match required_str(&body, "evidence") {
        Ok(evidence) => evidence,
        Err(response) => return response,
    };
    if let Err(response) = load(&ledger, COLLECTION, &scope_id).await {
        return response;
    }
    match mutate(&ledger, COLLECTION, &scope_id, |current| {
        let task = find_child_mut(current, "tasks", &task_id)?;
        task["state"] = json!("verified");
        task["evidence"] = json!(evidence);
        task["blocked_reason"] = Value::Null;
        task["verified_at"] = json!(crate::routes::iso_now());
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                COLLECTION,
                &scope_id,
                "task_verified",
                json!({"task_id": task_id, "evidence": evidence}),
            )
            .await;
            ok(summary(&record))
        }
        Err(response) => response,
    }
}

async fn list_gates(
    State(state): State<AppState>,
    principal: Principal,
    Path(scope_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => {
            let gates = record
                .body
                .get("gates")
                .cloned()
                .unwrap_or_else(|| json!([]));
            ok(json!({"scope_id": scope_id, "gates": gates}))
        }
        Err(response) => response,
    }
}

async fn run_gate(
    State(state): State<AppState>,
    principal: Principal,
    Path((scope_id, gate)): Path<(String, String)>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    match gate_state(&record.body, &gate) {
        None => return not_found(format!("gate `{gate}`")),
        Some("approved") => return conflict("an approved gate cannot be re-run"),
        _ => {}
    }
    match mutate(&ledger, COLLECTION, &scope_id, |current| {
        let entry = find_child_mut(current, "gates", &gate)?;
        entry["state"] = json!("running");
        entry["started_at"] = json!(crate::routes::iso_now());
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                COLLECTION,
                &scope_id,
                "gate_running",
                json!({"gate": gate}),
            )
            .await;
            ok(record_json(&record))
        }
        Err(response) => response,
    }
}

async fn review_gate(
    State(state): State<AppState>,
    principal: Principal,
    Path((scope_id, gate)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let reviewer = match required_str(&body, "reviewer") {
        Ok(reviewer) => reviewer,
        Err(response) => return response,
    };
    let verdict = match required_str(&body, "verdict") {
        Ok(verdict) => verdict,
        Err(response) => return response,
    };
    if !matches!(verdict.as_str(), "pass" | "fail") {
        return bad("`verdict` must be `pass` or `fail`");
    }
    let note = body.get("note").and_then(Value::as_str).map(str::to_owned);
    if let Err(response) = load(&ledger, COLLECTION, &scope_id).await {
        return response;
    }
    match mutate(&ledger, COLLECTION, &scope_id, |current| {
        let entry = find_child_mut(current, "gates", &gate)?;
        entry["state"] = json!(if verdict == "pass" {
            "reviewed"
        } else {
            "failed"
        });
        entry["reviewer"] = json!(reviewer);
        entry["verdict"] = json!(verdict);
        entry["note"] = json!(note);
        entry["reviewed_at"] = json!(crate::routes::iso_now());
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                COLLECTION,
                &scope_id,
                "gate_reviewed",
                json!({"gate": gate, "reviewer": reviewer, "verdict": verdict}),
            )
            .await;
            ok(record_json(&record))
        }
        Err(response) => response,
    }
}

async fn approve_gate(
    State(state): State<AppState>,
    principal: Principal,
    Path((scope_id, gate)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let approver = match required_str(&body, "approver") {
        Ok(approver) => approver,
        Err(response) => return response,
    };
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let entry = child(&record.body, "gates", &gate);
    let verdict = entry
        .and_then(|entry| entry.get("verdict"))
        .and_then(Value::as_str);
    if verdict != Some("pass") {
        return unprocessable("a gate can only be approved after a `pass` review");
    }
    let approval_id = new_id("approval");
    match mutate(&ledger, COLLECTION, &scope_id, |current| {
        let entry = find_child_mut(current, "gates", &gate)?;
        entry["state"] = json!("approved");
        entry["approval"] = json!({
            "approval_id": approval_id,
            "approver": approver,
            "approved_at": crate::routes::iso_now(),
        });
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                COLLECTION,
                &scope_id,
                "gate_approved",
                json!({"gate": gate, "approver": approver, "approval_id": approval_id}),
            )
            .await;
            ok(record_json(&record))
        }
        Err(response) => response,
    }
}

async fn revoke_gate(
    State(state): State<AppState>,
    principal: Principal,
    Path((scope_id, gate)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let reason = match required_str(&body, "reason") {
        Ok(reason) => reason,
        Err(response) => return response,
    };
    if let Err(response) = load(&ledger, COLLECTION, &scope_id).await {
        return response;
    }
    match mutate(&ledger, COLLECTION, &scope_id, |current| {
        let entry = find_child_mut(current, "gates", &gate)?;
        entry["state"] = json!("revoked");
        entry["revoked_reason"] = json!(reason);
        entry["revoked_at"] = json!(crate::routes::iso_now());
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                COLLECTION,
                &scope_id,
                "gate_revoked",
                json!({"gate": gate, "reason": reason}),
            )
            .await;
            ok(record_json(&record))
        }
        Err(response) => response,
    }
}

async fn gate_approval(
    State(state): State<AppState>,
    principal: Principal,
    Path((scope_id, gate)): Path<(String, String)>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    match child(&record.body, "gates", &gate) {
        Some(entry) => ok(json!({
            "scope_id": scope_id,
            "gate": gate,
            "state": entry.get("state").cloned().unwrap_or(Value::Null),
            "approval": entry.get("approval").cloned().unwrap_or(Value::Null),
        })),
        None => not_found(format!("gate `{gate}`")),
    }
}
async fn schedule_scope(
    State(state): State<AppState>,
    principal: Principal,
    Path(scope_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let at = match required_str(&body, "at") {
        Ok(at) => at,
        Err(response) => return response,
    };
    let mode = body
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("manual")
        .to_owned();
    match transition(
        &ledger,
        COLLECTION,
        &scope_id,
        &["draft", "scheduled"],
        "scheduled",
        "scope_scheduled",
        |current| {
            current["schedule"] =
                json!({"at": at, "mode": mode, "scheduled_at": crate::routes::iso_now()});
            Ok(())
        },
    )
    .await
    {
        Ok(result) => ok(super::record_with_events_json(&result)),
        Err(response) => response,
    }
}

async fn recover_scope(
    State(state): State<AppState>,
    principal: Principal,
    Path(scope_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    if matches!(record.state.as_str(), "completed" | "cancelled") {
        return conflict("a terminal scope cannot be recovered");
    }
    let mut recovered_gates = 0usize;
    let mut recovered_tasks = 0usize;
    match mutate_with_state(&ledger, COLLECTION, &scope_id, Some("active"), |current| {
        if let Some(gates) = current.get_mut("gates").and_then(Value::as_array_mut) {
            for gate in gates {
                if gate.get("state").and_then(Value::as_str) == Some("running") {
                    gate["state"] = json!("pending");
                    gate["recovered_at"] = json!(crate::routes::iso_now());
                    recovered_gates += 1;
                }
            }
        }
        if let Some(dispatches) = current.get_mut("dispatches").and_then(Value::as_array_mut) {
            for dispatch in dispatches {
                if dispatch.get("state").and_then(Value::as_str) == Some("queued") {
                    dispatch["state"] = json!("recovered");
                    recovered_tasks += 1;
                }
            }
        }
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                COLLECTION,
                &scope_id,
                "scope_recovered",
                json!({"gates": recovered_gates, "dispatches": recovered_tasks}),
            )
            .await;
            let mut value = summary(&record);
            value["recovered_gates"] = json!(recovered_gates);
            value["recovered_dispatches"] = json!(recovered_tasks);
            ok(value)
        }
        Err(response) => response,
    }
}

async fn reconciliation(
    State(state): State<AppState>,
    principal: Principal,
    Path(scope_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let dispatches = record
        .body
        .get("dispatches")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut by_state: BTreeMap<String, usize> = BTreeMap::new();
    for dispatch in &dispatches {
        let state = dispatch
            .get("state")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_owned();
        *by_state.entry(state).or_default() += 1;
    }
    let unresolved: Vec<Value> = dispatches
        .iter()
        .filter(|dispatch| {
            !matches!(
                dispatch.get("state").and_then(Value::as_str),
                Some("confirmed") | Some("returned") | Some("launch_failed")
            )
        })
        .cloned()
        .collect();
    ok(json!({
        "scope_id": scope_id,
        "state": record.state,
        "dispatches_by_state": by_state,
        "unresolved": unresolved,
        "reconciled": unresolved.is_empty(),
    }))
}

async fn finalization_preview(
    State(state): State<AppState>,
    principal: Principal,
    Path(scope_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let blockers = block_reasons(&record.body);
    ok(json!({
        "scope_id": scope_id,
        "state": record.state,
        "would_complete": blockers.is_empty(),
        "blocked_by": blockers,
        "contract": record.body.get("contract").cloned().unwrap_or(Value::Null),
        "tasks": record.body.get("tasks").cloned().unwrap_or_else(|| json!([])),
        "gates": record.body.get("gates").cloned().unwrap_or_else(|| json!([])),
    }))
}

async fn finalize_scope(
    State(state): State<AppState>,
    principal: Principal,
    Path(scope_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    if record.state == "completed" {
        return conflict("this scope is already completed");
    }
    if matches!(record.state.as_str(), "cancelled") {
        return conflict("a cancelled scope cannot be finalized");
    }
    let blockers = block_reasons(&record.body);
    if !blockers.is_empty() {
        return unprocessable(blockers.join("; "));
    }
    match transition(
        &ledger,
        COLLECTION,
        &scope_id,
        &["active", "scheduled", "draft"],
        "completed",
        "scope_completed",
        |current| {
            current["finalization"] = json!({
                "finalized_at": crate::routes::iso_now(),
                "contract_revision": current.get("contract")
                    .and_then(|contract| contract.get("revision"))
                    .cloned()
                    .unwrap_or(Value::Null),
            });
            Ok(())
        },
    )
    .await
    {
        Ok(result) => ok(super::record_with_events_json(&result)),
        Err(response) => response,
    }
}
