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
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::Digest;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use phoenix_identity::{Action, Permission, Principal, Resource, Role};

use super::{
    bad, conflict, created, journal, ledger_for, load, mutate,
    new_id, not_found, ok, record_json, required_str, transition, unprocessable,
};
use crate::AppState;

const COLLECTION: &str = "completion_scope";

fn require_completion_read(state: &AppState, principal: &Principal) -> Result<(), Response> {
    crate::routes::browser::require_permission(
        state,
        principal,
        Resource::Workflows,
        Action::Read,
    )
}

fn require_completion_admin(state: &AppState, principal: &Principal) -> Result<(), Response> {
    // Match Alpha's administrator-only mutation contract while retaining the
    // existing single-operator local mode when authentication is disabled.
    if !state.auth.is_enabled() && !principal.is_authenticated() {
        return Ok(());
    }
    let admin_permission = Permission::new(Resource::Workflows, Action::Admin);
    if principal.has_role(Role::Admin) || state.auth.allows(principal, admin_permission) {
        Ok(())
    } else {
        Err(crate::api_error(
            StatusCode::FORBIDDEN,
            "completion mutations require an administrator",
        ))
    }
}

/// Stable Alpha-compatible filters. Phoenix-specific historical events remain
/// visible in the unfiltered stream without being misrepresented as Alpha events.
const COMPLETION_EVENT_KINDS: &[&str] = &[
    "contract.created", "contract.revised", "contract.validation_failed",
    "task.ready", "task.dispatched", "task.started", "task.returned", "task.verified",
    "task.blocked", "dispatch.launch_failed", "dispatch.abandoned", "gate.started",
    "gate.passed", "gate.failed", "gate.stale", "gate.blocked", "evidence.created",
    "evidence.invalidated", "ownership.claimed", "ownership.conflict", "ownership.released",
    "approval.granted", "approval.revoked", "scope.created", "scope.started",
    "scope.reconciliation_failed", "scope.finalized", "scope.handoff_required",
    "scope.cancelled", "budget.exhausted",
];
const COMPLETION_SCOPE_STATUSES: &[&str] = &[
    "planning", "running", "verifying", "complete", "partial", "blocked", "failed",
    "cancelled", "handoff_required",
];
const COMPLETION_TASK_STATES: &[&str] = &[
    "waiting", "ready", "in_flight", "returned", "verifying", "verified", "blocked",
    "abandoned", "failed",
];
const COMPLETION_GATE_STATES: &[&str] = &[
    "pending", "running", "passed", "failed", "stale", "blocked", "waived", "abandoned",
];

fn frontend_scope_status(state: &str) -> &str {
    match state {
        "draft" | "scheduled" => "planning",
        "active" => "running",
        "completed" => "complete",
        other => other,
    }
}

#[derive(Debug, Deserialize)]
struct EventQuery {
    limit: Option<usize>,
    kind: Option<Vec<String>>,
}

fn completion_event_kind(kind: &str, body: &Value) -> String {
    match kind {
        "scope_created" => "scope.created".into(),
        "scope_started" => "scope.started".into(),
        "scope_cancelled" => "scope.cancelled".into(),
        "scope_completed" => "scope.finalized".into(),
        "contract_set" => "contract.created".into(),
        "contract_revised" => "contract.revised".into(),
        "dispatch_queued" => "task.dispatched".into(),
        "dispatch_updated" => match body.get("state").and_then(Value::as_str) {
            Some("confirmed") => "task.started".into(),
            Some("returned") => "task.returned".into(),
            Some("launch_failed") => "dispatch.launch_failed".into(),
            Some("abandoned") => "dispatch.abandoned".into(),
            _ => "dispatch.updated".into(),
        },
        "task_added" => "task.ready".into(),
        "task_blocked" => "task.blocked".into(),
        "task_verified" => "task.verified".into(),
        "gate_running" => "gate.started".into(),
        "gate_reviewed" => match body.get("verdict").and_then(Value::as_str) {
            Some("pass") => "gate.passed".into(),
            Some("fail") => "gate.failed".into(),
            _ => "gate.reviewed".into(),
        },
        "gate_approved" => "approval.granted".into(),
        "gate_revoked" => "approval.revoked".into(),
        // Keep Phoenix-only lifecycle events visible without falsely claiming
        // that they have an Alpha event's semantics.
        "scope_scheduled" => "scope.scheduled".into(),
        "scope_recovered" => "scope.recovered".into(),
        "readiness_scheduled" => "phoenix.task.readiness_recomputed".into(),
        "gates_added" => "phoenix.gates.added".into(),
        other => other.to_owned(),
    }
}

fn completion_event_payload(body: &Value) -> BTreeMap<String, String> {
    let Some(fields) = body.as_object() else {
        return BTreeMap::new();
    };
    fields.iter()
        .filter(|(key, _)| {
            let key = key.to_ascii_lowercase();
            !["secret", "token", "password", "auth", "credential", "cookie", "bearer", "api_key"]
                .iter().any(|sensitive| key.contains(sensitive))
        })
        .filter_map(|(key, value)| {
            let raw = match value {
                Value::String(value) => value.clone(),
                Value::Number(value) => value.to_string(),
                Value::Bool(value) => value.to_string(),
                Value::Null => "null".to_owned(),
                Value::Array(_) | Value::Object(_) => return None,
            };
            let (safe, _) = phoenix_core::redact(&raw);
            Some((key.clone(), safe))
        })
        .collect()
}

fn completion_event_json(event: &phoenix_storage::capability_ledger::LedgerEvent) -> Value {
    json!({
        "event_id": event.event_id,
        "kind": completion_event_kind(&event.kind, &event.body),
        "at": event.at,
        "producer": "phoenix.completion",
        "task_id": event.body.get("task_id").and_then(Value::as_str),
        "gate_id": event.body.get("gate_id").or_else(|| event.body.get("gate")).and_then(Value::as_str),
        "payload": completion_event_payload(&event.body),
    })
}

/// The completion routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/completion/health", get(health))
        .route("/api/completion/checks", get(checks))
        .route(
            "/api/completion/scopes",
            get(list_scopes).post(create_scope),
        )
        .route(
            "/api/completion/scopes/{scope_id}/events",
            get(scope_events),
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

fn gate_definition_digest(gate: &Value) -> String {
    let definition = json!({
        "gate_id": gate.get("gate_id").or_else(|| gate.get("id")),
        "task_id": gate.get("task_id"),
        "title": gate.get("title").or_else(|| gate.get("name")),
        "required": gate.get("required"),
        "kind": gate.get("kind"),
        "check_ref": gate.get("check_ref"),
        "parameters": gate.get("parameters"),
        "expectation": gate.get("expectation"),
        "owner": gate.get("owner"),
        "risk_tier": gate.get("risk_tier"),
        "approval_policy": gate.get("approval_policy"),
        "integration": gate.get("integration"),
    });
    let canonical = serde_json::to_vec(&definition).unwrap_or_default();
    hex::encode(sha2::Sha256::digest(canonical))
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
            gates.iter().all(|gate| {
                gate.get("required").and_then(Value::as_bool) == Some(false)
                    || gate.get("state").and_then(Value::as_str) == Some("approved")
            })
        })
        .unwrap_or(false)
}

fn finalization_blockers(body: &Value) -> Vec<Value> {
    block_reasons(body).into_iter().map(|message| {
        let code = if message.contains("contract") {
            "contract_missing"
        } else if message.contains("task") {
            "tasks_unverified"
        } else {
            "required_gates_unapproved"
        };
        json!({"code": code, "message": message, "subject_id": Value::Null, "kind": "phoenix_ledger"})
    }).collect()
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
    let tasks = record
        .body
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let gates = record
        .body
        .get("gates")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let dispatches = record
        .body
        .get("dispatches")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let contract = record.body.get("contract").filter(|value| !value.is_null());

    // Keep Phoenix's original record fields while publishing the stable
    // frontend summary contract alongside them.
    value["scope_id"] = json!(record.record_id);
    value["owner_id"] = json!(record.owner_id);
    value["thread_id"] = record.body.get("thread_id").cloned().unwrap_or(Value::Null);
    value["mode"] = record.body.get("mode").cloned().unwrap_or(Value::Null);
    value["status"] = json!(frontend_scope_status(&record.state));
    value["status_reason"] = record.body.get("status_reason").cloned().unwrap_or(Value::Null);
    value["request_snapshot"] = record.body.get("description").cloned().unwrap_or(Value::Null);
    value["request_revision"] = contract
        .and_then(|contract| contract.get("revision"))
        .cloned()
        .unwrap_or(Value::Null);
    value["contract_valid"] = Value::Null;
    value["contract_digest"] = Value::Null;
    value["requirements_total"] = json!(contract
        .and_then(|contract| contract.get("acceptance"))
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0));
    value["requirements_met"] = Value::Null;
    value["tasks_total"] = json!(tasks.len());
    value["tasks_verified"] = json!(tasks.iter().filter(|task| {
        task.get("state").and_then(Value::as_str) == Some("verified")
    }).count());
    value["tasks_in_flight"] = json!(tasks.iter().filter(|task| {
        task.get("state").and_then(Value::as_str) == Some("in_progress")
    }).count());
    value["gates_total"] = json!(gates.len());
    value["gates_required"] = if gates.iter().all(|gate| gate.get("required").is_some()) {
        json!(gates.iter().filter(|gate| gate["required"] == true).count())
    } else {
        Value::Null
    };
    value["gates_passed"] = json!(gates.iter().filter(|gate| {
        gate.get("verdict").and_then(Value::as_str) == Some("pass")
    }).count());
    value["gates_stale"] = json!(gates.iter().filter(|gate| {
        gate.get("state").and_then(Value::as_str) == Some("stale")
    }).count());
    value["evidence_total"] = Value::Null;
    value["dispatches_total"] = json!(dispatches.len());
    value["finalize_attempts"] = record.body.get("finalize_attempts").cloned().unwrap_or(Value::Null);
    value["no_progress_count"] = record.body.get("no_progress_count").cloned().unwrap_or(Value::Null);
    value["budget_exhausted"] = record.body.get("budget_exhausted").cloned().unwrap_or(Value::Null);
    value["created_at"] = json!(record.created_at);
    value["updated_at"] = json!(record.updated_at);
    value["finished_at"] = record.body.get("finalization")
        .and_then(|finalization| finalization.get("finalized_at"))
        .cloned()
        .unwrap_or(Value::Null);
    value["final_status"] = record.body.get("finalization")
        .and_then(|finalization| finalization.get("status"))
        .cloned()
        .unwrap_or(Value::Null);
    value["task_count"] = json!(tasks.len());
    value["gate_count"] = json!(gates.len());
    value["dispatch_count"] = json!(dispatches.len());
    value["blocked_by"] = json!(block_reasons(&record.body));
    value
}

fn project_children(body: &Value, collection: &str, id_field: &str, state_field: Option<&str>) -> Value {
    let Some(entries) = body.get(collection).and_then(Value::as_array) else {
        return json!([]);
    };
    Value::Array(entries.iter().cloned().map(|mut entry| {
        if !entry.is_object() {
            return entry;
        }
        if entry.get(id_field).is_none() {
            if let Some(id) = entry.get("id").cloned() {
                entry[id_field] = id;
            }
        }
        if let Some(state_field) = state_field {
            if entry.get(state_field).is_none() {
                if let Some(state) = entry.get("state").cloned() {
                    entry[state_field] = state;
                }
            }
            if id_field == "task_id" {
                entry[state_field] = match entry.get(state_field).and_then(Value::as_str) {
                    Some("pending") => json!("waiting"),
                    Some("in_progress") => json!("in_flight"),
                    _ => entry[state_field].clone(),
                };
            } else if id_field == "gate_id" {
                entry[state_field] = match entry.get(state_field).and_then(Value::as_str) {
                    Some("approved") => json!("passed"),
                    Some("reviewed") if entry.get("verdict").and_then(Value::as_str) == Some("pass") => json!("passed"),
                    Some("revoked") => json!("pending"),
                    _ => entry[state_field].clone(),
                };
                if entry.get("latest_evidence").is_none() {
                    let evidence = match entry.get("evidence") {
                        Some(Value::Array(rows)) => rows.last().cloned(),
                        Some(Value::Object(_)) => entry.get("evidence").cloned(),
                        _ => None,
                    };
                    if let Some(evidence) = evidence {
                        entry["latest_evidence"] = evidence;
                    }
                }
            }
        }
        entry
    }).collect())
}

fn project_contract(scope_id: &str, contract: Option<&Value>) -> Value {
    let Some(contract) = contract.filter(|value| !value.is_null()) else {
        return Value::Null;
    };
    let mut projected = contract.clone();
    if projected.get("contract_id").is_none() {
        projected["contract_id"] = json!(scope_id);
    }
    if projected.get("version").is_none() {
        let version = projected.get("revision").cloned().unwrap_or(Value::Null);
        projected["version"] = version;
    }
    if projected.get("requirements").is_none() {
        let requirements = projected.get("acceptance").cloned().unwrap_or(Value::Null);
        projected["requirements"] = requirements;
    }
    // Phoenix stores the caller's acceptance contract but does not yet run the
    // Alpha validator, so validity/findings/digest are intentionally unknown.
    projected
}

fn normalize_task_entry(input: &Value) -> Result<Value, String> {
    let mut task = match input {
        Value::String(title) if !title.trim().is_empty() => json!({"title": title}),
        Value::Object(_) => input.clone(),
        _ => return Err("each task must be an object or a non-empty title string".into()),
    };
    if task.get("title").and_then(Value::as_str).is_none_or(|title| title.trim().is_empty()) {
        return Err("each task requires a non-empty title".into());
    }
    let id = task.get("task_id").or_else(|| task.get("id"))
        .and_then(Value::as_str).filter(|id| !id.trim().is_empty())
        .map(str::to_owned).unwrap_or_else(|| new_id("task"));
    task["id"] = json!(id.clone());
    task["task_id"] = json!(id);
    if task.get("state").is_none() {
        task["state"] = json!("pending");
    }
    if task.get("evidence").is_none() {
        task["evidence"] = Value::Null;
    }
    if task.get("blocked_reason").is_none() {
        task["blocked_reason"] = Value::Null;
    }
    Ok(task)
}

fn normalize_gate_entry(input: &Value) -> Result<Value, String> {
    let mut gate = match input {
        Value::String(name) if !name.trim().is_empty() => json!({"name": name, "title": name}),
        Value::Object(_) => input.clone(),
        _ => return Err("each gate must be an object or a non-empty name string".into()),
    };
    let name = gate.get("title").or_else(|| gate.get("name"))
        .and_then(Value::as_str).filter(|name| !name.trim().is_empty()).map(str::to_owned);
    let Some(name) = name else {
        return Err("each gate requires a non-empty title or name".into());
    };
    let id = gate.get("gate_id").or_else(|| gate.get("id"))
        .and_then(Value::as_str).filter(|id| !id.trim().is_empty())
        .map(str::to_owned).unwrap_or_else(|| name.clone());
    gate["id"] = json!(id.clone());
    gate["gate_id"] = json!(id);
    if gate.get("name").is_none() {
        gate["name"] = json!(name.clone());
    }
    if gate.get("title").is_none() {
        gate["title"] = json!(name);
    }
    if gate.get("state").is_none() {
        gate["state"] = json!("pending");
    }
    if gate.get("required").is_none() {
        gate["required"] = json!(true);
    }
    for field in ["reviewer", "verdict", "note", "approval"] {
        if gate.get(field).is_none() {
            gate[field] = Value::Null;
        }
    }
    Ok(gate)
}

fn duplicate_child_id(entries: &[Value]) -> Option<String> {
    let mut seen = BTreeSet::new();
    entries.iter().filter_map(|entry| {
        entry.get("id").and_then(Value::as_str).map(str::to_owned)
    }).find(|id| !seen.insert(id.clone()))
}

/// Validate the task/gate graph before it is persisted. The ledger stores the
/// whole scope as one record, so references must resolve within that record and
/// the task dependency graph must remain schedulable.
fn scope_task_id(task: &Value) -> Option<&str> {
    task.get("task_id").or_else(|| task.get("id"))
        .and_then(Value::as_str)
}

fn scope_gate_id(gate: &Value) -> Option<&str> {
    gate.get("gate_id").or_else(|| gate.get("id"))
        .and_then(Value::as_str)
}

fn link_gates_to_tasks(tasks: &mut [Value], gates: &[Value]) {
    for gate in gates {
        let (Some(gate_id), Some(task_id)) = (
            scope_gate_id(gate),
            gate.get("task_id").and_then(Value::as_str),
        ) else {
            continue;
        };
        let Some(task) = tasks.iter_mut().find(|task| scope_task_id(task) == Some(task_id)) else {
            continue;
        };
        let gate_ids = array_mut(task, "gate_ids");
        if !gate_ids.iter().any(|entry| entry.as_str() == Some(gate_id)) {
            gate_ids.push(json!(gate_id));
        }
    }
}

fn validate_scope_graph(tasks: &[Value], gates: &[Value]) -> Result<(), String> {
    let task_ids: BTreeSet<&str> = tasks.iter().filter_map(scope_task_id).collect();
    let gate_ids: BTreeSet<&str> = gates.iter().filter_map(scope_gate_id).collect();
    let mut dependencies: BTreeMap<&str, Vec<&str>> = BTreeMap::new();

    for task in tasks {
        let Some(id) = scope_task_id(task) else {
            return Err("every task requires a stable task id".into());
        };
        let mut seen = BTreeSet::new();
        if let Some(values) = task.get("depends_on") {
            let Some(values) = values.as_array() else {
                return Err(format!("task `{id}` `depends_on` must be an array"));
            };
            for value in values {
                let Some(dependency) = value.as_str() else {
                    return Err(format!("task `{id}` dependencies must be task ids"));
                };
                if dependency == id {
                    return Err(format!("task `{id}` cannot depend on itself"));
                }
                if !task_ids.contains(dependency) {
                    return Err(format!("task `{id}` references unknown dependency `{dependency}`"));
                }
                if !seen.insert(dependency) {
                    return Err(format!("task `{id}` lists dependency `{dependency}` more than once"));
                }
                dependencies.entry(id).or_default().push(dependency);
            }
        }
        if let Some(values) = task.get("gate_ids") {
            let Some(values) = values.as_array() else {
                return Err(format!("task `{id}` `gate_ids` must be an array"));
            };
            for value in values {
                let Some(gate) = value.as_str() else {
                    return Err(format!("task `{id}` gate references must be gate ids"));
                };
                if !gate_ids.contains(gate) {
                    return Err(format!("task `{id}` references unknown gate `{gate}`"));
                }
            }
        }
    }

    for gate in gates {
        let Some(id) = scope_gate_id(gate) else {
            return Err("every gate requires a stable gate id".into());
        };
        if let Some(value) = gate.get("task_id").filter(|value| !value.is_null()) {
            let Some(task) = value.as_str() else {
                return Err(format!("gate `{id}` `task_id` must be a task id"));
            };
            if !task_ids.contains(task) {
                return Err(format!("gate `{id}` references unknown task `{task}`"));
            }
        }
    }

    // Kahn's algorithm avoids recursive traversal, so a deeply nested but
    // otherwise valid scope cannot exhaust the request thread's stack.
    let mut remaining: BTreeMap<&str, usize> = task_ids.iter().map(|id| {
        (*id, dependencies.get(*id).map(Vec::len).unwrap_or_default())
    }).collect();
    let mut dependents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (task, required) in dependencies.iter() {
        for dependency in required {
            dependents.entry(*dependency).or_default().push(*task);
        }
    }
    let mut ready: VecDeque<&str> = remaining.iter()
        .filter_map(|(id, count)| (*count == 0).then_some(*id))
        .collect();
    let mut visited = 0usize;
    while let Some(id) = ready.pop_front() {
        visited += 1;
        if let Some(children) = dependents.get(id) {
            for child in children {
                if let Some(count) = remaining.get_mut(*child) {
                    *count -= 1;
                    if *count == 0 {
                        ready.push_back(*child);
                    }
                }
            }
        }
    }
    if visited != remaining.len() {
        return Err("task dependencies contain a cycle".into());
    }
    Ok(())
}

async fn health(State(state): State<AppState>, principal: Principal) -> Response {
    if let Err(response) = require_completion_read(&state, &principal) {
        return response;
    }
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
    if let Err(response) = require_completion_read(&state, &principal) {
        return response;
    }
    // Only manual.review has a real implementation in Phoenix today. Expose
    // it as the sole registered check and list Alpha's other check references
    // as unavailable so planning clients cannot mistake a known name for an
    // executable capability.
    let available = vec!["manual.review"];
    let unavailable = vec![
        "file.exists", "artifact.parse", "command.run", "pytest.run", "api.request",
    ];
    ok(json!({
        "checks": available,
        "unavailable_checks": unavailable,
        "execution_enabled": false,
        "reverify_modes": ["status", "verify", "reverify"],
        "scope_statuses": COMPLETION_SCOPE_STATUSES,
        "task_states": COMPLETION_TASK_STATES,
        "gate_statuses": COMPLETION_GATE_STATES,
        "event_kinds": COMPLETION_EVENT_KINDS,
        "policy": {"enabled": false, "mode": "observe", "enforcing": false,
                    "guarding": false, "policy_id": Value::Null,
                    "allow_network_checks": false, "preapproved_commands": []},
        "limits": {"max_gate_runs": 0},
    }))
}

async fn list_scopes(
    State(state): State<AppState>,
    principal: Principal,
    Query(params): Query<BTreeMap<String, String>>,
) -> Response {
    if let Err(response) = require_completion_read(&state, &principal) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let limit = match params.get("limit") {
        Some(raw) => match raw.parse::<usize>() {
            Ok(limit) if (1..=500).contains(&limit) => limit,
            _ => return unprocessable("`limit` must be an integer from 1 through 500"),
        },
        None => 100,
    };
    let status = params.get("status").or_else(|| params.get("state"));
    if let Some(status) = status {
        if !COMPLETION_SCOPE_STATUSES.contains(&status.as_str()) {
            return (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({
                    "detail": format!("unknown status {status:?}; expected one of {COMPLETION_SCOPE_STATUSES:?}"),
                    "code": "invalid_filter",
                })),
            )
                .into_response();
        }
    }
    let include_terminal = match params.get("include_terminal") {
        Some(value) => match value.parse::<bool>() {
            Ok(value) => value,
            Err(_) => return unprocessable("`include_terminal` must be `true` or `false`"),
        },
        None => true,
    };
    let thread_id = params.get("thread_id").map(String::as_str);
    if params.get("owner_id").is_some_and(|requested| {
        requested != &crate::memory_owner_for_principal(&principal)
    }) {
        return crate::api_error(
            StatusCode::FORBIDDEN,
            "the SurrealDB completion ledger only exposes the authenticated owner's scopes",
        );
    }
    // `params.get` yields `Option<&String>`; `as_deref()` would stay `&String` (because
    // `&String: Deref<Target = String>`), so map to `&str` explicitly.
    let states: Option<Vec<String>> = match status.map(String::as_str) {
        Some("planning") => Some(vec!["draft".to_owned(), "scheduled".to_owned()]),
        Some("running") => Some(vec!["active".to_owned()]),
        Some("complete") => Some(vec!["completed".to_owned()]),
        Some("cancelled") => Some(vec!["cancelled".to_owned()]),
        Some(_) => Some(Vec::new()),
        None if !include_terminal => Some(vec!["draft".to_owned(), "scheduled".to_owned(), "active".to_owned()]),
        None => None,
    };
    let mut scopes = Vec::new();
    let read_result = if let Some(states) = states {
        let mut failure = None;
        for state in states {
            match ledger.list(COLLECTION, Some(state.as_str()), 500).await {
                Ok(rows) => scopes.extend(rows),
                Err(error) => {
                    failure = Some(error);
                    break;
                }
            }
        }
        failure.map_or(Ok(()), Err)
    } else {
        match ledger.list(COLLECTION, None, 500).await {
            Ok(rows) => {
                scopes = rows;
                Ok(())
            }
            Err(error) => Err(error),
        }
    };
    match read_result {
        Ok(()) => {
            scopes.sort_by(|left, right| right.updated_at.cmp(&left.updated_at));
            scopes.dedup_by(|left, right| left.record_id == right.record_id);
            let rows: Vec<Value> = scopes
                .iter()
                .filter(|scope| {
                    status.as_deref().is_none_or(|wanted| frontend_scope_status(&scope.state) == wanted)
                })
                .filter(|scope| {
                    include_terminal || !matches!(frontend_scope_status(&scope.state), "complete" | "cancelled")
                })
                .filter(|scope| {
                    thread_id.is_none_or(|wanted| {
                        scope.body.get("thread_id").and_then(Value::as_str) == Some(wanted)
                    })
                })
                .take(limit)
                .map(summary)
                .collect();
            ok(json!({
                "reported": true,
                "scope": "owner",
                "scopes": rows,
                "count": rows.len(),
            }))
        }
        Err(error) => super::map_error(error),
    }
}

/// Read the scope journal in the frontend's stable event envelope.
///
/// Ledger pages are capped at 500 rows. We advance the sequence cursor until
/// the requested filtered window is full or the journal is exhausted, allowing
/// the API's 2,000-row contract without increasing the storage page ceiling.
async fn scope_events(
    State(state): State<AppState>,
    principal: Principal,
    Path(scope_id): Path<String>,
    Query(query): Query<EventQuery>,
) -> Response {
    if let Err(response) = require_completion_read(&state, &principal) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Err(response) = load(&ledger, COLLECTION, &scope_id).await {
        return response;
    }

    let kinds: Option<std::collections::BTreeSet<String>> = match query.kind {
        Some(values) if !values.is_empty() => {
            let unknown: Vec<&str> = values
                .iter()
                .map(String::as_str)
                .filter(|kind| !COMPLETION_EVENT_KINDS.contains(kind))
                .collect();
            if !unknown.is_empty() {
                let message = format!(
                    "unknown event kind(s) {unknown:?}; expected one of {COMPLETION_EVENT_KINDS:?}"
                );
                return (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    Json(json!({"detail": message, "code": "invalid_filter"})),
                )
                    .into_response();
            }
            Some(values.into_iter().collect())
        }
        _ => None,
    };

    let limit = query.limit.unwrap_or(200);
    if !(1..=2_000).contains(&limit) {
        return unprocessable("`limit` must be an integer from 1 through 2000");
    }
    let mut after_seq = 0u64;
    let mut output = Vec::with_capacity(limit);
    loop {
        let page = match ledger
            .events(
                COLLECTION,
                &scope_id,
                after_seq,
                phoenix_storage::capability_ledger::MAX_LIST_LIMIT,
            )
            .await
        {
            Ok(page) => page,
            Err(error) => return super::map_error(error),
        };
        if page.is_empty() {
            break;
        }
        let page_len = page.len();
        let mut last_seq = after_seq;
        for event in page {
            last_seq = last_seq.max(event.seq);
            let kind = completion_event_kind(&event.kind, &event.body);
            if kinds.as_ref().is_some_and(|allowed| !allowed.contains(&kind)) {
                continue;
            }
            output.push(completion_event_json(&event));
            if output.len() == limit {
                break;
            }
        }
        if output.len() == limit || page_len < phoenix_storage::capability_ledger::MAX_LIST_LIMIT {
            break;
        }
        // Guard against a malformed adapter response that does not advance the
        // cursor; do not loop forever or silently repeat event rows.
        if last_seq <= after_seq {
            return super::map_error(phoenix_core::PhoenixError::Internal(
                "completion event journal did not advance its sequence cursor".into(),
            ));
        }
        after_seq = last_seq;
    }

    ok(json!({
        "scope_id": scope_id,
        "count": output.len(),
        "events": output,
    }))
}

async fn create_scope(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = require_completion_admin(&state, &principal) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let title = body
        .get("title")
        .or_else(|| body.get("request"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map(str::to_owned);
    let Some(title) = title else {
        return bad("`title` or the original `request` is required");
    };
    let id = body
        .get("scope_id")
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| new_id("scope"));
    if id.len() > 64 {
        return bad("`scope_id` must be at most 64 bytes");
    }
    let mut tasks: Vec<Value> = match body.get("tasks").and_then(Value::as_array) {
        Some(tasks) => match tasks.iter().map(normalize_task_entry).collect() {
            Ok(tasks) => tasks,
            Err(error) => return bad(error),
        },
        None => Vec::new(),
    };
    let gates: Vec<Value> = match body.get("gates").and_then(Value::as_array) {
        Some(gates) => match gates.iter().map(normalize_gate_entry).collect() {
            Ok(gates) => gates,
            Err(error) => return bad(error),
        },
        None => Vec::new(),
    };
    if let Some(id) = duplicate_child_id(&tasks) {
        return bad(format!("duplicate task id `{id}` in scope input"));
    }
    if let Some(id) = duplicate_child_id(&gates) {
        return bad(format!("duplicate gate id `{id}` in scope input"));
    }
    if let Err(error) = validate_scope_graph(&tasks, &gates) {
        return unprocessable(error);
    }
    link_gates_to_tasks(&mut tasks, &gates);
    let acceptance = body
        .get("requirements")
        .or_else(|| body.get("acceptance"))
        .and_then(Value::as_array)
        .cloned();
    let contract = acceptance.filter(|items| !items.is_empty()).map(|items| json!({
        "scope": body.get("scope").cloned().unwrap_or(Value::Null),
        "acceptance": items.clone(),
        "requirements": items,
        "revision": 1,
        "set_at": crate::routes::iso_now(),
    })).unwrap_or(Value::Null);
    let scope = json!({
        "title": title,
        "description": body.get("description").or_else(|| body.get("request")).cloned().unwrap_or(Value::Null),
        "thread_id": body.get("thread_id").cloned().unwrap_or(Value::Null),
        "mode": body.get("mode").cloned().unwrap_or(Value::Null),
        "contract": contract,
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
    if let Err(response) = require_completion_read(&state, &principal) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => ok(json!({
            "scope": summary(&record),
            "contract": project_contract(&scope_id, record.body.get("contract")),
            "tasks": project_children(&record.body, "tasks", "task_id", Some("state")),
            "gates": project_children(&record.body, "gates", "gate_id", Some("status")),
            "dispatches": project_children(&record.body, "dispatches", "dispatch_id", None),
            "ownership": record.body.get("ownership").cloned().unwrap_or(Value::Null),
            "budget": record.body.get("budget").cloned().unwrap_or(Value::Null),
            "final_report": record.body.get("final_report").cloned().unwrap_or(Value::Null),
            "scheduling": record.body.get("schedule").cloned().unwrap_or(Value::Null),
            "mode": record.body.get("mode").cloned().unwrap_or(Value::Null),
            "enforcing": record.body.get("enforcing").cloned().unwrap_or(Value::Null),
            "policy_id": record.body.get("policy_id").cloned().unwrap_or(Value::Null),
        })),
        Err(response) => response,
    }
}

async fn start_scope(
    State(state): State<AppState>,
    principal: Principal,
    Path(scope_id): Path<String>,
) -> Response {
    if let Err(response) = require_completion_admin(&state, &principal) {
        return response;
    }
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
    if let Err(response) = require_completion_admin(&state, &principal) {
        return response;
    }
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
    if let Err(response) = require_completion_read(&state, &principal) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => {
            let mut contract = project_contract(&scope_id, record.body.get("contract"));
            if contract.is_object() {
                contract["scope_id"] = json!(scope_id);
            }
            ok(contract)
        }
        Err(response) => response,
    }
}

async fn set_contract(
    State(state): State<AppState>,
    principal: Principal,
    Path(scope_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = require_completion_admin(&state, &principal) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let criteria = body
        .get("requirements")
        .or_else(|| body.get("acceptance"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if criteria.is_empty() {
        return bad("`requirements` must list at least one acceptance criterion");
    }
    let contract = json!({
        "scope": body.get("scope").cloned().unwrap_or(Value::Null),
        "acceptance": criteria.clone(),
        "requirements": criteria,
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
    if let Err(response) = require_completion_admin(&state, &principal) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let note = match required_str(&body, "note") {
        Ok(note) => note,
        Err(response) => return response,
    };
    let requirements = body
        .get("requirements")
        .or_else(|| body.get("acceptance"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if requirements.is_empty() {
        return bad("`requirements` must list at least one acceptance criterion");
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
            "acceptance": requirements.clone(),
            "requirements": requirements.clone(),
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
    if let Err(response) = require_completion_admin(&state, &principal) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let task_id = body.get("task_id").and_then(Value::as_str)
        .map(str::trim).filter(|id| !id.is_empty()).map(str::to_owned);
    let agent = body.get("agent").and_then(Value::as_str).unwrap_or("").to_owned();
    let target = body.get("target").and_then(Value::as_str)
        .map(str::trim).filter(|target| !target.is_empty())
        .map(str::to_owned).unwrap_or_else(|| agent.clone());
    if task_id.is_none() && target.is_empty() {
        return bad("`task_id` or a legacy `target` is required");
    }
    let dispatch_id = new_id("dispatch");
    let entry = json!({
        "id": dispatch_id.clone(),
        "dispatch_id": dispatch_id,
        "task_id": task_id.clone(),
        "agent": agent.clone(),
        "target": target.clone(),
        "state": "queued",
        "detail": body.get("detail").cloned().unwrap_or(Value::Null),
        "requested_at": crate::routes::iso_now(),
        "created_at": crate::routes::iso_now(),
    });
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    if record.state != "active" {
        return conflict("a completion dispatch requires an active scope");
    }
    if let Some(task_id) = task_id.as_deref() {
        let Some(task) = child(&record.body, "tasks", task_id) else {
            return not_found(format!("task `{task_id}`"));
        };
        if !matches!(task.get("state").and_then(Value::as_str), Some("pending" | "ready")) {
            return conflict("the task is not ready to dispatch");
        }
    }
    if !contract_present(&record.body) {
        return unprocessable("a completion dispatch requires an acceptance contract");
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
                json!({"dispatch_id": dispatch_id, "task_id": task_id, "target": target}),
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
    payload: Value,
) -> Response {
    if let Err(response) = require_completion_admin(&state, &principal) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Err(response) = load(&ledger, COLLECTION, &scope_id).await {
        return response;
    }
    match mutate(&ledger, COLLECTION, &scope_id, |body| {
        let current_state = child(body, "dispatches", &dispatch_id)
            .and_then(|dispatch| dispatch.get("state"))
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let allowed = match next {
            "confirmed" | "launch_failed" => current_state == "queued" || current_state == next,
            "returned" => current_state == "confirmed" || current_state == next,
            _ => false,
        };
        if !allowed {
            return Err(conflict(format!(
                "dispatch `{dispatch_id}` cannot move from `{current_state}` to `{next}`"
            )));
        }
        let task_id = child(body, "dispatches", &dispatch_id)
            .and_then(|dispatch| dispatch.get("task_id"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let dispatch = find_child_mut(body, "dispatches", &dispatch_id)?;
        dispatch["state"] = json!(next);
        dispatch["updated_at"] = json!(crate::routes::iso_now());
        if next == "confirmed" {
            dispatch["started_at"] = json!(crate::routes::iso_now());
        }
        if next == "returned" || next == "launch_failed" {
            dispatch["finished_at"] = json!(crate::routes::iso_now());
        }
        if let Some(detail) = &detail {
            dispatch["detail"] = json!(detail);
        }
        if let Some(fields) = payload.as_object() {
            for (key, value) in fields {
                dispatch[key] = value.clone();
            }
        }
        if let Some(task_id) = task_id {
            let task = find_child_mut(body, "tasks", &task_id)?;
            if next == "confirmed" {
                task["state"] = json!("in_progress");
            } else if next == "returned" {
                task["state"] = json!("returned");
                task["returned_at"] = json!(crate::routes::iso_now());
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
                "dispatch_updated",
                json!({"dispatch_id": dispatch_id, "state": next, "detail": detail, "payload": payload}),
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
    Json(body): Json<Value>,
) -> Response {
    let handle = match required_str(&body, "handle") {
        Ok(handle) => handle,
        Err(response) => return response,
    };
    set_dispatch_state(
        state, principal, scope_id, dispatch_id, "confirmed", None, json!({"handle": handle}),
    ).await
}

async fn return_dispatch(
    State(state): State<AppState>,
    principal: Principal,
    Path((scope_id, dispatch_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let reason = body
        .get("reason")
        .or_else(|| body.get("detail"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let artifacts = body.get("artifacts").cloned().unwrap_or_else(|| json!([]));
    set_dispatch_state(
        state, principal, scope_id, dispatch_id, "returned", reason.clone(),
        json!({"reason": reason, "artifacts": artifacts}),
    ).await
}

async fn failed_dispatch(
    State(state): State<AppState>,
    principal: Principal,
    Path((scope_id, dispatch_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let error = body
        .get("error")
        .or_else(|| body.get("detail"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    if error.as_deref().is_none_or(str::is_empty) {
        return bad("`error` is required for a failed launch");
    }
    set_dispatch_state(
        state,
        principal,
        scope_id,
        dispatch_id,
        "launch_failed",
        error.clone(),
        json!({"error": error}),
    )
    .await
}

async fn list_tasks(
    State(state): State<AppState>,
    principal: Principal,
    Path(scope_id): Path<String>,
) -> Response {
    if let Err(response) = require_completion_read(&state, &principal) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => {
            let tasks = project_children(&record.body, "tasks", "task_id", Some("state"));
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
    if let Err(response) = require_completion_admin(&state, &principal) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let task_inputs: Vec<Value> = match body.get("tasks").and_then(Value::as_array) {
        Some(tasks) => tasks.clone(),
        None => match body.get("title").and_then(Value::as_str) {
            Some(title) if !title.trim().is_empty() => vec![json!({"title": title})],
            _ => return bad("provide a non-empty `tasks` array or `title`"),
        },
    };
    if task_inputs.is_empty() {
        return bad("`tasks` must contain at least one task");
    }
    let tasks: Vec<Value> = match task_inputs.iter().map(normalize_task_entry).collect() {
        Ok(tasks) => tasks,
        Err(error) => return bad(error),
    };
    let gate_inputs = body.get("gates").and_then(Value::as_array).cloned().unwrap_or_default();
    let gates: Vec<Value> = match gate_inputs.iter().map(normalize_gate_entry).collect() {
        Ok(gates) => gates,
        Err(error) => return bad(error),
    };
    if let Some(id) = duplicate_child_id(&tasks) {
        return bad(format!("duplicate task id `{id}` in request"));
    }
    if let Some(id) = duplicate_child_id(&gates) {
        return bad(format!("duplicate gate id `{id}` in request"));
    }
    let task_ids: Vec<String> = tasks.iter()
        .filter_map(|task| task.get("task_id").and_then(Value::as_str).map(str::to_owned))
        .collect();
    let existing = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let mut combined_tasks = existing.body.get("tasks").and_then(Value::as_array)
        .cloned().unwrap_or_default();
    combined_tasks.extend(tasks.clone());
    let mut combined_gates = existing.body.get("gates").and_then(Value::as_array)
        .cloned().unwrap_or_default();
    combined_gates.extend(gates.clone());
    if let Err(error) = validate_scope_graph(&combined_tasks, &combined_gates) {
        return unprocessable(error);
    }
    match mutate(&ledger, COLLECTION, &scope_id, |current| {
        for task in &tasks {
            if task.get("id").and_then(Value::as_str)
                .is_some_and(|id| child(current, "tasks", id).is_some())
            {
                return Err(conflict("task ids must be unique within a scope"));
            }
        }
        for gate in &gates {
            if gate.get("id").and_then(Value::as_str)
                .is_some_and(|id| child(current, "gates", id).is_some())
            {
                return Err(conflict("gate ids must be unique within a scope"));
            }
        }
        array_mut(current, "tasks").extend(tasks.clone());
        array_mut(current, "gates").extend(gates.clone());
        let all_gates = current.get("gates").and_then(Value::as_array).cloned().unwrap_or_default();
        if let Some(all_tasks) = current.get_mut("tasks").and_then(Value::as_array_mut) {
            link_gates_to_tasks(all_tasks, &all_gates);
        }
        Ok(())
    })
    .await
    {
        Ok(record) => {
            for task in &tasks {
                let _ = journal(
                    &ledger,
                    COLLECTION,
                    &scope_id,
                    "task_added",
                    json!({
                        "task_id": task.get("task_id").cloned().unwrap_or(Value::Null),
                        "title": task.get("title").cloned().unwrap_or(Value::Null),
                    }),
                )
                .await;
            }
            if !gates.is_empty() {
                let _ = journal(
                    &ledger,
                    COLLECTION,
                    &scope_id,
                    "gates_added",
                    json!({"gate_count": gates.len(), "task_ids": task_ids}),
                )
                .await;
            }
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
    if let Err(response) = require_completion_admin(&state, &principal) {
        return response;
    }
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
    if let Err(response) = require_completion_admin(&state, &principal) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let mode = body.get("mode").and_then(Value::as_str).unwrap_or("verify");
    if !matches!(mode, "status" | "verify" | "reverify") {
        return unprocessable("`mode` must be `status`, `verify`, or `reverify`");
    }
    let worker = body.get("worker").and_then(Value::as_str).unwrap_or("");
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let Some(task) = child(&record.body, "tasks", &task_id) else {
        return not_found(format!("task `{task_id}`"));
    };
    let task_state = task.get("state").and_then(Value::as_str).unwrap_or("unknown");
    if mode == "status" {
        return ok(json!({
            "task_id": task_id,
            "state": task_state,
            "passed": task_state == "verified",
            "ran": 0,
            "worker": worker,
            "mode": mode,
        }));
    }

    let gate_ids = task.get("gate_ids").and_then(Value::as_array).cloned().unwrap_or_default();
    let gates = record.body.get("gates").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut required_manual = Vec::new();
    let mut unsupported = Vec::new();
    for gate_id in gate_ids.iter().filter_map(Value::as_str) {
        let Some(gate) = gates.iter().find(|gate| {
            gate.get("gate_id").or_else(|| gate.get("id")).and_then(Value::as_str) == Some(gate_id)
        }) else {
            return unprocessable(format!("task `{task_id}` references missing gate `{gate_id}`"));
        };
        if gate.get("required").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        if gate.get("check_ref").and_then(Value::as_str) == Some("manual.review") {
            required_manual.push(gate.clone());
        } else {
            unsupported.push(gate.get("check_ref").and_then(Value::as_str).unwrap_or("unregistered").to_owned());
        }
    }
    if !unsupported.is_empty() {
        return crate::api_error(
            StatusCode::NOT_IMPLEMENTED,
            format!("no Phoenix completion check runner is registered for required check(s): {unsupported:?}"),
        );
    }

    let failed_review = required_manual.iter().find(|gate| {
        gate.get("verdict").and_then(Value::as_str) == Some("fail")
    });
    let missing_reviews: Vec<String> = required_manual.iter().filter_map(|gate| {
        let passed = gate.get("verdict").and_then(Value::as_str) == Some("pass")
            && matches!(gate.get("state").and_then(Value::as_str), Some("reviewed" | "approved"));
        (!passed).then(|| gate.get("gate_id").or_else(|| gate.get("id"))
            .and_then(Value::as_str).unwrap_or("unknown").to_owned())
    }).collect();

    if mode == "reverify" && !required_manual.is_empty() {
        return ok(json!({
            "task_id": task_id,
            "state": task_state,
            "passed": false,
            "ran": 0,
            "worker": worker,
            "mode": mode,
            "not_rerun": required_manual.iter().filter_map(|gate| {
                gate.get("gate_id").or_else(|| gate.get("id")).and_then(Value::as_str)
            }).collect::<Vec<_>>(),
            "reason": "manual reviews require a new human review; prior reviews were not silently reused",
        }));
    }
    if !missing_reviews.is_empty() && failed_review.is_none() {
        return ok(json!({
            "task_id": task_id,
            "state": task_state,
            "passed": false,
            "ran": 0,
            "worker": worker,
            "mode": mode,
            "blocked": missing_reviews,
            "reason": "required manual review evidence is missing",
        }));
    }

    let verified = failed_review.is_none();
    match mutate(&ledger, COLLECTION, &scope_id, |current| {
        let task = find_child_mut(current, "tasks", &task_id)?;
        if verified {
            task["state"] = json!("verified");
            task["blocked_reason"] = Value::Null;
            task["verified_at"] = json!(crate::routes::iso_now());
            task["verification"] = json!({
                "mode": mode,
                "worker": worker,
                "gate_ids": required_manual.iter().filter_map(|gate| {
                    gate.get("gate_id").or_else(|| gate.get("id")).and_then(Value::as_str)
                }).collect::<Vec<_>>(),
                "verified_at": crate::routes::iso_now(),
            });
        } else {
            task["state"] = json!("returned");
            task["blocked_reason"] = json!("a required manual review failed");
        }
        Ok(())
    }).await {
        Ok(record) => {
            if verified {
                let _ = journal(
                    &ledger,
                    COLLECTION,
                    &scope_id,
                    "task_verified",
                    json!({"task_id": task_id, "manual_gate_count": required_manual.len(), "worker": worker}),
                ).await;
            }
            ok(json!({
                "task_id": task_id,
                "state": child(&record.body, "tasks", &task_id)
                    .and_then(|task| task.get("state")).cloned().unwrap_or(Value::Null),
                "passed": verified,
                "ran": 0,
                "worker": worker,
                "mode": mode,
                "reason": if verified { Value::Null } else { json!("a required manual review failed") },
            }))
        }
        Err(response) => response,
    }
}

async fn list_gates(
    State(state): State<AppState>,
    principal: Principal,
    Path(scope_id): Path<String>,
) -> Response {
    if let Err(response) = require_completion_read(&state, &principal) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => {
            let gates = project_children(&record.body, "gates", "gate_id", Some("status"));
            ok(json!({"scope_id": scope_id, "gates": gates}))
        }
        Err(response) => response,
    }
}

async fn run_gate(
    State(state): State<AppState>,
    principal: Principal,
    Path((scope_id, gate)): Path<(String, String)>,
    body: Option<Json<Value>>,
) -> Response {
    if let Err(response) = require_completion_admin(&state, &principal) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let Some(gate_record) = child(&record.body, "gates", &gate) else {
        return not_found(format!("gate `{gate}`"));
    };
    if gate_record.get("check_ref").and_then(Value::as_str) != Some("manual.review") {
        let check_ref = gate_record.get("check_ref").and_then(Value::as_str).unwrap_or("unknown");
        return crate::api_error(
            StatusCode::NOT_IMPLEMENTED,
            format!("Phoenix has no registered check executor for `{check_ref}`; the gate was not run"),
        );
    }
    let worker = body.as_ref().and_then(|Json(body)| body.get("worker"))
        .and_then(Value::as_str).unwrap_or("");
    let evidence_id = new_id("evidence");
    let reason = "manual review does not execute; submit a named human verdict through the review endpoint";
    let evidence = json!({
        "evidence_id": evidence_id,
        "gate_id": gate,
        "task_id": gate_record.get("task_id").cloned().unwrap_or(Value::Null),
        "outcome": "not_run",
        "reason": reason,
        "summary": reason,
        "worker": worker,
        "ended_at": crate::routes::iso_now(),
    });
    match mutate(&ledger, COLLECTION, &scope_id, |current| {
        let entry = find_child_mut(current, "gates", &gate)?;
        array_mut(entry, "evidence").push(evidence.clone());
        if !entry.get("evidence_ids").and_then(Value::as_array)
            .is_some_and(|ids| ids.iter().any(|id| id.as_str() == Some(evidence_id.as_str())))
        {
            array_mut(entry, "evidence_ids").push(json!(evidence_id));
        }
        Ok(())
    }).await {
        Ok(_) => {
            if let Err(response) = journal(
                &ledger,
                COLLECTION,
                &scope_id,
                "evidence.created",
                json!({
                    "evidence_id": evidence_id,
                    "gate_id": gate,
                    "task_id": gate_record.get("task_id").cloned().unwrap_or(Value::Null),
                    "outcome": "not_run",
                    "reason": reason,
                    "worker": worker,
                }),
            ).await {
                return response;
            }
            ok(evidence)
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
    if let Err(response) = require_completion_admin(&state, &principal) {
        return response;
    }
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
    let note = body.get("notes").or_else(|| body.get("note"))
        .and_then(Value::as_str).map(str::to_owned);
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let Some(gate_record) = child(&record.body, "gates", &gate) else {
        return not_found(format!("gate `{gate}`"));
    };
    if gate_record.get("check_ref").and_then(Value::as_str) != Some("manual.review") {
        return unprocessable("human review is only valid for a `manual.review` gate");
    }
    let evidence_id = new_id("evidence");
    let task_id = gate_record.get("task_id").cloned().unwrap_or(Value::Null);
    let evidence = json!({
        "evidence_id": evidence_id,
        "gate_id": gate,
        "task_id": task_id,
        "outcome": if verdict == "pass" { "passed" } else { "failed" },
        "reason": note,
        "summary": note,
        "worker": reviewer,
        "ended_at": crate::routes::iso_now(),
        "context": {"reviewer": reviewer, "verdict": verdict},
    });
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
        entry["latest_evidence"] = evidence.clone();
        array_mut(entry, "evidence").push(evidence.clone());
        entry["approval"] = Value::Null;
        array_mut(entry, "evidence_ids").push(json!(evidence_id));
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
                json!({"gate_id": gate, "task_id": task_id, "evidence_id": evidence_id,
                       "reviewer": reviewer, "verdict": verdict, "notes": note}),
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
    if let Err(response) = require_completion_admin(&state, &principal) {
        return response;
    }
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
    let state = entry
        .and_then(|entry| entry.get("state"))
        .and_then(Value::as_str);
    let verdict = entry
        .and_then(|entry| entry.get("verdict"))
        .and_then(Value::as_str);
    if verdict != Some("pass") || state != Some("reviewed") {
        return unprocessable("a gate can only be approved after a passing review");
    }
    let definition_digest = entry.map(gate_definition_digest).unwrap_or_default();
    let approval_id = new_id("approval");
    match mutate(&ledger, COLLECTION, &scope_id, |current| {
        let entry = find_child_mut(current, "gates", &gate)?;
        entry["state"] = json!("approved");
        entry["approval"] = json!({
            "approval_id": approval_id,
            "approver": approver,
            "approved_at": crate::routes::iso_now(),
            "definition_digest": definition_digest,
            "reason": body.get("reason").cloned().unwrap_or(Value::Null),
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
    if let Err(response) = require_completion_admin(&state, &principal) {
        return response;
    }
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
        if let Some(approval) = entry.get_mut("approval").and_then(Value::as_object_mut) {
            approval.insert("revoked_at".into(), json!(crate::routes::iso_now()));
            approval.insert("revoked_reason".into(), json!(reason));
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
    if let Err(response) = require_completion_read(&state, &principal) {
        return response;
    }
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
            "definition_digest": gate_definition_digest(entry),
            "reason": entry.get("approval").and_then(|approval| approval.get("reason"))
                .cloned().or_else(|| entry.get("note").cloned()).unwrap_or(Value::Null),
            "approval": entry.get("approval").cloned().unwrap_or(Value::Null),
        })),
        None => not_found(format!("gate `{gate}`")),
    }
}
async fn schedule_scope(
    State(state): State<AppState>,
    principal: Principal,
    Path(scope_id): Path<String>,
    body: Option<Json<Value>>,
) -> Response {
    if let Err(response) = require_completion_admin(&state, &principal) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let body = body.map(|Json(body)| body).unwrap_or_else(|| json!({}));
    if let Some(at) = body.get("at").and_then(Value::as_str).filter(|at| !at.trim().is_empty()) {
        let mode = body.get("mode").and_then(Value::as_str).unwrap_or("manual").to_owned();
        return match transition(
            &ledger,
            COLLECTION,
            &scope_id,
            &["draft", "scheduled"],
            "scheduled",
            "scope_scheduled",
            |current| {
                current["schedule"] = json!({
                    "at": at,
                    "mode": mode,
                    "scheduled_at": crate::routes::iso_now(),
                });
                Ok(())
            },
        )
        .await
        {
            Ok(result) => ok(super::record_with_events_json(&result)),
            Err(response) => response,
        };
    }

    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    if record.state != "active" {
        return conflict("readiness scheduling requires an active scope");
    }
    let tasks = record.body.get("tasks").and_then(Value::as_array).cloned().unwrap_or_default();
    let gates = record.body.get("gates").and_then(Value::as_array).cloned().unwrap_or_default();
    if let Err(error) = validate_scope_graph(&tasks, &gates) {
        return unprocessable(format!("scope graph is not schedulable: {error}"));
    }
    let task_ids: std::collections::BTreeSet<String> = tasks.iter().filter_map(|task| {
        task.get("task_id").or_else(|| task.get("id"))
            .and_then(Value::as_str).map(str::to_owned)
    }).collect();
    let verified: std::collections::BTreeSet<String> = tasks.iter().filter_map(|task| {
        (task.get("state").and_then(Value::as_str) == Some("verified"))
            .then(|| task.get("task_id").or_else(|| task.get("id"))
                .and_then(Value::as_str).map(str::to_owned))
            .flatten()
    }).collect();
    let mut dispatchable = Vec::new();
    let updated = match mutate(&ledger, COLLECTION, &scope_id, |current| {
        dispatchable.clear();
        let Some(tasks) = current.get_mut("tasks").and_then(Value::as_array_mut) else {
            return Ok(());
        };
        for task in tasks {
            let state = task.get("state").and_then(Value::as_str).unwrap_or("pending");
            if !matches!(state, "pending" | "ready" | "waiting") {
                continue;
            }
            let task_id = task.get("task_id").or_else(|| task.get("id"))
                .and_then(Value::as_str).map(str::to_owned);
            let dependencies_met = task.get("depends_on").and_then(Value::as_array)
                .map(|dependencies| dependencies.iter().filter_map(Value::as_str)
                    .all(|dependency| verified.contains(dependency)))
                .unwrap_or(true);
            if dependencies_met {
                task["state"] = json!("ready");
                if let Some(task_id) = task_id {
                    dispatchable.push(task_id);
                }
            } else {
                task["state"] = json!("pending");
            }
        }
        current["schedule"] = json!({
            "scheduled_at": crate::routes::iso_now(),
            "dispatchable": dispatchable.clone(),
        });
        Ok(())
    }).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let _ = journal(
        &ledger,
        COLLECTION,
        &scope_id,
        "readiness_scheduled",
        json!({"dispatchable": dispatchable}),
    ).await;
    ok(json!({
        "scope_id": scope_id,
        "state": updated.state,
        "dispatchable": dispatchable,
        "tasks": updated.body.get("tasks").cloned().unwrap_or_else(|| json!([])),
    }))
}

async fn recover_scope(
    State(state): State<AppState>,
    principal: Principal,
    Path(scope_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = require_completion_admin(&state, &principal) {
        return response;
    }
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
    let Some(host_states) = body.get("host_states").and_then(Value::as_object) else {
        return bad("`host_states` must be an object mapping dispatch ids to host states");
    };
    if host_states.is_empty() {
        return bad("`host_states` must contain at least one dispatch state");
    }
    let mut reported_states = BTreeMap::new();
    for (dispatch_id, state) in host_states {
        let Some(state) = state.as_str() else {
            return bad(format!("host state for `{dispatch_id}` must be a string"));
        };
        if !matches!(state, "active" | "finished" | "lost" | "unknown") {
            return bad(format!("unsupported host state `{state}` for dispatch `{dispatch_id}`"));
        }
        reported_states.insert(dispatch_id.clone(), state.to_owned());
    }
    let mut recovered_gates = 0usize;
    let mut changed_dispatches = Vec::new();
    let mut unresolved_dispatches = Vec::new();
    match mutate(&ledger, COLLECTION, &scope_id, |current| {
        changed_dispatches.clear();
        unresolved_dispatches.clear();
        if let Some(gates) = current.get_mut("gates").and_then(Value::as_array_mut) {
            for gate in gates {
                if gate.get("state").and_then(Value::as_str) == Some("running") {
                    gate["state"] = json!("pending");
                    gate["recovered_at"] = json!(crate::routes::iso_now());
                    recovered_gates += 1;
                }
            }
        }
        let dispatches = current.get("dispatches").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut updates = Vec::new();
        for dispatch in dispatches {
            let state = dispatch.get("state").and_then(Value::as_str).unwrap_or("unknown");
            if matches!(state, "returned" | "launch_failed" | "abandoned" | "cancelled") {
                continue;
            }
            let dispatch_id = dispatch.get("dispatch_id").or_else(|| dispatch.get("id"))
                .and_then(Value::as_str).map(str::to_owned).unwrap_or_default();
            if dispatch_id.is_empty() {
                continue;
            }
            let host_state = reported_states.get(&dispatch_id).map(String::as_str).unwrap_or("unknown");
            let next = match (state, host_state) {
                ("queued", "active") | ("confirmed", "active") => None,
                ("queued", "unknown") => Some(("launch_failed", "host has no record of this launch")),
                (_, "finished") => Some(("returned", "host reports finished on reconnect")),
                (_, "lost") => Some(("unknown", "host no longer knows this session")),
                (_, "unknown") => Some(("unknown", "host state could not be read")),
                _ => None,
            };
            let task_id = dispatch.get("task_id").and_then(Value::as_str).map(str::to_owned);
            if let Some((next, reason)) = next {
                updates.push((dispatch_id.clone(), task_id, next, reason));
                changed_dispatches.push(dispatch_id.clone());
                if next == "unknown" {
                    unresolved_dispatches.push(dispatch_id);
                }
            }
        }
        for (dispatch_id, task_id, next, reason) in updates {
            if let Some(dispatch) = current.get_mut("dispatches").and_then(Value::as_array_mut)
                .and_then(|rows| rows.iter_mut().find(|row| {
                    row.get("dispatch_id").or_else(|| row.get("id")).and_then(Value::as_str) == Some(dispatch_id.as_str())
                }))
            {
                dispatch["state"] = json!(next);
                dispatch["recovery_reason"] = json!(reason);
                dispatch["updated_at"] = json!(crate::routes::iso_now());
                if next == "returned" || next == "launch_failed" {
                    dispatch["finished_at"] = json!(crate::routes::iso_now());
                }
            }
            if let Some(task_id) = task_id {
                if let Some(task) = current.get_mut("tasks").and_then(Value::as_array_mut)
                    .and_then(|rows| rows.iter_mut().find(|row| {
                        row.get("task_id").or_else(|| row.get("id")).and_then(Value::as_str) == Some(task_id.as_str())
                    }))
                {
                    if next == "returned" {
                        task["state"] = json!("returned");
                        task["returned_at"] = json!(crate::routes::iso_now());
                    } else if next == "unknown" {
                        task["state"] = json!("blocked");
                        task["blocked_reason"] = json!(reason);
                    }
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
                json!({"gates": recovered_gates, "changed_dispatches": changed_dispatches,
                       "unresolved_dispatches": unresolved_dispatches}),
            )
            .await;
            let mut value = summary(&record);
            value["recovered_gates"] = json!(recovered_gates);
            value["changed_dispatches"] = json!(changed_dispatches);
            value["unresolved_dispatches"] = json!(unresolved_dispatches);
            value["changed"] = json!(changed_dispatches);
            value["expired_claims"] = Value::Null;
            value["unresolved_waves"] = Value::Null;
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
    if let Err(response) = require_completion_read(&state, &principal) {
        return response;
    }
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
        // The Alpha frontend also renders a request/requirements audit here.
        // Phoenix does not yet have the clause matcher or freshness evaluator;
        // keep those unknown instead of inferring a clean reconciliation.
        "basis": Value::Null,
        "clauses_seen": Value::Null,
        "unrepresented": Value::Null,
        "unmet": Value::Null,
        "unverifiable": Value::Null,
        "clean": Value::Null,
        "notes": "Phoenix reconciled persisted dispatch state only; request clause coverage and evidence freshness are not evaluated.",
    }))
}

async fn finalization_preview(
    State(state): State<AppState>,
    principal: Principal,
    Path(scope_id): Path<String>,
) -> Response {
    if let Err(response) = require_completion_read(&state, &principal) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let blockers = finalization_blockers(&record.body);
    let summary = summary(&record);
    let not_rerun: Vec<String> = record.body.get("gates").and_then(Value::as_array)
        .into_iter().flatten()
        .filter(|gate| gate.get("required").and_then(Value::as_bool) != Some(false))
        .filter_map(|gate| gate.get("gate_id").or_else(|| gate.get("id"))
            .and_then(Value::as_str).map(str::to_owned))
        .collect();
    ok(json!({
        "scope_id": scope_id,
        "state": record.state,
        "status": if blockers.is_empty() { "ready" } else { "blocked" },
        "enforced": false,
        "complete": blockers.is_empty(),
        "would_complete": blockers.is_empty(),
        "blockers": blockers,
        "blocked_by": block_reasons(&record.body),
        "checks_ran": Value::Null,
        "checks_passed": Value::Null,
        "checks_failed": Value::Null,
        "checks_stale": Value::Null,
        "checks_not_run": not_rerun.len(),
        "requirements_met": summary.get("requirements_met").cloned().unwrap_or(Value::Null),
        "requirements_total": summary.get("requirements_total").cloned().unwrap_or(Value::Null),
        "not_rerun": not_rerun,
        "reconciliation": Value::Null,
        "summary": "Preview uses Phoenix's persisted scope, task, and approval state; it does not execute gates or claim fresh evidence.",
        "generated_at": crate::routes::iso_now(),
        "attempt": record.body.get("finalize_attempts").cloned().unwrap_or(Value::Null),
        "contract": record.body.get("contract").cloned().unwrap_or(Value::Null),
        "tasks": record.body.get("tasks").cloned().unwrap_or_else(|| json!([])),
        "gates": record.body.get("gates").cloned().unwrap_or_else(|| json!([])),
    }))
}

async fn finalize_scope(
    State(state): State<AppState>,
    principal: Principal,
    Path(scope_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = require_completion_admin(&state, &principal) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let rerun_required = body.get("rerun_required").and_then(Value::as_bool).unwrap_or(true);
    let requested_reruns = match body.get("rerun_gate_ids") {
        Some(Value::Array(ids)) => {
            let mut values = BTreeSet::new();
            for id in ids {
                let Some(id) = id.as_str() else {
                    return bad("every `rerun_gate_ids` entry must be a string");
                };
                values.insert(id.to_owned());
            }
            Some(values)
        }
        Some(Value::Null) | None => None,
        _ => return bad("`rerun_gate_ids` must be an array of gate ids or null"),
    };
    let gates = record.body.get("gates").and_then(Value::as_array).cloned().unwrap_or_default();
    let required_gate_ids: Vec<String> = gates.iter()
        .filter(|gate| gate.get("required").and_then(Value::as_bool) != Some(false))
        .filter_map(|gate| gate.get("gate_id").or_else(|| gate.get("id"))
            .and_then(Value::as_str).map(str::to_owned))
        .collect();
    if let Some(requested) = &requested_reruns {
        let known: BTreeSet<&str> = gates.iter().filter_map(|gate| {
            gate.get("gate_id").or_else(|| gate.get("id")).and_then(Value::as_str)
        }).collect();
        if let Some(unknown) = requested.iter().find(|id| !known.contains(id.as_str())) {
            return not_found(format!("gate `{unknown}`"));
        }
    }
    let selected_reruns: Vec<String> = if rerun_required {
        requested_reruns.map(|ids| ids.into_iter().collect()).unwrap_or_else(|| required_gate_ids.clone())
    } else {
        Vec::new()
    };

    let mut blockers = finalization_blockers(&record.body);
    if record.state == "cancelled" {
        blockers.push(json!({"code": "scope_cancelled", "message": "a cancelled scope cannot be finalized", "subject_id": scope_id, "kind": "lifecycle"}));
    }
    if rerun_required && !selected_reruns.is_empty() {
        blockers.push(json!({
            "code": "check_executor_unavailable",
            "message": "Phoenix has no registered completion check executor; requested gates were not run",
            "subject_id": selected_reruns.first(),
            "kind": "check",
        }));
    }
    let complete = blockers.is_empty() || record.state == "completed";
    let attempt = record.body.get("finalize_attempts").and_then(Value::as_u64).unwrap_or(0) + 1;
    let report = json!({
        "status": if complete { "complete" } else { "blocked" },
        "enforced": true,
        "complete": complete,
        "blockers": if record.state == "completed" { json!([]) } else { json!(blockers) },
        "checks_ran": 0,
        "checks_passed": 0,
        "checks_failed": 0,
        "checks_stale": 0,
        "checks_not_run": if rerun_required { selected_reruns.len() } else { required_gate_ids.len() },
        "requirements_met": Value::Null,
        "requirements_total": summary(&record).get("requirements_total").cloned().unwrap_or(Value::Null),
        "not_rerun": required_gate_ids,
        "reconciliation": Value::Null,
        "summary": if record.state == "completed" {
            "This scope was already finalized."
        } else if complete {
            "Finalized from persisted Phoenix task and gate state; no gates were re-executed."
        } else {
            "Finalization was not applied because blockers remain or a requested check could not run."
        },
        "generated_at": crate::routes::iso_now(),
        "attempt": attempt,
        "scope_status": if complete { "complete" } else { frontend_scope_status(&record.state) },
    });

    if record.state == "completed" {
        return ok(report);
    }
    if complete {
        return match transition(
            &ledger,
            COLLECTION,
            &scope_id,
            &["active", "scheduled", "draft"],
            "completed",
            "scope_completed",
            |current| {
                current["finalize_attempts"] = json!(attempt);
                current["final_report"] = report.clone();
                current["finalization"] = json!({
                    "finalized_at": crate::routes::iso_now(),
                    "contract_revision": current.get("contract")
                        .and_then(|contract| contract.get("revision"))
                        .cloned().unwrap_or(Value::Null),
                });
                Ok(())
            },
        ).await {
            Ok(_) => ok(report),
            Err(response) => response,
        };
    }

    match mutate(&ledger, COLLECTION, &scope_id, |current| {
        current["finalize_attempts"] = json!(attempt);
        current["final_report"] = report.clone();
        Ok(())
    }).await {
        Ok(_) => {
            let _ = journal(
                &ledger,
                COLLECTION,
                &scope_id,
                "scope_finalize_blocked",
                json!({"attempt": attempt, "blockers": blockers}),
            ).await;
            ok(report)
        }
        Err(response) => response,
    }
}
