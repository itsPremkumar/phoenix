//! Goal contracts: creation, versioned plans, approvals and attempts.
//!
//! Phoenix already served `GET /api/goals/contracts` (per-goal) through
//! [`GoalContractRepository`]. Alpha's frontend also creates a contract, reads one by id,
//! authorises plan versions, and tracks attempts.
//!
//! Storage split, deliberately:
//!
//! * the **contract itself** is written through the existing repository
//!   (`set_goal_contract`), so it lands where `/api/goals/{id}/contract` already reads;
//! * **plan versions and attempts** are new capability state and live in the ledger,
//!   keyed by contract id.
//!
//! A contract id is a `GoalId` in this backend: the repository is keyed by goal, and one
//! goal owns one contract. `GET /api/goals/contracts/{id}` therefore resolves through the
//! repository when the id parses as a goal id, and falls back to the ledger projection
//! this module writes.

use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_identity::Principal;
use phoenix_storage::GoalContractRepository;

use super::{
    bad, conflict, created, journal, ledger_for, load, map_error, mutate_with_state, new_id, not_found,
    ok, record_json, required_str, unavailable,
};
use crate::AppState;

const CONTRACT: &str = "goal_contract_projection";
const PLAN: &str = "goal_contract_plan";
const ATTEMPT: &str = "goal_contract_attempt";

/// The goal-contract routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/goals/contracts", post(create_contract))
        .route("/api/goals/contracts/{contract_id}", get(get_contract))
        .route(
            "/api/goals/contracts/{contract_id}/plans",
            post(add_plan),
        )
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
fn contract_json(contract: &phoenix_storage::GoalContract) -> Value {
    json!({
        "id": contract.id,
        "goal_id": contract.goal_id,
        "criteria": contract.criteria,
        "verification": contract.verification,
        "state": contract.state,
        "created_at": contract.created_at,
    })
}

fn repository(state: &AppState) -> Result<std::sync::Arc<dyn GoalContractRepository>, Response> {
    state
        .goal_contract_repository
        .clone()
        .ok_or_else(|| unavailable("the goal-contract repository is not configured for this installation"))
}

async fn create_contract(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let repository = match repository(&state) {
        Ok(repository) => repository,
        Err(response) => return response,
    };
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let goal_id = match required_str(&body, "goal_id") {
        Ok(goal_id) => goal_id,
        Err(response) => return response,
    };
    let parsed: phoenix_core::GoalId = match goal_id.parse() {
        Ok(parsed) => parsed,
        Err(_) => return bad(format!("`{goal_id}` is not a valid goal id")),
    };
    let criteria = match required_str(&body, "criteria") {
        Ok(criteria) => criteria,
        Err(response) => return response,
    };
    let verification = body.get("verification").and_then(Value::as_str);
    match repository
        .set_goal_contract(parsed, &criteria, verification)
        .await
    {
        Ok(_) => {}
        Err(error) => return map_error(error),
    }
    let projection = json!({
        "goal_id": goal_id,
        "criteria": criteria,
        "verification": verification,
        "plan_version": 0,
        "created_at": crate::routes::iso_now(),
    });
    let existing = match ledger.get(CONTRACT, &goal_id).await {
        Ok(existing) => existing,
        Err(error) => return map_error(error),
    };
    let version = existing.as_ref().map(|record| record.version);
    match ledger
        .put(CONTRACT, &goal_id, "active", projection, version)
        .await
    {
        Ok(record) => {
            let _ = journal(&ledger, CONTRACT, &goal_id, "contract_set", json!({})).await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn get_contract(
    State(state): State<AppState>,
    principal: Principal,
    Path(contract_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Some(repository) = state.goal_contract_repository.as_ref() {
        if let Ok(goal_id) = contract_id.parse::<phoenix_core::GoalId>() {
            match repository.list_goal_contracts(goal_id).await {
                Ok(contracts) if !contracts.is_empty() => {
                    let rows: Vec<Value> = contracts.iter().map(contract_json).collect();
                    return ok(json!({
                        "contract_id": contract_id,
                        "source": "goal-contract repository",
                        "contracts": rows,
                        "count": rows.len(),
                    }));
                }
                Ok(_) => {}
                Err(error) => return map_error(error),
            }
        }
    }
    match ledger.get(CONTRACT, &contract_id).await {
        Ok(Some(record)) => ok(record_json(&record)),
        Ok(None) => not_found(format!("goal contract `{contract_id}`")),
        Err(error) => map_error(error),
    }
}

async fn add_plan(
    State(state): State<AppState>,
    principal: Principal,
    Path(contract_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let steps = match body.get("steps").and_then(Value::as_array) {
        Some(steps) if !steps.is_empty() => steps.clone(),
        _ => return bad("`steps` must be a non-empty array"),
    };
    let contract = match load(&ledger, CONTRACT, &contract_id).await {
        Ok(contract) => contract,
        Err(response) => return response,
    };
    let mut version = 0i64;
    match mutate_with_state(&ledger, CONTRACT, &contract_id, None, |current| {
        version = current.get("plan_version").and_then(Value::as_i64).unwrap_or(0) + 1;
        current["plan_version"] = json!(version);
        Ok(())
    })
    .await
    {
        Ok(_) => {}
        Err(response) => return response,
    }
    let plan_id = format!("{contract_id}:v{version}");
    let record = json!({
        "contract_id": contract_id,
        "version": version,
        "steps": steps,
        "criteria": contract.body.get("criteria").cloned().unwrap_or(Value::Null),
        "created_at": crate::routes::iso_now(),
    });
    match ledger.put(PLAN, &plan_id, "draft", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, PLAN, &plan_id, "plan_added", json!({"version": version})).await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn approve_plan(
    State(state): State<AppState>,
    principal: Principal,
    Path((contract_id, version)): Path<(String, String)>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let plan_id = format!("{contract_id}:v{version}");
    let plan = match load(&ledger, PLAN, &plan_id).await {
        Ok(plan) => plan,
        Err(response) => return response,
    };
    if plan.state == "approved" {
        return ok(json!({"plan_id": plan_id, "state": "approved", "changed": false}));
    }
    if plan.state != "draft" {
        return conflict(format!("plan `{plan_id}` is `{}` and cannot be approved", plan.state));
    }
    match mutate_with_state(&ledger, PLAN, &plan_id, Some("approved"), |current| {
        current["approved_at"] = json!(crate::routes::iso_now());
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(&ledger, PLAN, &plan_id, "plan_approved", json!({})).await;
            ok(record_json(&record))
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
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Err(response) = load(&ledger, CONTRACT, &contract_id).await {
        return response;
    }
    let attempt_id = new_id("attempt");
    let record = json!({
        "attempt_id": attempt_id,
        "contract_id": contract_id,
        "plan_version": body.get("plan_version").cloned().unwrap_or(Value::Null),
        "note": body.get("note").cloned().unwrap_or(Value::Null),
        "started_at": crate::routes::iso_now(),
    });
    match ledger.put(ATTEMPT, &attempt_id, "started", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, ATTEMPT, &attempt_id, "attempt_started",
                json!({"contract_id": contract_id})).await;
            created(record_json(&record))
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
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let to = match required_str(&body, "to") {
        Ok(to) => to,
        Err(response) => return response,
    };
    if !matches!(to.as_str(), "succeeded" | "failed" | "abandoned") {
        return bad("`to` must be succeeded, failed or abandoned");
    }
    let attempt = match load(&ledger, ATTEMPT, &attempt_id).await {
        Ok(attempt) => attempt,
        Err(response) => return response,
    };
    if attempt.body.get("contract_id").and_then(Value::as_str) != Some(contract_id.as_str()) {
        return not_found(format!("attempt `{attempt_id}` of contract `{contract_id}`"));
    }
    if attempt.state != "started" {
        return conflict(format!("attempt `{attempt_id}` is already `{}`", attempt.state));
    }
    let detail = body.get("detail").and_then(Value::as_str).map(str::to_owned);
    match mutate_with_state(&ledger, ATTEMPT, &attempt_id, Some(&to), |current| {
        current["outcome"] = json!(to);
        current["detail"] = json!(detail);
        current["ended_at"] = json!(crate::routes::iso_now());
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(&ledger, ATTEMPT, &attempt_id, "attempt_finished",
                json!({"to": to})).await;
            ok(record_json(&record))
        }
        Err(response) => response,
    }
}
