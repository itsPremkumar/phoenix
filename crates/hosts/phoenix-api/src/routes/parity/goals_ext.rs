//! Goal contracts: creation, versioned plans, approvals and attempts.
//!
//! Alpha's frontend contract is distinct from Phoenix's per-goal acceptance contract.
//! These owner-scoped objectives, plans, and attempts live in the SurrealDB capability
//! ledger; the legacy `GoalContractRepository` endpoints remain available separately.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use super::{
    conflict, created, journal, ledger_for, load, map_error, mutate_with_state, new_id, not_found,
    ok, unprocessable,
};
use crate::AppState;
use phoenix_security::identity::{Action, Principal, PrincipalKind, Resource};

const CONTRACT: &str = "goal_contract_projection";
const PLAN: &str = "goal_contract_plan";
const ATTEMPT: &str = "goal_contract_attempt";

/// The goal-contract routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/goals/contracts", post(create_contract))
        .route("/api/goals/contracts/{contract_id}", get(get_contract))
        .route("/api/goals/contracts/{contract_id}/plans", post(add_plan))
        .route(
            "/api/goals/contracts/{contract_id}/plans/{version}/approve",
            post(approve_plan),
        )
        .route(
            "/api/goals/contracts/{contract_id}/attempts",
            post(start_attempt),
        )
        .route(
            "/api/goals/contracts/{contract_id}/attempts/{attempt_id}/transition",
            post(transition_attempt),
        )
}

/// One contract as JSON (`GoalContract` deliberately does not implement `Serialize`).
fn contract_json(contract: &phoenix_storage_surrealdb::GoalContract) -> Value {
    json!({
        "id": contract.id,
        "goal_id": contract.goal_id,
        "criteria": contract.criteria,
        "verification": contract.verification,
        "state": contract.state,
        "created_at": contract.created_at,
    })
}

fn alpha_timestamp(record: &phoenix_storage_surrealdb::LedgerRecord, field: &str) -> Value {
    match record.body.get(field) {
        Some(Value::String(value)) => chrono::DateTime::parse_from_rfc3339(value)
            .map(|timestamp| json!(timestamp.timestamp_millis() as f64 / 1000.0))
            .unwrap_or(Value::Null),
        Some(value) if value.is_number() => value.clone(),
        _ => Value::Null,
    }
}

pub(super) fn alpha_contract_json(record: &phoenix_storage_surrealdb::LedgerRecord) -> Value {
    json!({
        "id": record.record_id,
        "owner_id": record.owner_id,
        "created_at": alpha_timestamp(record, "created_at"),
        "updated_at": alpha_timestamp(record, "updated_at"),
        "objective": record.body.get("objective")
            .or_else(|| record.body.get("criteria"))
            .cloned().unwrap_or(Value::Null),
        "status": record.state,
        "parent_contract_id": record.body.get("parent_contract_id").cloned().unwrap_or(json!("")),
        "node_id": record.body.get("node_id").cloned().unwrap_or(json!("")),
    })
}

fn alpha_plan_json(
    record: &phoenix_storage_surrealdb::LedgerRecord,
    contract: &phoenix_storage_surrealdb::LedgerRecord,
) -> Value {
    let approved = contract
        .body
        .get("approved_plan_id")
        .and_then(Value::as_str)
        == Some(record.record_id.as_str());
    let superseded = contract
        .body
        .get("superseded_plan_ids")
        .and_then(Value::as_array)
        .is_some_and(|ids| {
            ids.iter()
                .any(|id| id.as_str() == Some(record.record_id.as_str()))
        });
    let status = if approved {
        "approved"
    } else if superseded {
        "superseded"
    } else {
        "draft"
    };
    let status_updated_at = contract
        .body
        .get("plan_status_updated_at")
        .and_then(Value::as_object)
        .and_then(|timestamps| timestamps.get(&record.record_id))
        .cloned();
    json!({
        "id": record.record_id,
        "owner_id": record.owner_id,
        "created_at": alpha_timestamp(record, "created_at"),
        "updated_at": status_updated_at.unwrap_or_else(|| alpha_timestamp(record, "updated_at")),
        "contract_id": record.body.get("contract_id").cloned().unwrap_or(Value::Null),
        "version": record.body.get("version").cloned().unwrap_or(Value::Null),
        "content": record.body.get("content").cloned().unwrap_or_else(|| json!({
            "steps": record.body.get("steps").cloned().unwrap_or(json!([])),
            "criteria": record.body.get("criteria").cloned().unwrap_or(Value::Null),
        })),
        "status": status,
        "node_id": record.body.get("node_id").cloned().unwrap_or(json!("")),
        "wave_index": record.body.get("wave_index").cloned().unwrap_or(json!(-1)),
    })
}

fn validate_fields(body: &Value, allowed: &[&str]) -> Result<(), Response> {
    let Some(object) = body.as_object() else {
        return Err(unprocessable("request body must be a JSON object"));
    };
    if let Some(field) = object
        .keys()
        .find(|field| !allowed.contains(&field.as_str()))
    {
        return Err(unprocessable(format!("unknown field `{field}`")));
    }
    Ok(())
}

fn required_alpha_str(body: &Value, field: &str) -> Result<String, Response> {
    match body.get(field).and_then(Value::as_str) {
        Some(value) if !value.trim().is_empty() => Ok(value.to_owned()),
        _ => Err(unprocessable(format!(
            "`{field}` is required and must be a non-empty string"
        ))),
    }
}

fn alpha_attempt_json(record: &phoenix_storage_surrealdb::LedgerRecord) -> Value {
    json!({
        "id": record.record_id,
        "owner_id": record.owner_id,
        "created_at": alpha_timestamp(record, "created_at"),
        "updated_at": alpha_timestamp(record, "updated_at"),
        "plan_id": record.body.get("plan_id").cloned().unwrap_or(Value::Null),
        "intent": record.body.get("intent").cloned().unwrap_or(Value::Null),
        "status": record.state,
    })
}

pub(super) fn require_goal_contract_permission(
    state: &AppState,
    principal: &Principal,
    action: Action,
) -> Result<(), Response> {
    if matches!(principal.kind, PrincipalKind::PersonalAccessToken) {
        return Err((
            StatusCode::FORBIDDEN,
            Json(json!({"error": "PAT credentials are not permitted on this route"})),
        )
            .into_response());
    }
    crate::routes::browser::require_permission(state, principal, Resource::Runs, action)
}

async fn create_contract(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = require_goal_contract_permission(&state, &principal, Action::Create) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Err(response) = validate_fields(&body, &["objective"]) {
        return response;
    }
    let objective = match required_alpha_str(&body, "objective") {
        Ok(objective) => objective,
        Err(response) => return response,
    };
    let now = chrono::Utc::now().timestamp_millis() as f64 / 1000.0;
    let contract_id = new_id("contract");
    let body = json!({
        "objective": objective,
        "parent_contract_id": "",
        "node_id": "",
        "plan_version": 0,
        "plan_ids": {},
        "approved_plan_id": null,
        "superseded_plan_ids": [],
        "plan_status_updated_at": {},
        "created_at": now,
        "updated_at": now,
    });
    match ledger
        .put(CONTRACT, &contract_id, "active", body, Some(0))
        .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                CONTRACT,
                &contract_id,
                "contract_created",
                json!({}),
            )
            .await;
            created(alpha_contract_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn get_contract(
    State(state): State<AppState>,
    principal: Principal,
    Path(contract_id): Path<String>,
) -> Response {
    if let Err(response) = require_goal_contract_permission(&state, &principal, Action::Read) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.get(CONTRACT, &contract_id).await {
        Ok(Some(record)) => ok(alpha_contract_json(&record)),
        Ok(None) => {
            if let (Some(repository), Ok(goal_id)) = (
                state.goal_contract_repository.as_ref(),
                contract_id.parse::<phoenix_core::GoalId>(),
            ) {
                return match repository
                    .scoped_to(&crate::memory_owner_for_principal(&principal))
                    .list_goal_contracts(goal_id)
                    .await
                {
                    Ok(contracts) if !contracts.is_empty() => {
                        let rows: Vec<Value> = contracts.iter().map(contract_json).collect();
                        ok(
                            json!({"contract_id": contract_id, "source": "goal-contract repository", "contracts": rows, "count": rows.len()}),
                        )
                    }
                    Ok(_) => not_found(format!("goal contract `{contract_id}`")),
                    Err(error) => map_error(error),
                };
            }
            not_found(format!("goal contract `{contract_id}`"))
        }
        Err(error) => map_error(error),
    }
}

async fn add_plan(
    State(state): State<AppState>,
    principal: Principal,
    Path(contract_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = require_goal_contract_permission(&state, &principal, Action::Create) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Err(response) = validate_fields(&body, &["content"]) {
        return response;
    }
    let content = match body.get("content").and_then(Value::as_object) {
        Some(content) => Value::Object(content.clone()),
        None => return unprocessable("`content` must be a JSON object"),
    };
    let contract = match load(&ledger, CONTRACT, &contract_id).await {
        Ok(contract) => contract,
        Err(response) => return response,
    };
    if contract.state != "active" {
        return conflict(format!(
            "contract `{contract_id}` is `{}` and cannot accept a plan",
            contract.state
        ));
    }
    let mut version = 0i64;
    let mut plan_id = String::new();
    match mutate_with_state(&ledger, CONTRACT, &contract_id, None, |current| {
        version = current
            .get("plan_version")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            + 1;
        current["plan_version"] = json!(version);
        plan_id = format!("{contract_id}-v{version}");
        current["plan_ids"][version.to_string()] = json!(plan_id.clone());
        Ok(())
    })
    .await
    {
        Ok(_) => {}
        Err(response) => return response,
    }
    let now = chrono::Utc::now().timestamp_millis() as f64 / 1000.0;
    let record = json!({
        "contract_id": contract_id,
        "version": version,
        "content": content,
        "node_id": "",
        "wave_index": -1,
        "created_at": now,
        "updated_at": now,
    });
    match ledger.put(PLAN, &plan_id, "draft", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(
                &ledger,
                PLAN,
                &plan_id,
                "plan_added",
                json!({"version": version}),
            )
            .await;
            let contract = match ledger.get(CONTRACT, &contract_id).await {
                Ok(Some(contract)) => contract,
                Ok(None) => return not_found(format!("goal contract `{contract_id}`")),
                Err(error) => return map_error(error),
            };
            created(alpha_plan_json(&record, &contract))
        }
        Err(error) => map_error(error),
    }
}

async fn approve_plan(
    State(state): State<AppState>,
    principal: Principal,
    Path((contract_id, version)): Path<(String, String)>,
) -> Response {
    if let Err(response) = require_goal_contract_permission(&state, &principal, Action::Create) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let version = match version.parse::<i64>() {
        Ok(version) if version > 0 => version,
        _ => return unprocessable("plan version must be a positive integer"),
    };
    let contract = match load(&ledger, CONTRACT, &contract_id).await {
        Ok(contract) => contract,
        Err(response) => return response,
    };
    if contract.state != "active" {
        return conflict(format!(
            "contract `{contract_id}` is `{}` and cannot approve a plan",
            contract.state
        ));
    }
    let indexed_id = contract
        .body
        .get("plan_ids")
        .and_then(Value::as_object)
        .and_then(|ids| ids.get(&version.to_string()))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let plan = if let Some(plan_id) = indexed_id {
        match ledger.get(PLAN, &plan_id).await {
            Ok(Some(plan)) => Some(plan),
            Ok(None) => {
                return not_found(format!(
                    "plan version {version} for contract `{contract_id}`"
                ))
            }
            Err(error) => return map_error(error),
        }
    } else {
        let plans = match ledger.list(PLAN, None, 500).await {
            Ok(plans) => plans,
            Err(error) => return map_error(error),
        };
        plans.into_iter().find(|plan| {
            plan.body.get("contract_id").and_then(Value::as_str) == Some(contract_id.as_str())
                && plan.body.get("version").and_then(Value::as_i64) == Some(version)
        })
    };
    let Some(plan) = plan else {
        return not_found(format!(
            "plan version {version} for contract `{contract_id}`"
        ));
    };
    if contract
        .body
        .get("approved_plan_id")
        .and_then(Value::as_str)
        == Some(plan.record_id.as_str())
    {
        return conflict("illegal plan transition: approved -> approved");
    }
    if contract
        .body
        .get("superseded_plan_ids")
        .and_then(Value::as_array)
        .is_some_and(|ids| {
            ids.iter()
                .any(|id| id.as_str() == Some(plan.record_id.as_str()))
        })
    {
        return conflict(format!(
            "plan `{}` is superseded and cannot be approved again",
            plan.record_id
        ));
    }
    let mut prior_approved = String::new();
    let approved_at = chrono::Utc::now().timestamp_millis() as f64 / 1000.0;
    match mutate_with_state(&ledger, CONTRACT, &contract_id, Some("active"), |current| {
        prior_approved = current
            .get("approved_plan_id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if !prior_approved.is_empty() {
            let mut superseded = current
                .get("superseded_plan_ids")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            superseded.push(json!(prior_approved));
            current["superseded_plan_ids"] = json!(superseded);
        }
        current["approved_plan_id"] = json!(plan.record_id);
        current["updated_at"] = json!(approved_at);
        let mut status_timestamps = current
            .get("plan_status_updated_at")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        status_timestamps.insert(plan.record_id.clone(), json!(approved_at));
        if !prior_approved.is_empty() {
            status_timestamps.insert(prior_approved.clone(), json!(approved_at));
        }
        current["plan_status_updated_at"] = Value::Object(status_timestamps);
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                CONTRACT,
                &contract_id,
                "plan_approved",
                json!({"plan_id": plan.record_id, "superseded_plan_id": prior_approved}),
            )
            .await;
            let updated_plan = match ledger.get(PLAN, &plan.record_id).await {
                Ok(Some(plan)) => plan,
                Ok(None) => return not_found(format!("plan `{}`", plan.record_id)),
                Err(error) => return map_error(error),
            };
            ok(alpha_plan_json(&updated_plan, &record))
        }
        Err(response) => response,
    }
}

async fn start_attempt(
    State(state): State<AppState>,
    principal: Principal,
    Path(contract_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = require_goal_contract_permission(&state, &principal, Action::Create) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let contract = match load(&ledger, CONTRACT, &contract_id).await {
        Ok(contract) => contract,
        Err(response) => return response,
    };
    if contract.state != "active" {
        return conflict(format!(
            "contract `{contract_id}` is `{}` and cannot accept attempts",
            contract.state
        ));
    }
    if let Err(response) = validate_fields(&body, &["plan_id", "intent"]) {
        return response;
    }
    let plan_id = match required_alpha_str(&body, "plan_id") {
        Ok(plan_id) => plan_id,
        Err(response) => return response,
    };
    let intent = match required_alpha_str(&body, "intent") {
        Ok(intent) => intent,
        Err(response) => return response,
    };
    let plan = match ledger.get(PLAN, &plan_id).await {
        Ok(Some(plan)) => plan,
        Ok(None) => return not_found(format!("plan `{plan_id}`")),
        Err(error) => return map_error(error),
    };
    if plan.body.get("contract_id").and_then(Value::as_str) != Some(contract_id.as_str()) {
        return not_found(format!("plan `{plan_id}` for contract `{contract_id}`"));
    }
    if contract
        .body
        .get("approved_plan_id")
        .and_then(Value::as_str)
        != Some(plan_id.as_str())
    {
        return conflict("the attempt requires the currently approved plan");
    }
    let attempt_id = new_id("attempt");
    let now = chrono::Utc::now().timestamp_millis() as f64 / 1000.0;
    let record = json!({
        "contract_id": contract_id,
        "plan_id": plan_id,
        "intent": intent,
        "created_at": now,
        "updated_at": now,
    });
    match ledger
        .put(ATTEMPT, &attempt_id, "pending", record, Some(0))
        .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                ATTEMPT,
                &attempt_id,
                "attempt_created",
                json!({"contract_id": contract_id}),
            )
            .await;
            created(alpha_attempt_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn transition_attempt(
    State(state): State<AppState>,
    principal: Principal,
    Path((contract_id, attempt_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = require_goal_contract_permission(&state, &principal, Action::Create) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Err(response) = validate_fields(&body, &["status"]) {
        return response;
    }
    let to = match required_alpha_str(&body, "status") {
        Ok(status) => status,
        Err(response) => return response,
    };
    if !matches!(
        to.as_str(),
        "pending" | "running" | "succeeded" | "failed" | "cancelled"
    ) {
        return unprocessable("`status` must be pending, running, succeeded, failed or cancelled");
    }
    if to == "cancelled" {
        if let Err(response) = require_goal_contract_permission(&state, &principal, Action::Execute)
        {
            return response;
        }
    }
    let attempt = match load(&ledger, ATTEMPT, &attempt_id).await {
        Ok(attempt) => attempt,
        Err(response) => return response,
    };
    if attempt.body.get("contract_id").and_then(Value::as_str) != Some(contract_id.as_str()) {
        return not_found(format!(
            "attempt `{attempt_id}` of contract `{contract_id}`"
        ));
    }
    let allowed = match attempt.state.as_str() {
        "pending" => &["running", "cancelled"][..],
        "running" => &["succeeded", "failed", "cancelled"][..],
        _ => &[][..],
    };
    if !allowed.contains(&to.as_str()) {
        return conflict(format!(
            "illegal attempt transition: {} -> {to}",
            attempt.state
        ));
    }
    if to == "running" {
        let plan_id = attempt
            .body
            .get("plan_id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let contract = match load(&ledger, CONTRACT, &contract_id).await {
            Ok(contract) => contract,
            Err(response) => return response,
        };
        if contract.state != "active"
            || contract
                .body
                .get("approved_plan_id")
                .and_then(Value::as_str)
                != Some(plan_id)
        {
            return conflict(
                "attempt cannot run without the currently approved plan on an active contract",
            );
        }
    }
    let mut updated_body = attempt.body.clone();
    updated_body["updated_at"] = json!(chrono::Utc::now().timestamp_millis() as f64 / 1000.0);
    match ledger
        .put(
            ATTEMPT,
            &attempt_id,
            &to,
            updated_body,
            Some(attempt.version),
        )
        .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                ATTEMPT,
                &attempt_id,
                "attempt_finished",
                json!({"to": to}),
            )
            .await;
            ok(alpha_attempt_json(&record))
        }
        Err(error) => map_error(error),
    }
}
