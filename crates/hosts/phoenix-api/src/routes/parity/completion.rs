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
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path as FsPath, PathBuf};

use phoenix_security::identity::{Action, Permission, Principal, Resource, Role};

use super::completion_engine as engine;
use super::{
    bad, conflict, created, journal, ledger_for, load, mutate, new_id, not_found, ok, record_json,
    required_str, transition, unprocessable,
};
use crate::AppState;

const COLLECTION: &str = "completion_scope";

/// The execution posture every registered check runs under. Only a narrow,
/// explicit surface is exposed: workspace root, shell/network permission and
/// the output ceiling. Checks never see provider keys or unrelated config.
fn check_settings(state: &AppState) -> engine::CheckSettings {
    let workspace = state
        .config
        .security
        .workspace_roots
        .first()
        .cloned()
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    engine::CheckSettings::new(
        workspace,
        state.config.security.allow_shell,
        state.config.security.allow_network,
    )
}

fn workspace_of(settings: &engine::CheckSettings) -> &FsPath {
    &settings.workspace
}

/// Alpha's typed contract refusal envelope: `422` with top-level `detail`,
/// `code`, `findings` and `subject`, while Phoenix's existing `error` field is
/// retained so older local clients keep rendering the failure.
fn contract_invalid(scope_id: &str, findings: &[Value]) -> Response {
    let detail = format!(
        "contract for scope `{scope_id}` has {} blocking findings; work may not start",
        findings.len()
    );
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(json!({
            "error": detail,
            "detail": detail,
            "code": "contract_invalid",
            "findings": findings,
            "subject": scope_id,
        })),
    )
        .into_response()
}

fn require_completion_read(state: &AppState, principal: &Principal) -> Result<(), Response> {
    crate::routes::browser::require_permission(state, principal, Resource::Workflows, Action::Read)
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
    "contract.created",
    "contract.revised",
    "contract.validation_failed",
    "task.ready",
    "task.dispatched",
    "task.started",
    "task.returned",
    "task.verified",
    "task.blocked",
    "dispatch.launch_failed",
    "dispatch.abandoned",
    "gate.started",
    "gate.passed",
    "gate.failed",
    "gate.stale",
    "gate.blocked",
    "evidence.created",
    "evidence.invalidated",
    "ownership.claimed",
    "ownership.conflict",
    "ownership.released",
    "approval.granted",
    "approval.revoked",
    "scope.created",
    "scope.started",
    "scope.reconciliation_failed",
    "scope.finalized",
    "scope.handoff_required",
    "scope.cancelled",
    "budget.exhausted",
];
const COMPLETION_SCOPE_STATUSES: &[&str] = &[
    "planning",
    "running",
    "verifying",
    "complete",
    "partial",
    "blocked",
    "failed",
    "cancelled",
    "handoff_required",
];
const COMPLETION_TASK_STATES: &[&str] = &[
    "waiting",
    "ready",
    "in_flight",
    "returned",
    "verifying",
    "verified",
    "blocked",
    "abandoned",
    "failed",
];
const COMPLETION_GATE_STATES: &[&str] = &[
    "pending",
    "running",
    "passed",
    "failed",
    "stale",
    "blocked",
    "waived",
    "abandoned",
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
            Some("confirmed") | Some("started") => "task.started".into(),
            Some("returned") => "task.returned".into(),
            Some("launch_failed") => "dispatch.launch_failed".into(),
            Some("abandoned") | Some("cancelled") => "dispatch.abandoned".into(),
            Some("requested") | Some("queued") => "task.dispatched".into(),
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
    fields
        .iter()
        .filter(|(key, _)| {
            let key = key.to_ascii_lowercase();
            ![
                "secret",
                "token",
                "password",
                "auth",
                "credential",
                "cookie",
                "bearer",
                "api_key",
            ]
            .iter()
            .any(|sensitive| key.contains(sensitive))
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

fn completion_event_json(
    event: &phoenix_storage_surrealdb::capability_ledger::LedgerEvent,
) -> Value {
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

fn task_readiness(body: &Value, task: &Value) -> (bool, String, Vec<String>) {
    let id = engine::task_id(task).unwrap_or("");
    let state = engine::task_state(task);
    if matches!(state.as_str(), "verified" | "abandoned" | "failed") {
        return (false, format!("task is {state} (terminal)"), Vec::new());
    }
    if matches!(state.as_str(), "in_flight" | "returned" | "verifying") {
        return (false, format!("task is already {state}"), Vec::new());
    }
    let tasks = body
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut blocking = Vec::new();
    let mut reasons = Vec::new();
    for dependency in task
        .get("depends_on")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        match tasks
            .iter()
            .find(|candidate| engine::task_id(candidate) == Some(dependency))
        {
            None => {
                blocking.push(dependency.to_owned());
                reasons.push(format!("dependency `{dependency}` does not exist"));
            }
            Some(dependency_task) => {
                let dependency_state = engine::task_state(dependency_task);
                if dependency_state != "verified" {
                    blocking.push(dependency.to_owned());
                    reasons.push(format!(
                        "dependency `{dependency}` is {dependency_state}, not verified"
                    ));
                }
            }
        }
    }
    if task.get("integration").and_then(Value::as_bool) == Some(true) {
        for child in tasks
            .iter()
            .filter(|candidate| candidate.get("parent_id").and_then(Value::as_str) == Some(id))
        {
            if engine::task_state(child) != "verified" {
                let child_id = engine::task_id(child).unwrap_or("");
                blocking.push(child_id.to_owned());
                reasons.push(format!(
                    "child task `{child_id}` is {}, not verified",
                    engine::task_state(child)
                ));
            }
        }
    }
    let unresolved: Vec<String> = body
        .get("dispatches")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|dispatch| {
            dispatch.get("task_id").and_then(Value::as_str) == Some(id)
                && matches!(
                    dispatch.get("state").and_then(Value::as_str),
                    Some("requested" | "queued" | "started" | "confirmed" | "unknown")
                )
        })
        .filter_map(|dispatch| {
            dispatch
                .get("dispatch_id")
                .or_else(|| dispatch.get("id"))
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .collect();
    if !blocking.is_empty() {
        return (false, reasons.join("; "), blocking);
    }
    if !unresolved.is_empty() {
        return (
            false,
            format!("dispatch {unresolved:?} for this task is unresolved"),
            unresolved,
        );
    }
    if state == "blocked" {
        let reason = task
            .get("blocked_reason")
            .and_then(Value::as_str)
            .unwrap_or("the task is blocked");
        return (false, format!("task is blocked: {reason}"), Vec::new());
    }
    (true, String::new(), Vec::new())
}

/// The scheduling buckets the UI renders: ready, waiting, in flight and
/// blocked, plus why each non-terminal task is or is not dispatchable.
fn scheduling_view(body: &Value) -> Value {
    let mut tasks = body
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    tasks.sort_by(|left, right| {
        let depth = |task: &Value| task.get("depth").and_then(Value::as_u64).unwrap_or(0);
        depth(left)
            .cmp(&depth(right))
            .then_with(|| engine::task_id(left).cmp(&engine::task_id(right)))
    });
    let mut ready = Vec::new();
    let mut waiting = Vec::new();
    let mut in_flight = Vec::new();
    let mut blocked = Vec::new();
    let mut verdicts = serde_json::Map::new();
    for task in &tasks {
        let Some(id) = engine::task_id(task) else {
            continue;
        };
        let state = engine::task_state(task);
        let (dispatchable, reason, blocking) = task_readiness(body, task);
        verdicts.insert(
            id.to_owned(),
            json!({
                "task_id": id,
                "ready": dispatchable,
                "reason": reason,
                "blocking": blocking,
            }),
        );
        match state.as_str() {
            "in_flight" | "returned" | "verifying" | "submitted" => {
                in_flight.push(json!(id));
            }
            "blocked" | "failed" | "abandoned" => {
                blocked.push(json!({
                    "task_id": id,
                    "reason": task.get("blocked_reason").and_then(Value::as_str).unwrap_or(&reason),
                }));
            }
            "verified" => {}
            _ => {
                if dispatchable {
                    ready.push(json!(id));
                } else {
                    waiting.push(json!(id));
                }
            }
        }
    }
    json!({
        "ready": ready,
        "waiting": waiting,
        "in_flight": in_flight,
        "blocked": blocked,
        "dispatchable": ready.clone(),
        "verdicts": verdicts,
    })
}

fn promote_ready_tasks(body: &mut Value, now: &str) -> Vec<String> {
    let tasks = body
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut promote = Vec::new();
    for task in &tasks {
        if engine::task_state(task) != "waiting" {
            continue;
        }
        if task_readiness(body, task).0 {
            if let Some(id) = engine::task_id(task) {
                promote.push(id.to_owned());
            }
        }
    }
    let mut promoted = Vec::new();
    if let Some(tasks) = body.get_mut("tasks").and_then(Value::as_array_mut) {
        for task in tasks.iter_mut() {
            let Some(id) = engine::task_id(task).map(str::to_owned) else {
                continue;
            };
            if promote.contains(&id) && engine::task_state(task) == "waiting" {
                task["state"] = json!("ready");
                task["blocked_reason"] = Value::Null;
                task["updated_at"] = json!(now);
                promoted.push(id);
            }
        }
    }
    promoted
}

/// Insert evidence exactly once. A retried optimistic mutation must not
/// duplicate a row that is already present under the same id.
fn insert_evidence_once(body: &mut Value, gate_id_value: &str, evidence: &Value) {
    let id = evidence
        .get("evidence_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !id.is_empty()
        && body
            .get("evidence")
            .and_then(Value::as_object)
            .map(|store| store.contains_key(id))
            .unwrap_or(false)
    {
        return;
    }
    engine::insert_evidence(body, gate_id_value, evidence.clone());
}

/// Waves that still owe an answer, with honest per-state counts.
fn unresolved_waves(body: &Value) -> Vec<Value> {
    let mut waves: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for dispatch in body
        .get("dispatches")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(wave_id) = dispatch.get("wave_id").and_then(Value::as_str) else {
            continue;
        };
        waves
            .entry(wave_id.to_owned())
            .or_default()
            .push(dispatch.clone());
    }
    waves
        .into_iter()
        .filter_map(|(wave_id, rows)| {
            let count = |state: &str| {
                rows.iter()
                    .filter(|row| row.get("state").and_then(Value::as_str) == Some(state))
                    .count()
            };
            let unknown = rows
                .iter()
                .filter(|row| {
                    matches!(
                        row.get("state").and_then(Value::as_str),
                        Some("unknown" | "requested")
                    )
                })
                .count();
            let unresolved: Vec<Value> = rows
                .iter()
                .filter(|row| {
                    matches!(
                        row.get("state").and_then(Value::as_str),
                        Some("requested" | "queued" | "started" | "confirmed" | "unknown")
                    )
                })
                .filter_map(|row| {
                    row.get("dispatch_id")
                        .or_else(|| row.get("id"))
                        .and_then(Value::as_str)
                        .map(|id| json!(id))
                })
                .collect();
            if unresolved.is_empty() {
                return None;
            }
            Some(json!({
                "wave_id": wave_id,
                "requested": count("requested") + count("queued"),
                "started": count("started") + count("confirmed"),
                "returned": count("returned"),
                "launch_failed": count("launch_failed"),
                "cancelled": count("cancelled") + count("abandoned"),
                "unknown": unknown,
                "terminal": false,
                "partial": count("started") + count("confirmed") > 0
                    && count("launch_failed") > 0,
                "unresolved": unresolved,
            }))
        })
        .collect()
}

fn gate_definition_digest(gate: &Value, workspace: &FsPath) -> String {
    engine::gate_definition_digest(gate, workspace, None)
}

fn tasks_verified(body: &Value) -> bool {
    body.get("tasks")
        .and_then(Value::as_array)
        .map(|tasks| {
            !tasks.is_empty()
                && tasks
                    .iter()
                    .all(|task| engine::task_state(task) == "verified")
        })
        .unwrap_or(false)
}

fn gates_approved(body: &Value) -> bool {
    body.get("gates")
        .and_then(Value::as_array)
        .map(|gates| {
            gates.iter().all(|gate| {
                gate.get("required").and_then(Value::as_bool) == Some(false)
                    || engine::gate_status(gate) == "passed"
            })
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

fn evidence_total(body: &Value) -> usize {
    if let Some(store) = body.get("evidence").and_then(Value::as_object) {
        if !store.is_empty() {
            return store.len();
        }
    }
    body.get("gates")
        .and_then(Value::as_array)
        .map(|gates| {
            gates
                .iter()
                .map(|gate| {
                    gate.get("evidence_ids")
                        .and_then(Value::as_array)
                        .map(Vec::len)
                        .unwrap_or_else(|| {
                            gate.get("evidence")
                                .and_then(Value::as_array)
                                .map(Vec::len)
                                .unwrap_or(0)
                        })
                })
                .sum()
        })
        .unwrap_or(0)
}

fn summary(
    record: &phoenix_storage_surrealdb::capability_ledger::LedgerRecord,
    workspace: &FsPath,
) -> Value {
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
    let requirements: Vec<Value> = contract
        .and_then(|contract| contract.get("requirements"))
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| {
            contract
                .and_then(|contract| contract.get("acceptance"))
                .and_then(Value::as_array)
                .cloned()
        })
        .unwrap_or_default();
    let statuses = engine::requirement_statuses(&record.body, workspace);
    let requirements_met = requirements
        .iter()
        .filter(|requirement| {
            statuses
                .get(requirement_id_string(requirement).as_str())
                .map(String::as_str)
                == Some("met")
        })
        .count();

    // Keep Phoenix's original record fields while publishing the stable
    // frontend summary contract alongside them.
    value["scope_id"] = json!(record.record_id);
    value["owner_id"] = json!(record.owner_id);
    value["thread_id"] = record.body.get("thread_id").cloned().unwrap_or(Value::Null);
    value["mode"] = record.body.get("mode").cloned().unwrap_or(Value::Null);
    value["status"] = json!(frontend_scope_status(&record.state));
    value["status_reason"] = record
        .body
        .get("status_reason")
        .cloned()
        .unwrap_or(Value::Null);
    let snapshot = record
        .body
        .get("request_snapshot")
        .and_then(Value::as_str)
        .or_else(|| record.body.get("description").and_then(Value::as_str))
        .or_else(|| record.body.get("title").and_then(Value::as_str))
        .unwrap_or("");
    value["request_snapshot"] = json!(snapshot.chars().take(400).collect::<String>());
    value["request_revision"] = contract
        .and_then(|contract| {
            contract
                .get("request_revision")
                .or_else(|| contract.get("revision"))
        })
        .cloned()
        .unwrap_or(Value::Null);
    value["contract_valid"] = contract
        .and_then(|contract| contract.get("valid"))
        .cloned()
        .unwrap_or(Value::Null);
    value["contract_digest"] = contract
        .and_then(|contract| contract.get("digest"))
        .cloned()
        .unwrap_or(Value::Null);
    value["requirements_total"] = json!(requirements.len());
    value["requirements_met"] = json!(requirements_met);
    value["tasks_total"] = json!(tasks.len());
    value["tasks_verified"] = json!(tasks
        .iter()
        .filter(|task| engine::task_state(task) == "verified")
        .count());
    value["tasks_in_flight"] = json!(tasks
        .iter()
        .filter(|task| {
            matches!(
                engine::task_state(task).as_str(),
                "in_flight" | "returned" | "verifying"
            )
        })
        .count());
    value["gates_total"] = json!(gates.len());
    value["gates_required"] = json!(gates
        .iter()
        .filter(|gate| gate.get("required").and_then(Value::as_bool) != Some(false))
        .count());
    value["gates_passed"] = json!(gates
        .iter()
        .filter(|gate| engine::gate_status(gate) == "passed")
        .count());
    value["gates_stale"] = json!(gates
        .iter()
        .filter(|gate| engine::gate_status(gate) == "stale")
        .count());
    value["evidence_total"] = json!(evidence_total(&record.body));
    value["dispatches_total"] = json!(dispatches.len());
    value["finalize_attempts"] = record
        .body
        .get("finalize_attempts")
        .cloned()
        .unwrap_or(Value::Null);
    value["no_progress_count"] = record
        .body
        .get("no_progress_count")
        .cloned()
        .unwrap_or(Value::Null);
    value["budget_exhausted"] = record
        .body
        .get("budget_exhausted")
        .cloned()
        .unwrap_or(Value::Null);
    value["created_at"] = json!(record.created_at);
    value["updated_at"] = json!(record.updated_at);
    value["finished_at"] = record
        .body
        .get("finalization")
        .and_then(|finalization| finalization.get("finalized_at"))
        .cloned()
        .unwrap_or(Value::Null);
    value["final_status"] = record
        .body
        .get("final_report")
        .and_then(|report| report.get("status"))
        .or_else(|| {
            record
                .body
                .get("finalization")
                .and_then(|finalization| finalization.get("status"))
        })
        .cloned()
        .unwrap_or(Value::Null);
    value["task_count"] = json!(tasks.len());
    value["gate_count"] = json!(gates.len());
    value["dispatch_count"] = json!(dispatches.len());
    value["blocked_by"] = json!(block_reasons(&record.body));
    value
}

fn requirement_id_string(requirement: &Value) -> String {
    requirement
        .get("requirement_id")
        .or_else(|| requirement.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned()
}

fn project_children(
    body: &Value,
    collection: &str,
    id_field: &str,
    state_field: Option<&str>,
) -> Value {
    let Some(entries) = body.get(collection).and_then(Value::as_array) else {
        return json!([]);
    };
    let all_tasks = body
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Value::Array(
        entries
            .iter()
            .cloned()
            .map(|mut entry| {
                if !entry.is_object() {
                    return entry;
                }
                if entry.get(id_field).is_none() {
                    if let Some(id) = entry.get("id").cloned() {
                        entry[id_field] = id;
                    }
                }
                if let Some(state_field) = state_field {
                    if id_field == "task_id" {
                        entry[state_field] = json!(engine::task_state(&entry));
                        let task_id = engine::task_id(&entry).unwrap_or("").to_owned();
                        entry["children"] = json!(all_tasks
                            .iter()
                            .filter(|candidate| {
                                candidate.get("parent_id").and_then(Value::as_str)
                                    == Some(task_id.as_str())
                            })
                            .filter_map(engine::task_id)
                            .collect::<Vec<_>>());
                        let gate_statuses = entry
                            .get("gate_ids")
                            .and_then(Value::as_array)
                            .map(|ids| {
                                let gates = body
                                    .get("gates")
                                    .and_then(Value::as_array)
                                    .cloned()
                                    .unwrap_or_default();
                                ids.iter()
                                    .filter_map(Value::as_str)
                                    .map(|id| {
                                        let status = gates
                                            .iter()
                                            .find(|gate| engine::gate_id(gate) == Some(id))
                                            .map(engine::gate_status)
                                            .unwrap_or_else(|| "pending".to_owned());
                                        (id.to_owned(), json!(status))
                                    })
                                    .collect::<serde_json::Map<String, Value>>()
                            })
                            .unwrap_or_default();
                        entry["gate_statuses"] = Value::Object(gate_statuses);
                        let state = engine::task_state(&entry);
                        entry["dispatchable"] = json!(state == "ready");
                        entry["readiness_reason"] = json!(match state.as_str() {
                            "ready" => "dependencies verified and the task is dispatchable",
                            "waiting" | "pending" => "waiting for dependencies to be verified",
                            "in_flight" => "a dispatch is running",
                            _ => "",
                        });
                        entry["blocking"] = json!(entry
                            .get("depends_on")
                            .and_then(Value::as_array)
                            .cloned()
                            .unwrap_or_default());
                    } else if id_field == "gate_id" {
                        entry[state_field] = json!(engine::gate_status(&entry));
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
                        let digest = entry
                            .get("definition_digest")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let approved = entry
                            .get("approval")
                            .and_then(|approval| approval.get("definition_digest"))
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        entry["approval_live"] = json!(!digest.is_empty() && digest == approved);
                        if entry.get("last_failure").is_none() {
                            entry["last_failure"] =
                                json!(entry.get("note").and_then(Value::as_str).unwrap_or(""));
                        }
                    } else {
                        if entry.get(state_field).is_none() {
                            if let Some(state) = entry.get("state").cloned() {
                                entry[state_field] = state;
                            }
                        }
                    }
                }
                entry
            })
            .collect(),
    )
}

fn project_contract(scope_id: &str, contract: Option<&Value>) -> Value {
    let Some(contract) = contract.filter(|value| !value.is_null()) else {
        return Value::Null;
    };
    let mut projected = contract.clone();
    if projected.get("contract_id").is_none() {
        projected["contract_id"] = json!(scope_id);
    }
    if projected.get("requirements").is_none() {
        projected["requirements"] = projected
            .get("acceptance")
            .cloned()
            .unwrap_or_else(|| json!([]));
    }
    if projected.get("version").is_none() {
        projected["version"] = projected
            .get("revision")
            .cloned()
            .unwrap_or_else(|| json!(1));
    }
    if projected.get("request_revision").is_none() {
        projected["request_revision"] = projected
            .get("revision")
            .cloned()
            .unwrap_or_else(|| json!(1));
    }
    if projected.get("mode").is_none() {
        projected["mode"] = json!("normal");
    }
    if projected.get("findings").is_none() {
        projected["findings"] = json!([]);
    }
    if projected.get("valid").is_none() {
        // Legacy Phoenix contracts predate deterministic validation; report the
        // reading as unknown rather than silently claiming it was validated.
        projected["valid"] = Value::Null;
    }
    if projected.get("digest").is_none() {
        projected["digest"] = json!(engine::contract_digest(&projected));
    }
    projected
}

fn normalize_task_entry(input: &Value) -> Result<Value, String> {
    let mut task = match input {
        Value::String(title) if !title.trim().is_empty() => json!({"title": title}),
        Value::Object(_) => input.clone(),
        _ => return Err("each task must be an object or a non-empty title string".into()),
    };
    if task
        .get("title")
        .and_then(Value::as_str)
        .is_none_or(|title| title.trim().is_empty())
    {
        return Err("each task requires a non-empty title".into());
    }
    let id = task
        .get("task_id")
        .or_else(|| task.get("id"))
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| new_id("task"));
    task["id"] = json!(id.clone());
    task["task_id"] = json!(id);
    let state = task
        .get("state")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| "waiting".to_owned());
    task["state"] = json!(state);
    for (field, default) in [
        ("objective", json!("")),
        ("parent_id", Value::Null),
        ("owner", json!("")),
        ("blocked_reason", Value::Null),
    ] {
        if task.get(field).is_none() {
            task[field] = default;
        }
    }
    for field in [
        "depends_on",
        "gate_ids",
        "owns",
        "expected_outputs",
        "dispatch_ids",
    ] {
        if !task.get(field).map(Value::is_array).unwrap_or(false) {
            task[field] = json!([]);
        }
    }
    for (field, default) in [
        ("integration", json!(false)),
        ("attempts", json!(0)),
        ("max_attempts", json!(3)),
        ("depth", json!(0)),
    ] {
        if task.get(field).is_none() {
            task[field] = default;
        }
    }
    if task.get("evidence").is_none() {
        task["evidence"] = Value::Null;
    }
    Ok(task)
}

fn gate_kind_for(check_ref: &str) -> &'static str {
    match check_ref {
        "command.run" => "command",
        "pytest.run" => "pytest",
        "file.exists" => "file",
        "artifact.parse" => "artifact",
        "api.request" => "api",
        "manual.review" => "manual_review",
        _ => "registered",
    }
}

fn normalize_gate_entry(input: &Value) -> Result<Value, String> {
    let mut gate = match input {
        Value::String(name) if !name.trim().is_empty() => json!({"name": name, "title": name}),
        Value::Object(_) => input.clone(),
        _ => return Err("each gate must be an object or a non-empty name string".into()),
    };
    let name = gate
        .get("title")
        .or_else(|| gate.get("name"))
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty())
        .map(str::to_owned);
    let Some(name) = name else {
        return Err("each gate requires a non-empty title or name".into());
    };
    let id = gate
        .get("gate_id")
        .or_else(|| gate.get("id"))
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| new_id("gate"));
    gate["id"] = json!(id.clone());
    gate["gate_id"] = json!(id);
    if gate.get("name").is_none() {
        gate["name"] = json!(name.clone());
    }
    if gate.get("title").is_none() {
        gate["title"] = json!(name);
    }
    let check_ref = gate
        .get("check_ref")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .map(str::to_owned);
    if let Some(check_ref) = &check_ref {
        gate["check_ref"] = json!(check_ref);
        if gate.get("kind").is_none() {
            gate["kind"] = json!(gate_kind_for(check_ref));
        }
    } else if gate.get("kind").is_none() {
        // Legacy Phoenix gates did not name a check implementation. They stay
        // readable and reviewable but cannot be executed by a registered check.
        gate["kind"] = json!("registered");
    }
    if gate.get("parameters").is_none() {
        gate["parameters"] = json!({});
    }
    if gate.get("expectation").is_none() {
        gate["expectation"] = json!({});
    }
    if gate.get("status").is_none() {
        if let Some(state) = gate.get("state").and_then(Value::as_str) {
            gate["status"] = json!(state);
        } else {
            gate["status"] = json!("pending");
        }
    }
    if gate.get("state").is_none() {
        gate["state"] = gate
            .get("status")
            .cloned()
            .unwrap_or_else(|| json!("pending"));
    }
    if gate.get("required").is_none() {
        gate["required"] = json!(true);
    }
    for (field, default) in [
        ("owner", json!("")),
        ("risk_tier", json!("low")),
        ("approval_policy", json!("automatic")),
        ("integration", json!(false)),
        ("created_from_request_revision", json!(1)),
        ("attempts", json!(0)),
        ("last_failure", json!("")),
        ("waiver_reason", json!("")),
        ("definition_digest", json!("")),
    ] {
        if gate.get(field).is_none() {
            gate[field] = default;
        }
    }
    for field in ["evidence_ids"] {
        if !gate.get(field).map(Value::is_array).unwrap_or(false) {
            gate[field] = json!([]);
        }
    }
    if gate.get("evidence").is_none() {
        gate["evidence"] = json!([]);
    }
    for field in ["reviewer", "verdict", "note", "approval", "latest_evidence"] {
        if gate.get(field).is_none() {
            gate[field] = Value::Null;
        }
    }
    Ok(gate)
}

fn duplicate_child_id(entries: &[Value]) -> Option<String> {
    let mut seen = BTreeSet::new();
    entries
        .iter()
        .filter_map(|entry| entry.get("id").and_then(Value::as_str).map(str::to_owned))
        .find(|id| !seen.insert(id.clone()))
}

/// Validate the task/gate graph before it is persisted. The ledger stores the
/// whole scope as one record, so references must resolve within that record and
/// the task dependency graph must remain schedulable.
fn scope_task_id(task: &Value) -> Option<&str> {
    task.get("task_id")
        .or_else(|| task.get("id"))
        .and_then(Value::as_str)
}

fn scope_gate_id(gate: &Value) -> Option<&str> {
    gate.get("gate_id")
        .or_else(|| gate.get("id"))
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
        let Some(task) = tasks
            .iter_mut()
            .find(|task| scope_task_id(task) == Some(task_id))
        else {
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
                    return Err(format!(
                        "task `{id}` references unknown dependency `{dependency}`"
                    ));
                }
                if !seen.insert(dependency) {
                    return Err(format!(
                        "task `{id}` lists dependency `{dependency}` more than once"
                    ));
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
    let mut remaining: BTreeMap<&str, usize> = task_ids
        .iter()
        .map(|id| (*id, dependencies.get(*id).map(Vec::len).unwrap_or_default()))
        .collect();
    let mut dependents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (task, required) in dependencies.iter() {
        for dependency in required {
            dependents.entry(*dependency).or_default().push(*task);
        }
    }
    let mut ready: VecDeque<&str> = remaining
        .iter()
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
    let settings = check_settings(&state);
    let scopes = match ledger.list(COLLECTION, None, 500).await {
        Ok(scopes) => scopes,
        Err(error) => {
            // An unreadable ledger must not read as "nothing recorded".
            return super::map_error(error);
        }
    };
    let mut by_state: BTreeMap<String, usize> = BTreeMap::new();
    let mut open_gates = 0usize;
    let mut evidence = 0usize;
    for scope in &scopes {
        *by_state.entry(scope.state.clone()).or_default() += 1;
        evidence += evidence_total(&scope.body);
        open_gates += scope
            .body
            .get("gates")
            .and_then(Value::as_array)
            .map(|gates| {
                gates
                    .iter()
                    .filter(|gate| engine::gate_status(gate) != "passed")
                    .count()
            })
            .unwrap_or(0);
    }
    let allow_shell = settings.allow_shell;
    let allow_network = settings.allow_network;
    ok(json!({
        "backend": "surrealdb",
        "durable": true,
        "collection": COLLECTION,
        "scopes": scopes.len(),
        "by_state": by_state,
        "open_gates": open_gates,
        "evidence_total": evidence,
        // Alpha's completion-health contract.
        "enabled": true,
        "mode": "enforce",
        "enforcing": true,
        "policy_id": Value::Null,
        "readable": true,
        "count": scopes.len(),
        "events": Value::Null,
        "path": Value::Null,
        "max_events": Value::Null,
        "limits": {
            "max_gate_runs": Value::Null,
            "max_concurrency": Value::Null,
            "max_depth": Value::Null,
            "max_tasks": Value::Null,
            "max_events": Value::Null,
        },
        "policy": {
            "allow_shell": allow_shell,
            "allow_network_checks": allow_network,
            "workspace": workspace_of(&settings).display().to_string(),
        },
        "generated_at": crate::routes::iso_now(),
    }))
}

async fn checks(State(state): State<AppState>, principal: Principal) -> Response {
    if let Err(response) = require_completion_read(&state, &principal) {
        return response;
    }
    let settings = check_settings(&state);
    let checks: Vec<&str> = engine::REGISTERED_CHECKS.to_vec();
    ok(json!({
        "checks": checks,
        "unavailable_checks": [],
        "execution_enabled": true,
        "reverify_modes": ["status", "verify", "reverify"],
        "scope_statuses": COMPLETION_SCOPE_STATUSES,
        "task_states": COMPLETION_TASK_STATES,
        "gate_statuses": COMPLETION_GATE_STATES,
        "event_kinds": COMPLETION_EVENT_KINDS,
        "policy": {
            "enabled": true,
            "mode": "enforce",
            "enforcing": true,
            "guarding": true,
            "policy_id": Value::Null,
            "allow_shell": settings.allow_shell,
            "allow_network_checks": settings.allow_network,
            "workspace": workspace_of(&settings).display().to_string(),
            "preapproved_commands": [],
            "check_version": engine::CHECK_VERSION,
        },
        "limits": {"max_gate_runs": Value::Null},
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
    let settings = check_settings(&state);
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
    if params
        .get("owner_id")
        .is_some_and(|requested| requested != &crate::memory_owner_for_principal(&principal))
    {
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
        Some(other) => Some(vec![other.to_owned()]),
        None if !include_terminal => Some(vec![
            "draft".to_owned(),
            "scheduled".to_owned(),
            "active".to_owned(),
        ]),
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
                    status
                        .as_deref()
                        .is_none_or(|wanted| frontend_scope_status(&scope.state) == wanted)
                })
                .filter(|scope| {
                    include_terminal
                        || !matches!(
                            frontend_scope_status(&scope.state),
                            "complete"
                                | "cancelled"
                                | "partial"
                                | "blocked"
                                | "failed"
                                | "handoff_required"
                        )
                })
                .filter(|scope| {
                    thread_id.is_none_or(|wanted| {
                        scope.body.get("thread_id").and_then(Value::as_str) == Some(wanted)
                    })
                })
                .take(limit)
                .map(|scope| summary(scope, workspace_of(&settings)))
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
                phoenix_storage_surrealdb::capability_ledger::MAX_LIST_LIMIT,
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
            if kinds
                .as_ref()
                .is_some_and(|allowed| !allowed.contains(&kind))
            {
                continue;
            }
            output.push(completion_event_json(&event));
            if output.len() == limit {
                break;
            }
        }
        if output.len() == limit
            || page_len < phoenix_storage_surrealdb::capability_ledger::MAX_LIST_LIMIT
        {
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
    let settings = check_settings(&state);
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
    let mut gates: Vec<Value> = match body.get("gates").and_then(Value::as_array) {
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
    for gate in gates.iter_mut() {
        gate["definition_digest"] = json!(engine::gate_definition_digest(
            gate,
            workspace_of(&settings),
            None,
        ));
    }
    let now = crate::routes::iso_now();
    let mode = body
        .get("mode")
        .and_then(Value::as_str)
        .filter(|mode| !mode.trim().is_empty())
        .unwrap_or("normal");
    let requirement_inputs = body
        .get("requirements")
        .or_else(|| body.get("acceptance"))
        .or_else(|| {
            body.get("contract")
                .and_then(|contract| contract.get("requirements"))
        })
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let requirements = match engine::normalize_requirements(&requirement_inputs, 1) {
        Ok(requirements) => requirements,
        Err(error) => return unprocessable(error),
    };
    let mut contract = engine::build_contract(&format!("ct-{id}"), mode, requirements, 1, 1, &now);
    let findings =
        engine::validate_contract(&contract, &tasks, &gates, engine::REGISTERED_CHECKS, &now);
    engine::apply_validation(&mut contract, findings, &now);
    let blocking = engine::blocking_findings(&contract);
    let request_snapshot = body
        .get("request")
        .or_else(|| body.get("description"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| title.clone());
    let scope = json!({
        "title": title,
        "description": request_snapshot,
        "request_snapshot": request_snapshot,
        "thread_id": body.get("thread_id").cloned().unwrap_or(Value::Null),
        "mode": mode,
        "contract": contract,
        "tasks": tasks,
        "gates": gates,
        "dispatches": [],
        "ownership": [],
        "budget": body.get("budget").cloned().unwrap_or(Value::Null),
        "schedule": Value::Null,
        "reconciliation": Value::Null,
        "finalization": Value::Null,
        "final_report": Value::Null,
        "enforcing": true,
        "policy_id": Value::Null,
    });
    let record = match ledger.put(COLLECTION, &id, "draft", scope, Some(0)).await {
        Ok(record) => record,
        Err(error) => return super::map_error(error),
    };
    let _ = journal(
        &ledger,
        COLLECTION,
        &id,
        if blocking.is_empty() {
            "scope_created"
        } else {
            "contract_validation_failed"
        },
        if blocking.is_empty() {
            json!({
                "title": record.body["title"],
                "contract_digest": record.body.get("contract").and_then(|c| c.get("digest")),
            })
        } else {
            json!({
                "title": record.body["title"],
                "findings": blocking,
            })
        },
    )
    .await;
    if !blocking.is_empty() {
        // The refused scope is persisted first so the caller can read and repair
        // the exact plan that was considered.
        return contract_invalid(&id, &blocking);
    }
    created(json!({
        "created": true,
        "scope": summary(&record, workspace_of(&settings)),
    }))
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
    let settings = check_settings(&state);
    match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => {
            // Freshness is recomputed on read, never trusted from storage: an
            // edited input demotes a green gate in the projection immediately.
            let mut body = record.body.clone();
            engine::refresh_freshness(&mut body, workspace_of(&settings));
            ok(json!({
                "scope": summary(&record, workspace_of(&settings)),
                "contract": project_contract(&scope_id, body.get("contract")),
                "tasks": project_children(&body, "tasks", "task_id", Some("state")),
                "gates": project_children(&body, "gates", "gate_id", Some("status")),
                "dispatches": project_children(&body, "dispatches", "dispatch_id", None),
                "ownership": body.get("ownership").cloned().unwrap_or_else(|| json!([])),
                "budget": body.get("budget").cloned().unwrap_or(Value::Null),
                "final_report": body.get("final_report").cloned().unwrap_or(Value::Null),
                "scheduling": body.get("schedule").cloned().unwrap_or(Value::Null),
                "mode": body.get("mode").cloned().unwrap_or(Value::Null),
                "enforcing": body.get("enforcing").cloned().unwrap_or(Value::Null),
                "policy_id": body.get("policy_id").cloned().unwrap_or(Value::Null),
            }))
        }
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
    let contract = match record.body.get("contract").filter(|value| !value.is_null()) {
        Some(contract) => contract,
        None => return unprocessable("set the acceptance contract before starting the scope"),
    };
    let blocking = engine::blocking_findings(contract);
    if !blocking.is_empty() || contract.get("valid").and_then(Value::as_bool) == Some(false) {
        return contract_invalid(&scope_id, &blocking);
    }
    if record.state == "active" {
        return ok(json!({
            "started": true,
            "status": "running",
            "status_reason": record.body.get("status_reason").cloned().unwrap_or(Value::Null),
        }));
    }
    if matches!(record.state.as_str(), "completed" | "cancelled") {
        return conflict("a terminal scope cannot be started");
    }
    let now = crate::routes::iso_now();
    match transition(
        &ledger,
        COLLECTION,
        &scope_id,
        &[
            "draft",
            "scheduled",
            "blocked",
            "partial",
            "failed",
            "handoff_required",
        ],
        "active",
        "scope_started",
        |body| {
            body["status_reason"] = json!("work started");
            body["started_at"] = body
                .get("started_at")
                .cloned()
                .unwrap_or_else(|| json!(now));
            promote_ready_tasks(body, &now);
            Ok(())
        },
    )
    .await
    {
        Ok(_) => ok(json!({
            "started": true,
            "status": "running",
            "status_reason": "work started",
        })),
        Err(response) => response,
    }
}

async fn cancel_scope(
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
    let reason = body
        .as_ref()
        .and_then(|Json(body)| body.get("reason"))
        .and_then(Value::as_str)
        .filter(|reason| !reason.trim().is_empty())
        .unwrap_or("cancelled by request")
        .to_owned();
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    if record.state == "cancelled" {
        return ok(json!({
            "cancelled": true,
            "status": "cancelled",
            "status_reason": record.body.get("status_reason").cloned().unwrap_or(Value::Null),
        }));
    }
    if record.state == "completed" {
        return conflict("a completed scope cannot be cancelled");
    }
    let now = crate::routes::iso_now();
    match transition(
        &ledger,
        COLLECTION,
        &scope_id,
        &[
            "draft",
            "scheduled",
            "active",
            "blocked",
            "partial",
            "failed",
            "handoff_required",
        ],
        "cancelled",
        "scope_cancelled",
        |body| {
            body["cancelled_at"] = json!(now);
            body["status_reason"] = json!(reason);
            if let Some(tasks) = body.get_mut("tasks").and_then(Value::as_array_mut) {
                for task in tasks {
                    if matches!(
                        engine::task_state(task).as_str(),
                        "in_flight" | "ready" | "waiting" | "returned" | "verifying"
                    ) {
                        task["state"] = json!("abandoned");
                        task["blocked_reason"] = json!(reason);
                        task["updated_at"] = json!(now);
                    }
                }
            }
            body["ownership"] = json!([]);
            Ok(())
        },
    )
    .await
    {
        Ok(_) => ok(json!({
            "cancelled": true,
            "status": "cancelled",
            "status_reason": reason,
        })),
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
            let contract = project_contract(&scope_id, record.body.get("contract"));
            let request_revision = contract
                .get("request_revision")
                .or_else(|| contract.get("revision"))
                .cloned()
                .unwrap_or(Value::Null);
            let request_snapshot = record
                .body
                .get("request_snapshot")
                .or_else(|| record.body.get("description"))
                .or_else(|| record.body.get("title"))
                .cloned()
                .unwrap_or(Value::Null);
            let mut payload = json!({
                "scope_id": scope_id,
                "request_revision": request_revision,
                "request_snapshot": request_snapshot,
                "contract": contract,
            });
            // Alpha's envelope nests the contract; its list/detail mappers read
            // the fields at the top level. Publish both so either reader works.
            if let Some(fields) = contract.as_object() {
                for (key, value) in fields {
                    payload[key] = value.clone();
                }
            }
            ok(payload)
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
    let settings = check_settings(&state);
    let criteria = body
        .get("requirements")
        .or_else(|| body.get("acceptance"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if criteria.is_empty() {
        return bad("`requirements` must list at least one acceptance criterion");
    }
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    if !matches!(record.state.as_str(), "draft" | "scheduled") {
        return conflict("the contract can only be set before the scope starts");
    }
    let now = crate::routes::iso_now();
    let revision = record
        .body
        .get("contract")
        .and_then(|contract| {
            contract
                .get("request_revision")
                .or_else(|| contract.get("revision"))
        })
        .and_then(Value::as_i64)
        .unwrap_or(1);
    let mode = body
        .get("mode")
        .and_then(Value::as_str)
        .or_else(|| record.body.get("mode").and_then(Value::as_str))
        .unwrap_or("normal");
    let requirements = match engine::normalize_requirements(&criteria, revision) {
        Ok(requirements) => requirements,
        Err(error) => return unprocessable(error),
    };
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
    let mut contract = engine::build_contract(
        &format!("ct-{scope_id}"),
        mode,
        requirements,
        revision,
        1,
        &now,
    );
    let findings =
        engine::validate_contract(&contract, &tasks, &gates, engine::REGISTERED_CHECKS, &now);
    engine::apply_validation(&mut contract, findings, &now);
    let blocking = engine::blocking_findings(&contract);
    let record = match mutate(&ledger, COLLECTION, &scope_id, |body| {
        body["contract"] = contract.clone();
        Ok(())
    })
    .await
    {
        Ok(record) => record,
        Err(response) => return response,
    };
    let _ = journal(
        &ledger,
        COLLECTION,
        &scope_id,
        if blocking.is_empty() {
            "contract_set"
        } else {
            "contract_validation_failed"
        },
        json!({
            "revision": revision,
            "digest": contract.get("digest").cloned().unwrap_or(Value::Null),
            "findings": blocking,
        }),
    )
    .await;
    if !blocking.is_empty() {
        return contract_invalid(&scope_id, &blocking);
    }
    let mut value = summary(&record, workspace_of(&settings));
    value["scope_id"] = json!(scope_id);
    value["request_revision"] = contract
        .get("request_revision")
        .cloned()
        .unwrap_or(Value::Null);
    value["contract"] = contract.clone();
    value["valid"] = contract.get("valid").cloned().unwrap_or(Value::Null);
    value["digest"] = contract.get("digest").cloned().unwrap_or(Value::Null);
    ok(value)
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
    let settings = check_settings(&state);
    let note = body
        .get("note")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let requirements_input = body
        .get("requirements")
        .or_else(|| body.get("acceptance"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if requirements_input.is_empty() {
        return bad("`requirements` must list at least one acceptance criterion");
    }
    let now = crate::routes::iso_now();
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    if matches!(record.state.as_str(), "completed" | "cancelled") {
        return conflict("this scope is terminal; its contract is frozen");
    }
    let previous = record.body.get("contract").cloned().unwrap_or(Value::Null);
    let previous_revision = previous
        .get("request_revision")
        .or_else(|| previous.get("revision"))
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let revision = previous_revision + 1;
    let version = previous.get("version").and_then(Value::as_i64).unwrap_or(1) + 1;
    let contract_id = previous
        .get("contract_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| format!("ct-{scope_id}"));
    let mode = previous
        .get("mode")
        .and_then(Value::as_str)
        .or_else(|| record.body.get("mode").and_then(Value::as_str))
        .unwrap_or("normal")
        .to_owned();
    let created_at = previous
        .get("created_at")
        .and_then(Value::as_str)
        .unwrap_or(&now)
        .to_owned();
    let requirements = match engine::normalize_requirements(&requirements_input, revision) {
        Ok(requirements) => requirements,
        Err(error) => return unprocessable(error),
    };
    let tasks = record
        .body
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut gates = record
        .body
        .get("gates")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut contract = engine::build_contract(
        &contract_id,
        &mode,
        requirements,
        revision,
        version,
        &created_at,
    );
    contract["updated_at"] = json!(now);
    // The obligations moved, so a prior pass no longer answers the question now
    // being asked: demote every passed/stale gate and rebind its digest.
    for gate in gates.iter_mut() {
        gate["created_from_request_revision"] = json!(revision);
        gate["definition_digest"] = json!(engine::gate_definition_digest(
            gate,
            workspace_of(&settings),
            None,
        ));
        if matches!(engine::gate_status(gate).as_str(), "passed" | "stale") {
            gate["status"] = json!("stale");
            gate["state"] = json!("stale");
        }
    }
    let findings =
        engine::validate_contract(&contract, &tasks, &gates, engine::REGISTERED_CHECKS, &now);
    engine::apply_validation(&mut contract, findings, &now);
    let blocking = engine::blocking_findings(&contract);
    let record = match mutate(&ledger, COLLECTION, &scope_id, |current| {
        current["contract"] = contract.clone();
        current["gates"] = json!(gates.clone());
        Ok(())
    })
    .await
    {
        Ok(record) => record,
        Err(response) => return response,
    };
    let _ = journal(
        &ledger,
        COLLECTION,
        &scope_id,
        "contract_revised",
        json!({
            "version": version,
            "revision": revision,
            "note": note,
            "digest": contract.get("digest").cloned().unwrap_or(Value::Null),
            "findings": blocking,
        }),
    )
    .await;
    if !blocking.is_empty() {
        return contract_invalid(&scope_id, &blocking);
    }
    ok(json!({
        "revised": true,
        "version": version,
        "request_revision": revision,
        "valid": contract.get("valid").cloned().unwrap_or(Value::Null),
        "digest": contract.get("digest").cloned().unwrap_or(Value::Null),
        "scope": summary(&record, workspace_of(&settings)),
    }))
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
    let task_id = body
        .get("task_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    let agent = body
        .get("agent")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let target = body
        .get("target")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|target| !target.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| agent.clone());
    if task_id.is_none() && target.is_empty() {
        return bad("`task_id` or a legacy `target` is required");
    }
    let dispatch_id = new_id("dispatch");
    let wave_id = body
        .get("wave_id")
        .and_then(Value::as_str)
        .filter(|wave| !wave.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| new_id("wave"));
    let now = crate::routes::iso_now();
    let entry = json!({
        "id": dispatch_id.clone(),
        "dispatch_id": dispatch_id,
        "wave_id": wave_id,
        "scope_id": scope_id,
        "task_id": task_id.clone(),
        "agent": agent.clone(),
        "target": target.clone(),
        "attempt": body.get("attempt").cloned().unwrap_or(json!(1)),
        "state": "requested",
        "handle": "",
        "requested_at": now,
        "started_at": Value::Null,
        "finished_at": Value::Null,
        "launch_error": "",
        "terminal_reason": "",
        "artifacts": [],
        "detail": body.get("detail").cloned().unwrap_or(Value::Null),
        "created_at": now,
        "updated_at": now,
    });
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    if record.state != "active" {
        return conflict("a completion dispatch requires an active scope");
    }
    if let Some(contract) = record.body.get("contract").filter(|value| !value.is_null()) {
        let blocking = engine::blocking_findings(contract);
        if !blocking.is_empty() {
            return contract_invalid(&scope_id, &blocking);
        }
    } else {
        return unprocessable("a completion dispatch requires an acceptance contract");
    }
    if let Some(task_id) = task_id.as_deref() {
        let Some(task) = child(&record.body, "tasks", task_id) else {
            return not_found(format!("task `{task_id}`"));
        };
        if !matches!(
            engine::task_state(task).as_str(),
            "ready" | "waiting" | "pending"
        ) {
            return conflict("the task is not ready to dispatch");
        }
    }
    match mutate(&ledger, COLLECTION, &scope_id, |current| {
        array_mut(current, "dispatches").push(entry.clone());
        if let Some(task_id) = task_id.as_deref() {
            if let Some(task) = find_child_mut(current, "tasks", task_id).ok() {
                if let Some(ids) = task.get_mut("dispatch_ids").and_then(Value::as_array_mut) {
                    let dispatch_id = entry
                        .get("dispatch_id")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if !ids.iter().any(|id| id.as_str() == Some(dispatch_id)) {
                        ids.push(json!(dispatch_id));
                    }
                }
            }
        }
        Ok(())
    })
    .await
    {
        Ok(_) => {
            let _ = journal(
                &ledger,
                COLLECTION,
                &scope_id,
                "dispatch_queued",
                json!({"dispatch_id": entry["dispatch_id"], "task_id": task_id, "target": target}),
            )
            .await;
            created(entry)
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
    let now = crate::routes::iso_now();
    match mutate(&ledger, COLLECTION, &scope_id, |body| {
        let current_state = child(body, "dispatches", &dispatch_id)
            .and_then(|dispatch| dispatch.get("state"))
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let allowed = match next {
            "started" => matches!(
                current_state,
                "requested" | "queued" | "started" | "confirmed"
            ),
            "returned" => matches!(current_state, "started" | "confirmed" | "returned"),
            "launch_failed" => matches!(current_state, "requested" | "queued" | "launch_failed"),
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
        dispatch["updated_at"] = json!(now);
        if next == "started" {
            dispatch["started_at"] = json!(now);
        }
        if next == "returned" || next == "launch_failed" {
            dispatch["finished_at"] = json!(now);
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
            if next == "started" {
                task["state"] = json!("in_flight");
            } else if next == "returned" {
                task["state"] = json!("returned");
                task["returned_at"] = json!(now);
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
            match child(&record.body, "dispatches", &dispatch_id) {
                Some(entry) => ok(entry.clone()),
                None => not_found(format!("dispatch `{dispatch_id}`")),
            }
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
        state,
        principal,
        scope_id,
        dispatch_id,
        "started",
        None,
        json!({"handle": handle}),
    )
    .await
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
        state,
        principal,
        scope_id,
        dispatch_id,
        "returned",
        reason.clone(),
        json!({"terminal_reason": reason, "reason": reason, "artifacts": artifacts}),
    )
    .await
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
        json!({"launch_error": error, "error": error}),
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
    let settings = check_settings(&state);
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
    let gate_inputs = body
        .get("gates")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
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
    let task_ids: Vec<String> = tasks
        .iter()
        .filter_map(|task| {
            task.get("task_id")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .collect();
    let existing = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    if matches!(existing.state.as_str(), "completed" | "cancelled") {
        return conflict("this scope is terminal; its plan is frozen");
    }
    let mut combined_tasks = existing
        .body
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    combined_tasks.extend(tasks.clone());
    let mut combined_gates = existing
        .body
        .get("gates")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    combined_gates.extend(gates.clone());
    if let Err(error) = validate_scope_graph(&combined_tasks, &combined_gates) {
        return unprocessable(error);
    }
    let now = crate::routes::iso_now();
    let mut new_gates = gates;
    for gate in new_gates.iter_mut() {
        gate["created_from_request_revision"] = existing
            .body
            .get("contract")
            .and_then(|contract| {
                contract
                    .get("request_revision")
                    .or_else(|| contract.get("revision"))
            })
            .cloned()
            .unwrap_or(json!(1));
        gate["definition_digest"] = json!(engine::gate_definition_digest(
            gate,
            workspace_of(&settings),
            None,
        ));
    }
    let record = match mutate(&ledger, COLLECTION, &scope_id, |current| {
        for task in &tasks {
            if task
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| child(current, "tasks", id).is_some())
            {
                return Err(conflict("task ids must be unique within a scope"));
            }
        }
        for gate in &new_gates {
            if gate
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| child(current, "gates", id).is_some())
            {
                return Err(conflict("gate ids must be unique within a scope"));
            }
        }
        array_mut(current, "tasks").extend(tasks.clone());
        array_mut(current, "gates").extend(new_gates.clone());
        let all_gates = current
            .get("gates")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if let Some(all_tasks) = current.get_mut("tasks").and_then(Value::as_array_mut) {
            link_gates_to_tasks(all_tasks, &all_gates);
        }
        // A plan that just grew is re-validated against its obligations; the
        // findings land on the contract the caller reads back.
        if let Some(contract) = current
            .get("contract")
            .filter(|value| !value.is_null())
            .cloned()
        {
            let all_tasks = current
                .get("tasks")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let all_gates = current
                .get("gates")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let findings = engine::validate_contract(
                &contract,
                &all_tasks,
                &all_gates,
                engine::REGISTERED_CHECKS,
                &now,
            );
            let mut updated = contract;
            engine::apply_validation(&mut updated, findings, &now);
            current["contract"] = updated;
        }
        Ok(())
    })
    .await
    {
        Ok(record) => record,
        Err(response) => return response,
    };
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
    if !new_gates.is_empty() {
        let _ = journal(
            &ledger,
            COLLECTION,
            &scope_id,
            "gates_added",
            json!({"gate_count": new_gates.len(), "task_ids": task_ids}),
        )
        .await;
    }
    let _ = journal(
        &ledger,
        COLLECTION,
        &scope_id,
        "contract_revised",
        json!({"tasks": tasks.len(), "gates": new_gates.len()}),
    )
    .await;
    let all_tasks = record
        .body
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let all_gates = record
        .body
        .get("gates")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let contract_valid = record
        .body
        .get("contract")
        .and_then(|contract| contract.get("valid"))
        .cloned()
        .unwrap_or(Value::Null);
    created(json!({
        "added": tasks.len(),
        "tasks": all_tasks.len(),
        "gates": all_gates.len(),
        "added_tasks": tasks,
        "added_gates": new_gates,
        "contract_valid": contract_valid,
        "scope": summary(&record, workspace_of(&settings)),
    }))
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
    let now = crate::routes::iso_now();
    match mutate(&ledger, COLLECTION, &scope_id, |current| {
        let task = find_child_mut(current, "tasks", &task_id)?;
        if engine::task_state(task) == "verified" {
            return Err(conflict(
                "a verified task must be re-opened for verification, not blocked",
            ));
        }
        task["state"] = json!("blocked");
        task["blocked_reason"] = json!(reason);
        task["updated_at"] = json!(now);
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
            match child(&record.body, "tasks", &task_id) {
                Some(task) => {
                    let mut projected = task.clone();
                    projected["state"] = json!(engine::task_state(task));
                    if projected.get("task_id").is_none() {
                        projected["task_id"] = json!(task_id);
                    }
                    ok(json!({
                        "task_id": task_id,
                        "state": projected["state"].clone(),
                        "blocked_reason": projected["blocked_reason"].clone(),
                        "task": projected,
                    }))
                }
                None => not_found(format!("task `{task_id}`")),
            }
        }
        Err(response) => response,
    }
}

struct ExecutedGate {
    gate_id: String,
    evidence: Value,
    outcome: String,
    reason: String,
}

/// Execute registered checks outside the ledger mutation. Execution is the
/// slow, side-effecting part; the mutation that records it stays a pure
/// transformation so an optimistic retry cannot run a check twice.
async fn execute_gates(
    scope_id: &str,
    gates: &[Value],
    settings: &engine::CheckSettings,
    worker: &str,
) -> Vec<ExecutedGate> {
    let mut executed = Vec::new();
    for gate in gates {
        let Some(gate_id) = engine::gate_id(gate) else {
            continue;
        };
        let result = engine::execute_check(gate, settings).await;
        let now = crate::routes::iso_now();
        let evidence = engine::build_evidence(
            &new_id("evidence"),
            scope_id,
            gate,
            &result,
            workspace_of(settings),
            worker,
            &now,
        );
        executed.push(ExecutedGate {
            gate_id: gate_id.to_owned(),
            evidence,
            outcome: result.outcome.to_owned(),
            reason: result.reason,
        });
    }
    executed
}

fn gate_event_kind(outcome: &str) -> &'static str {
    match outcome {
        "passed" => "gate_passed",
        "failed" | "timed_out" => "gate_failed",
        "blocked" => "gate_blocked",
        _ => "gate_blocked",
    }
}

fn outcomes_map(
    executed: &[ExecutedGate],
) -> (
    serde_json::Map<String, Value>,
    serde_json::Map<String, Value>,
    usize,
) {
    let mut outcomes = serde_json::Map::new();
    let mut blocked = serde_json::Map::new();
    let mut charged = 0usize;
    for gate in executed {
        if matches!(
            gate.outcome.as_str(),
            "blocked" | "not_run" | "invalid_configuration"
        ) {
            blocked.insert(gate.gate_id.clone(), json!(gate.reason));
        } else {
            outcomes.insert(gate.gate_id.clone(), json!(gate.outcome));
            if matches!(gate.outcome.as_str(), "passed" | "failed") {
                charged += 1;
            }
        }
    }
    (outcomes, blocked, charged)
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
    let settings = check_settings(&state);
    let mode = body
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("verify")
        .to_owned();
    if !matches!(mode.as_str(), "status" | "verify" | "reverify") {
        return unprocessable("`mode` must be `status`, `verify`, or `reverify`");
    }
    let worker = body
        .get("worker")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let Some(task) = child(&record.body, "tasks", &task_id) else {
        return not_found(format!("task `{task_id}`"));
    };
    let task_gate_ids: Vec<String> = task
        .get("gate_ids")
        .and_then(Value::as_array)
        .map(|ids| {
            ids.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let all_gates = record
        .body
        .get("gates")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let task_gates: Vec<Value> = task_gate_ids
        .iter()
        .filter_map(|id| {
            all_gates
                .iter()
                .find(|gate| engine::gate_id(gate) == Some(id.as_str()))
                .cloned()
        })
        .collect();
    let workspace = workspace_of(&settings);
    let selected: Vec<Value> = match mode.as_str() {
        "status" => Vec::new(),
        "verify" => task_gates
            .iter()
            .filter(|gate| engine::current_passing(&record.body, gate, workspace).is_none())
            .cloned()
            .collect(),
        _ => task_gates
            .iter()
            .filter(|gate| {
                gate.get("required").and_then(Value::as_bool) != Some(false)
                    || engine::gate_status(gate) != "passed"
            })
            .cloned()
            .collect(),
    };

    let mut skipped = serde_json::Map::new();
    for gate in &task_gates {
        let Some(id) = engine::gate_id(gate) else {
            continue;
        };
        if selected
            .iter()
            .any(|selected_gate| engine::gate_id(selected_gate) == Some(id))
        {
            continue;
        }
        let reason = match engine::latest_evidence(&record.body, gate) {
            None => "no evidence recorded for this gate".to_owned(),
            Some(evidence) => {
                let (freshness, why) = engine::evaluate_freshness(evidence, gate, workspace);
                if why.is_empty() {
                    format!("already {} and {freshness}", engine::gate_status(gate))
                } else {
                    why
                }
            }
        };
        skipped.insert(id.to_owned(), json!(reason));
    }

    let executed = if mode == "status" {
        Vec::new()
    } else {
        execute_gates(&scope_id, &selected, &settings, &worker).await
    };
    let (outcomes, blocked, charged) = outcomes_map(&executed);
    let ran = outcomes.len() + blocked.len();
    let passed_count = outcomes
        .values()
        .filter(|outcome| outcome.as_str() == Some("passed"))
        .count();
    let gate_ids: Vec<String> = executed.iter().map(|gate| gate.gate_id.clone()).collect();
    let evidence_ids: Vec<String> = executed
        .iter()
        .filter_map(|gate| gate.evidence.get("evidence_id").and_then(Value::as_str))
        .map(str::to_owned)
        .collect();

    if mode == "status" {
        let proven = task_gates.iter().all(|gate| {
            gate.get("required").and_then(Value::as_bool) == Some(false)
                || engine::current_passing(&record.body, gate, workspace).is_some()
        });
        return ok(json!({
            "task_id": task_id,
            "state": engine::task_state(task),
            "passed": proven,
            "ran": 0,
            "passed_count": 0,
            "worker": worker,
            "mode": mode,
            "gate_ids": Vec::<String>::new(),
            "evidence_ids": Vec::<String>::new(),
            "outcomes": serde_json::Map::<String, Value>::new(),
            "blocked": serde_json::Map::<String, Value>::new(),
            "skipped": skipped,
            "charged": 0,
        }));
    }

    let now = crate::routes::iso_now();
    let result = mutate(&ledger, COLLECTION, &scope_id, |current| {
        for gate in &executed {
            engine::insert_evidence(current, &gate.gate_id, gate.evidence.clone());
            if let Some(entry) = current
                .get_mut("gates")
                .and_then(Value::as_array_mut)
                .and_then(|gates| {
                    gates
                        .iter_mut()
                        .find(|entry| engine::gate_id(entry) == Some(gate.gate_id.as_str()))
                })
            {
                engine::apply_gate_outcome(entry, &gate.outcome, &gate.reason);
                entry["updated_at"] = json!(now);
            }
        }
        engine::refresh_freshness(current, workspace);
        let gates = current
            .get("gates")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let required: Vec<Value> = task_gate_ids
            .iter()
            .filter_map(|id| {
                gates
                    .iter()
                    .find(|gate| engine::gate_id(gate) == Some(id.as_str()))
                    .filter(|gate| gate.get("required").and_then(Value::as_bool) != Some(false))
                    .cloned()
            })
            .collect();
        let all_proven = required
            .iter()
            .all(|gate| engine::current_passing(current, gate, workspace).is_some());
        let task = find_child_mut(current, "tasks", &task_id)?;
        let attempts = task.get("attempts").and_then(Value::as_u64).unwrap_or(0);
        let max_attempts = task
            .get("max_attempts")
            .and_then(Value::as_u64)
            .unwrap_or(3);
        if all_proven {
            task["state"] = json!("verified");
            task["blocked_reason"] = Value::Null;
            task["verified_at"] = json!(now);
        } else {
            task["state"] = json!("returned");
            task["blocked_reason"] = json!("required gates did not pass against current evidence");
        }
        task["attempts"] = json!(attempts + 1);
        if !all_proven && attempts + 1 >= max_attempts {
            task["state"] = json!("failed");
            task["blocked_reason"] = json!(format!(
                "retry budget exhausted after {} attempts",
                attempts + 1
            ));
        }
        task["verification"] = json!({
            "mode": mode,
            "worker": worker,
            "gate_ids": gate_ids,
            "evidence_ids": evidence_ids,
            "verified_at": if all_proven { json!(now) } else { Value::Null },
        });
        task["updated_at"] = json!(now);
        if all_proven {
            promote_ready_tasks(current, &now);
        }
        Ok(())
    })
    .await;
    let record = match result {
        Ok(record) => record,
        Err(response) => return response,
    };
    for gate in &executed {
        let _ = journal(
            &ledger,
            COLLECTION,
            &scope_id,
            "evidence.created",
            json!({
                "evidence_id": gate.evidence.get("evidence_id"),
                "gate_id": gate.gate_id,
                "outcome": gate.outcome,
                "reason": gate.reason,
                "worker": worker,
            }),
        )
        .await;
        let _ = journal(
            &ledger,
            COLLECTION,
            &scope_id,
            gate_event_kind(&gate.outcome),
            json!({
                "gate_id": gate.gate_id,
                "outcome": gate.outcome,
                "reason": gate.reason,
            }),
        )
        .await;
    }
    let final_state = child(&record.body, "tasks", &task_id)
        .map(engine::task_state)
        .unwrap_or_else(|| "unknown".to_owned());
    let verified = final_state == "verified";
    let _ = journal(
        &ledger,
        COLLECTION,
        &scope_id,
        if verified {
            "task_verified"
        } else {
            "task_returned"
        },
        json!({"task_id": task_id, "mode": mode, "worker": worker, "ran": ran}),
    )
    .await;
    ok(json!({
        "task_id": task_id,
        "state": final_state,
        "passed": verified,
        "ran": ran,
        "passed_count": passed_count,
        "worker": worker,
        "mode": mode,
        "gate_ids": gate_ids,
        "evidence_ids": evidence_ids,
        "outcomes": outcomes,
        "blocked": blocked,
        "skipped": skipped,
        "charged": charged,
    }))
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
    let settings = check_settings(&state);
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let Some(gate_record) = child(&record.body, "gates", &gate) else {
        return not_found(format!("gate `{gate}`"));
    };
    let worker = body
        .as_ref()
        .and_then(|Json(body)| body.get("worker"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let result = engine::execute_check(gate_record, &settings).await;
    let now = crate::routes::iso_now();
    let evidence = engine::build_evidence(
        &new_id("evidence"),
        &scope_id,
        gate_record,
        &result,
        workspace_of(&settings),
        worker,
        &now,
    );
    let outcome = result.outcome.to_owned();
    let reason = result.reason.clone();
    match mutate(&ledger, COLLECTION, &scope_id, |current| {
        engine::insert_evidence(current, &gate, evidence.clone());
        if let Some(entry) = current
            .get_mut("gates")
            .and_then(Value::as_array_mut)
            .and_then(|gates| {
                gates
                    .iter_mut()
                    .find(|entry| engine::gate_id(entry) == Some(gate.as_str()))
            })
        {
            engine::apply_gate_outcome(entry, &outcome, &reason);
            entry["updated_at"] = json!(now);
        }
        Ok(())
    })
    .await
    {
        Ok(_) => {
            let _ = journal(
                &ledger,
                COLLECTION,
                &scope_id,
                "evidence.created",
                json!({
                    "evidence_id": evidence.get("evidence_id"),
                    "gate_id": gate,
                    "task_id": gate_record.get("task_id").cloned().unwrap_or(Value::Null),
                    "outcome": outcome,
                    "reason": reason,
                    "worker": worker,
                }),
            )
            .await;
            let _ = journal(
                &ledger,
                COLLECTION,
                &scope_id,
                gate_event_kind(&outcome),
                json!({"gate_id": gate, "outcome": outcome, "reason": reason}),
            )
            .await;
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
    let settings = check_settings(&state);
    let reviewer = match required_str(&body, "reviewer") {
        Ok(reviewer) => reviewer.trim().to_owned(),
        Err(response) => return response,
    };
    if reviewer.is_empty() {
        return bad("a manual review needs a named `reviewer`");
    }
    let verdict = match required_str(&body, "verdict") {
        Ok(verdict) => verdict,
        Err(response) => return response,
    };
    if !matches!(verdict.as_str(), "pass" | "fail") {
        return bad("`verdict` must be `pass` or `fail`");
    }
    let note = body
        .get("notes")
        .or_else(|| body.get("note"))
        .and_then(Value::as_str)
        .map(str::to_owned);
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
    let outcome = if verdict == "pass" {
        "passed"
    } else {
        "failed"
    };
    let reason = note
        .clone()
        .unwrap_or_else(|| format!("manual review by {reviewer}: {verdict}"));
    let mut result = engine::CheckResult::new(outcome, reason.clone());
    result.context = json!({"reviewer": reviewer, "verdict": verdict});
    let now = crate::routes::iso_now();
    let evidence = engine::build_evidence(
        &new_id("evidence"),
        &scope_id,
        gate_record,
        &result,
        workspace_of(&settings),
        &reviewer,
        &now,
    );
    let evidence_id = evidence
        .get("evidence_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let task_id = gate_record.get("task_id").cloned().unwrap_or(Value::Null);
    match mutate(&ledger, COLLECTION, &scope_id, |current| {
        insert_evidence_once(current, &gate, &evidence);
        let entry = find_child_mut(current, "gates", &gate)?;
        engine::apply_gate_outcome(entry, outcome, &reason);
        entry["reviewer"] = json!(reviewer);
        entry["verdict"] = json!(verdict);
        entry["note"] = json!(note);
        entry["reviewed_at"] = json!(now);
        // A new verdict supersedes any grant that covered the previous review.
        entry["approval"] = Value::Null;
        entry["updated_at"] = json!(now);
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                COLLECTION,
                &scope_id,
                if outcome == "passed" {
                    "gate_passed"
                } else {
                    "gate_failed"
                },
                json!({"gate_id": gate, "task_id": task_id, "evidence_id": evidence_id,
                       "reviewer": reviewer, "verdict": verdict, "notes": note}),
            )
            .await;
            let status = child(&record.body, "gates", &gate)
                .map(engine::gate_status)
                .unwrap_or_else(|| "pending".to_owned());
            ok(json!({
                "scope_id": scope_id,
                "gate_id": gate,
                "status": status,
                "last_failure": if outcome == "passed" { json!("") } else { json!(reason) },
                "evidence_id": evidence_id,
                "gate": child(&record.body, "gates", &gate).cloned().unwrap_or(Value::Null),
            }))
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
    let settings = check_settings(&state);
    let approver = match required_str(&body, "approver") {
        Ok(approver) => approver.trim().to_owned(),
        Err(response) => return response,
    };
    if approver.is_empty() {
        return bad("an approval needs an identified `approver`");
    }
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let Some(entry) = child(&record.body, "gates", &gate) else {
        return not_found(format!("gate `{gate}`"));
    };
    if entry.get("approval_policy").and_then(Value::as_str) == Some("denied") {
        return unprocessable(format!(
            "gate `{gate}` declares approval_policy=denied; it can never be approved"
        ));
    }
    let definition_digest = gate_definition_digest(entry, workspace_of(&settings));
    if definition_digest.is_empty() {
        return unprocessable(format!(
            "gate `{gate}` has no definition digest; digest it before approving"
        ));
    }
    let now = crate::routes::iso_now();
    let reason = body
        .get("reason")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let approval_id = new_id("approval");
    let approval = json!({
        "approval_id": approval_id,
        "gate_id": gate,
        "approved_by": approver,
        "approver": approver,
        "approved_at": now,
        "definition_digest": definition_digest,
        "reason": reason,
    });
    let record = match mutate(&ledger, COLLECTION, &scope_id, |current| {
        {
            let entry = find_child_mut(current, "gates", &gate)?;
            entry["approval"] = approval.clone();
            // Legacy gates used `approved` as their pass state; keep that reading
            // alive while Alpha reads the grant itself.
            if engine::gate_status(entry) == "passed"
                || entry.get("state").and_then(Value::as_str) == Some("reviewed")
            {
                entry["state"] = json!("approved");
                entry["status"] = json!("passed");
            }
            entry["updated_at"] = json!(now);
        }
        if !current
            .get("approvals")
            .map(Value::is_object)
            .unwrap_or(false)
        {
            current["approvals"] = json!({});
        }
        if let Some(approvals) = current.get_mut("approvals").and_then(Value::as_object_mut) {
            approvals.insert(gate.clone(), approval.clone());
        }
        Ok(())
    })
    .await
    {
        Ok(record) => record,
        Err(response) => return response,
    };
    let _ = journal(
        &ledger,
        COLLECTION,
        &scope_id,
        "approval_granted",
        json!({
            "gate_id": gate,
            "approved_by": approver,
            "approval_id": approval_id,
            "digest": definition_digest,
            "reason": reason,
        }),
    )
    .await;
    ok(json!({
        "scope_id": scope_id,
        "gate_id": gate,
        "approval": approval,
        "definition_digest": definition_digest,
        "status": child(&record.body, "gates", &gate).map(engine::gate_status).unwrap_or_else(|| "pending".to_owned()),
    }))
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
    let reason = body
        .get("reason")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let now = crate::routes::iso_now();
    let mut existed = false;
    match mutate(&ledger, COLLECTION, &scope_id, |current| {
        existed = false;
        if let Some(approvals) = current.get_mut("approvals").and_then(Value::as_object_mut) {
            existed = approvals.remove(&gate).is_some();
        }
        let entry = find_child_mut(current, "gates", &gate)?;
        let prior = entry.get("approval").cloned().unwrap_or(Value::Null);
        let was_approved = entry.get("state").and_then(Value::as_str) == Some("approved")
            || engine::gate_status(entry) == "passed";
        if !prior.is_null() {
            existed = true;
        }
        entry["approval"] = Value::Null;
        entry["revoked_at"] = json!(now);
        entry["revoked_reason"] = json!(reason);
        // Only a grant was withdrawn; evidence is untouched. A legacy gate whose
        // pass came from the grant alone is demoted so it cannot keep reading green.
        let has_evidence = !entry
            .get("evidence")
            .and_then(Value::as_array)
            .map(Vec::is_empty)
            .unwrap_or(true)
            || entry
                .get("evidence_ids")
                .and_then(Value::as_array)
                .map(|ids| !ids.is_empty())
                .unwrap_or(false);
        if was_approved && !has_evidence {
            entry["state"] = json!("revoked");
            entry["status"] = json!("pending");
        }
        if !reason.is_empty() {
            entry["last_failure"] = json!(format!("approval revoked: {reason}"));
        }
        entry["updated_at"] = json!(now);
        Ok(())
    })
    .await
    {
        Ok(record) => {
            if existed {
                let _ = journal(
                    &ledger,
                    COLLECTION,
                    &scope_id,
                    "approval_revoked",
                    json!({"gate_id": gate, "reason": reason}),
                )
                .await;
            }
            ok(json!({
                "scope_id": scope_id,
                "gate_id": gate,
                "revoked": existed,
                "approval": Value::Null,
                "status": child(&record.body, "gates", &gate).map(engine::gate_status).unwrap_or_else(|| "pending".to_owned()),
            }))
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
    let settings = check_settings(&state);
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    match child(&record.body, "gates", &gate) {
        Some(entry) => {
            let digest = gate_definition_digest(entry, workspace_of(&settings));
            let approval = entry
                .get("approval")
                .cloned()
                .or_else(|| {
                    record
                        .body
                        .get("approvals")
                        .and_then(|approvals| approvals.get(&gate))
                        .cloned()
                })
                .unwrap_or(Value::Null);
            let approval_live = approval
                .get("definition_digest")
                .and_then(Value::as_str)
                .map(|stored| !digest.is_empty() && stored == digest)
                .unwrap_or(false);
            ok(json!({
                "scope_id": scope_id,
                "gate_id": gate,
                "title": entry.get("title").or_else(|| entry.get("name")).cloned().unwrap_or(Value::Null),
                "definition_digest": digest,
                "risk_tier": entry.get("risk_tier").cloned().unwrap_or_else(|| json!("low")),
                "approval_policy": entry.get("approval_policy").cloned().unwrap_or_else(|| json!("automatic")),
                "requested_at": crate::routes::iso_now(),
                "reason": entry.get("approval").and_then(|approval| approval.get("reason"))
                    .cloned().or_else(|| entry.get("note").cloned()).unwrap_or(Value::Null),
                "state": engine::gate_status(entry),
                "status": engine::gate_status(entry),
                "approval": approval,
                "approval_live": approval_live,
            }))
        }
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
    if let Some(at) = body
        .get("at")
        .and_then(Value::as_str)
        .filter(|at| !at.trim().is_empty())
    {
        let mode = body
            .get("mode")
            .and_then(Value::as_str)
            .unwrap_or("manual")
            .to_owned();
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

    let settings = check_settings(&state);
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    if matches!(record.state.as_str(), "draft") {
        return conflict("readiness scheduling requires a started scope");
    }
    if matches!(record.state.as_str(), "completed" | "cancelled") {
        return conflict("a terminal scope cannot be scheduled");
    }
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
    if let Err(error) = validate_scope_graph(&tasks, &gates) {
        return unprocessable(format!("scope graph is not schedulable: {error}"));
    }
    let now = crate::routes::iso_now();
    let mut promoted = Vec::new();
    let record = match mutate(&ledger, COLLECTION, &scope_id, |current| {
        engine::refresh_freshness(current, workspace_of(&settings));
        promoted = promote_ready_tasks(current, &now);
        let view = scheduling_view(current);
        current["schedule"] = json!({
            "scheduled_at": now,
            "ready": view.get("ready").cloned().unwrap_or_else(|| json!([])),
            "waiting": view.get("waiting").cloned().unwrap_or_else(|| json!([])),
            "in_flight": view.get("in_flight").cloned().unwrap_or_else(|| json!([])),
            "blocked": view.get("blocked").cloned().unwrap_or_else(|| json!([])),
            "dispatchable": view.get("dispatchable").cloned().unwrap_or_else(|| json!([])),
            "promoted": promoted.clone(),
        });
        Ok(())
    })
    .await
    {
        Ok(record) => record,
        Err(response) => return response,
    };
    for task_id in &promoted {
        let _ = journal(
            &ledger,
            COLLECTION,
            &scope_id,
            "task_ready",
            json!({"task_id": task_id}),
        )
        .await;
    }
    let _ = journal(
        &ledger,
        COLLECTION,
        &scope_id,
        "readiness_scheduled",
        json!({"promoted": promoted}),
    )
    .await;
    let view = scheduling_view(&record.body);
    ok(json!({
        "scope_id": scope_id,
        "scope_status": frontend_scope_status(&record.state),
        "state": frontend_scope_status(&record.state),
        "ready": view.get("ready").cloned().unwrap_or_else(|| json!([])),
        "waiting": view.get("waiting").cloned().unwrap_or_else(|| json!([])),
        "in_flight": view.get("in_flight").cloned().unwrap_or_else(|| json!([])),
        "blocked": view.get("blocked").cloned().unwrap_or_else(|| json!([])),
        "dispatchable": view.get("dispatchable").cloned().unwrap_or_else(|| json!([])),
        "verdicts": view.get("verdicts").cloned().unwrap_or_else(|| json!({})),
        "promoted": promoted,
        // Phoenix has no configured concurrency ceiling; report the field as
        // unknown rather than inventing a number the scheduler does not honour.
        "capacity": Value::Null,
        "budget_exhausted": record.body.get("budget_exhausted").cloned().unwrap_or(json!(false)),
        "tasks": project_children(&record.body, "tasks", "task_id", Some("state")),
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
            return bad(format!(
                "unsupported host state `{state}` for dispatch `{dispatch_id}`"
            ));
        }
        reported_states.insert(dispatch_id.clone(), state.to_owned());
    }
    let settings = check_settings(&state);
    let mut recovered_gates = 0usize;
    let mut changed_dispatches = Vec::new();
    let mut unresolved_dispatches = Vec::new();
    let mut expired_claims: Vec<String> = Vec::new();
    let mut promoted: Vec<String> = Vec::new();
    let now = crate::routes::iso_now();
    match mutate(&ledger, COLLECTION, &scope_id, |current| {
        changed_dispatches.clear();
        unresolved_dispatches.clear();
        expired_claims.clear();
        recovered_gates = 0;
        if let Some(gates) = current.get_mut("gates").and_then(Value::as_array_mut) {
            for gate in gates {
                if gate.get("state").and_then(Value::as_str) == Some("running") {
                    gate["state"] = json!("pending");
                    gate["recovered_at"] = json!(now);
                    recovered_gates += 1;
                }
            }
        }
        // Release ownership claims whose lease has expired. A claim with no
        // recorded expiry is not assumed dead.
        if let Some(ownership) = current.get("ownership").and_then(Value::as_array).cloned() {
            let mut retained = Vec::new();
            for claim in ownership {
                let expires = claim.get("expires_at").and_then(Value::as_str);
                if expires.is_some_and(|expires| expires <= now.as_str()) {
                    if let Some(task_id) = claim.get("task_id").and_then(Value::as_str) {
                        expired_claims.push(task_id.to_owned());
                    }
                    continue;
                }
                retained.push(claim);
            }
            if !expired_claims.is_empty() {
                current["ownership"] = Value::Array(retained);
            }
        }
        let dispatches = current
            .get("dispatches")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut updates = Vec::new();
        for dispatch in dispatches {
            let state = dispatch
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            if matches!(
                state,
                "returned" | "launch_failed" | "abandoned" | "cancelled"
            ) {
                continue;
            }
            let dispatch_id = dispatch
                .get("dispatch_id")
                .or_else(|| dispatch.get("id"))
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_default();
            if dispatch_id.is_empty() {
                continue;
            }
            let host_state = reported_states
                .get(&dispatch_id)
                .map(String::as_str)
                .unwrap_or("unknown");
            let next = match (state, host_state) {
                ("queued", "active") | ("confirmed", "active") => None,
                ("queued", "unknown") => {
                    Some(("launch_failed", "host has no record of this launch"))
                }
                (_, "finished") => Some(("returned", "host reports finished on reconnect")),
                (_, "lost") => Some(("unknown", "host no longer knows this session")),
                (_, "unknown") => Some(("unknown", "host state could not be read")),
                _ => None,
            };
            let task_id = dispatch
                .get("task_id")
                .and_then(Value::as_str)
                .map(str::to_owned);
            if let Some((next, reason)) = next {
                updates.push((dispatch_id.clone(), task_id, next, reason));
                changed_dispatches.push(dispatch_id.clone());
                if next == "unknown" {
                    unresolved_dispatches.push(dispatch_id);
                }
            }
        }
        for (dispatch_id, task_id, next, reason) in updates {
            if let Some(dispatch) = current
                .get_mut("dispatches")
                .and_then(Value::as_array_mut)
                .and_then(|rows| {
                    rows.iter_mut().find(|row| {
                        row.get("dispatch_id")
                            .or_else(|| row.get("id"))
                            .and_then(Value::as_str)
                            == Some(dispatch_id.as_str())
                    })
                })
            {
                dispatch["state"] = json!(next);
                dispatch["recovery_reason"] = json!(reason);
                dispatch["updated_at"] = json!(crate::routes::iso_now());
                if next == "returned" || next == "launch_failed" {
                    dispatch["finished_at"] = json!(crate::routes::iso_now());
                }
            }
            if let Some(task_id) = task_id {
                if let Some(task) = current
                    .get_mut("tasks")
                    .and_then(Value::as_array_mut)
                    .and_then(|rows| {
                        rows.iter_mut().find(|row| {
                            row.get("task_id")
                                .or_else(|| row.get("id"))
                                .and_then(Value::as_str)
                                == Some(task_id.as_str())
                        })
                    })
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
        engine::refresh_freshness(current, workspace_of(&settings));
        promoted = promote_ready_tasks(current, &now);
        Ok(())
    })
    .await
    {
        Ok(record) => {
            for task_id in &promoted {
                let _ = journal(
                    &ledger,
                    COLLECTION,
                    &scope_id,
                    "task_ready",
                    json!({"task_id": task_id}),
                )
                .await;
            }
            let waves = unresolved_waves(&record.body);
            let _ = journal(
                &ledger,
                COLLECTION,
                &scope_id,
                "scope_recovered",
                json!({"gates": recovered_gates, "changed_dispatches": changed_dispatches,
                       "unresolved_dispatches": unresolved_dispatches,
                       "expired_claims": expired_claims, "promoted": promoted,
                       "unresolved_waves": waves}),
            )
            .await;
            ok(json!({
                "scope_id": scope_id,
                "scope_status": frontend_scope_status(&record.state),
                "changed": changed_dispatches,
                "recovered_gates": recovered_gates,
                "expired_claims": expired_claims,
                "unresolved_waves": waves,
                "unresolved_dispatches": unresolved_dispatches,
                "promoted": promoted,
                "scope": summary(&record, workspace_of(&settings)),
            }))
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
    let settings = check_settings(&state);
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    // Freshness is recomputed so "unmet" reflects the files as they are now.
    let mut body = record.body.clone();
    engine::refresh_freshness(&mut body, workspace_of(&settings));
    let mut report = engine::reconcile(&body, workspace_of(&settings));
    let dispatches = body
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
            matches!(
                dispatch.get("state").and_then(Value::as_str),
                Some("requested" | "queued" | "started" | "confirmed" | "unknown")
            )
        })
        .cloned()
        .collect();
    report["scope_id"] = json!(scope_id);
    report["scope_status"] = json!(frontend_scope_status(&record.state));
    report["dispatches_by_state"] = json!(by_state);
    report["unresolved_dispatches"] = json!(unresolved);
    report["reconciled"] = json!(unresolved.is_empty());
    report["unresolved_waves"] = json!(unresolved_waves(&body));
    ok(report)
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
    let settings = check_settings(&state);
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let mut body = record.body.clone();
    engine::refresh_freshness(&mut body, workspace_of(&settings));
    let now = crate::routes::iso_now();
    let attempt = record
        .body
        .get("finalize_attempts")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let report = engine::evaluate_final(
        &body,
        workspace_of(&settings),
        &now,
        attempt,
        true,
        &BTreeSet::new(),
    );
    let mut payload = report.clone();
    payload["scope_id"] = json!(scope_id);
    payload["state"] = json!(frontend_scope_status(&record.state));
    payload["scope_status"] = json!(frontend_scope_status(&record.state));
    payload["enforced"] = json!(false);
    payload["would_complete"] = report.get("complete").cloned().unwrap_or(Value::Null);
    payload["blocked_by"] = json!(block_reasons(&body));
    payload["contract"] = project_contract(&scope_id, body.get("contract"));
    payload["tasks"] = project_children(&body, "tasks", "task_id", Some("state"));
    payload["gates"] = project_children(&body, "gates", "gate_id", Some("status"));
    ok(payload)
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
    let settings = check_settings(&state);
    let record = match load(&ledger, COLLECTION, &scope_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    if record.state == "cancelled" {
        return conflict("a cancelled scope is never finalized");
    }
    let rerun_required = body
        .get("rerun_required")
        .and_then(Value::as_bool)
        .unwrap_or(true);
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
    let gates = record
        .body
        .get("gates")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if let Some(requested) = &requested_reruns {
        let known: BTreeSet<&str> = gates.iter().filter_map(engine::gate_id).collect();
        if let Some(unknown) = requested.iter().find(|id| !known.contains(id.as_str())) {
            return not_found(format!("gate `{unknown}`"));
        }
    }
    let rerun_set: BTreeSet<String> = requested_reruns.unwrap_or_default();
    let now = crate::routes::iso_now();
    let attempt = record
        .body
        .get("finalize_attempts")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        + 1;

    if record.state == "completed" {
        // A completed scope is terminal in the state graph; re-finalizing it
        // would move no state, so return the recorded decision verbatim.
        let mut report = record.body.get("final_report").cloned().unwrap_or_else(|| {
            let mut body = record.body.clone();
            engine::refresh_freshness(&mut body, workspace_of(&settings));
            engine::evaluate_final(
                &body,
                workspace_of(&settings),
                &now,
                attempt,
                rerun_required,
                &rerun_set,
            )
        });
        report["scope_status"] = json!("complete");
        report["enforced"] = json!(true);
        return ok(report);
    }

    let mut body = record.body.clone();
    engine::refresh_freshness(&mut body, workspace_of(&settings));
    let report = engine::evaluate_final(
        &body,
        workspace_of(&settings),
        &now,
        attempt,
        rerun_required,
        &rerun_set,
    );
    let target = report
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("partial")
        .to_owned();
    let next_state = if target == "complete" {
        "completed"
    } else {
        target.as_str()
    };
    let has_request_blocker = report
        .get("blockers")
        .and_then(Value::as_array)
        .map(|blockers| {
            blockers.iter().any(|blocker| {
                blocker
                    .get("code")
                    .and_then(Value::as_str)
                    .map(|code| code.starts_with("request."))
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false);
    let event_kind = if target == "complete" {
        "scope_completed"
    } else if has_request_blocker {
        "scope_reconciliation_failed"
    } else if target == "handoff_required" {
        "scope_handoff_required"
    } else {
        "scope_finalize_blocked"
    };

    let mut applied_report = report.clone();
    applied_report["enforced"] = json!(true);
    let result = transition(
        &ledger,
        COLLECTION,
        &scope_id,
        &["draft", "scheduled", "active", "partial", "blocked", "failed", "handoff_required"],
        next_state,
        event_kind,
        |current| {
            engine::refresh_freshness(current, workspace_of(&settings));
            let fingerprint = engine::progress_fingerprint(current);
            let unchanged = current
                .get("progress_fingerprint")
                .and_then(Value::as_str)
                == Some(fingerprint.as_str());
            let no_progress = current
                .get("no_progress_count")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            current["progress_fingerprint"] = json!(fingerprint);
            current["no_progress_count"] = json!(if unchanged { no_progress + 1 } else { 0 });
            current["finalize_attempts"] = json!(attempt);
            current["status_reason"] = json!(report
                .get("summary")
                .and_then(Value::as_str)
                .unwrap_or("")
                .chars()
                .take(500)
                .collect::<String>());
            if matches!(target.as_str(), "complete" | "partial" | "failed") {
                current["finished_at"] = json!(now);
            }
            current["final_report"] = applied_report.clone();
            current["finalization"] = json!({
                "finalized_at": now,
                "status": target,
                "attempt": attempt,
                "enforced": true,
                "contract_revision": current
                    .get("contract")
                    .and_then(|contract| contract.get("request_revision").or_else(|| contract.get("revision")))
                    .cloned()
                    .unwrap_or(Value::Null),
            });
            Ok(())
        },
    )
    .await;

    match result {
        Ok(_) => {
            let _ = journal(
                &ledger,
                COLLECTION,
                &scope_id,
                event_kind,
                json!({
                    "status": target,
                    "attempt": attempt,
                    "blockers": applied_report.get("blockers").cloned().unwrap_or_else(|| json!([])),
                    "enforced": true,
                }),
            )
            .await;
            applied_report["scope_status"] = json!(target);
            applied_report["enforced"] = json!(true);
            applied_report["state"] = json!(next_state);
            ok(applied_report)
        }
        Err(response) => response,
    }
}
