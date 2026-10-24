//! The goal contract, the job tracker and the delivery receipts.
//!
//! Three surfaces that make a run's promises auditable:
//!
//! * A **goal contract** names the criteria a goal must meet. The integrity check reads
//!   the contract and the task results and says which criteria are backed by evidence.
//! * A **job** is the long-running work a run hands off. It is tracked independently of
//!   the run, so a run that ends does not take the job's state with it.
//! * A **delivery receipt** records what a run handed over. Recording the same delivery
//!   twice is idempotent: the receipt is written once and the second write says so.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch};
use axum::{Json, Router};
use phoenix_core::{GoalId, RunId};
use phoenix_identity::Principal;
use serde::Deserialize;
use serde_json::{json, Value};
use std::str::FromStr;

use crate::AppState;

/// The contract, job and delivery routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/goals/{goal_id}/contract",
            get(goal_contract).post(set_goal_contract),
        )
        // The tracked jobs live under `/api/contracts/jobs`: `/api/jobs` is the
        // scheduled-job surface the web client and the CLI read, and the two record
        // different things.
        .route("/api/contracts/jobs", get(list_jobs).post(create_job))
        .route("/api/contracts/jobs/{job_id}", patch(update_job))
        .route(
            "/api/runs/{run_id}/deliveries",
            get(list_deliveries).post(record_delivery),
        )
}

/// The body of a contract.
#[derive(Debug, Deserialize)]
pub struct ContractRequest {
    /// The criterion the goal must meet.
    pub criteria: String,
    /// How the criterion is verified.
    #[serde(default)]
    pub verification: Option<String>,
}

/// The body of a job.
#[derive(Debug, Deserialize)]
pub struct JobRequest {
    /// What kind of work the job is.
    pub kind: String,
    /// The run that started the job.
    #[serde(default)]
    pub run_id: Option<String>,
    /// The thread the job belongs to.
    #[serde(default)]
    pub thread_id: Option<String>,
    /// A short description of the job.
    #[serde(default)]
    pub detail: Option<String>,
}

/// The body of a job state change.
#[derive(Debug, Deserialize)]
pub struct JobStateRequest {
    /// The new state.
    pub state: String,
    /// Why the job failed.
    #[serde(default)]
    pub error: Option<String>,
}

/// The body of a delivery.
#[derive(Debug, Deserialize)]
pub struct DeliveryRequest {
    /// The kind of delivery.
    pub kind: String,
    /// Where the delivery went.
    #[serde(default)]
    pub target: Option<String>,
    /// What was delivered.
    #[serde(default)]
    pub detail: Option<String>,
}

/// The query for the job list.
#[derive(Debug, Deserialize)]
pub struct JobQuery {
    /// Only the jobs in this state.
    state: Option<String>,
    /// The maximum number of jobs to return.
    limit: Option<usize>,
}

/// The contract of a goal, with its integrity check.
async fn goal_contract(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
) -> Response {
    let goal_id = match GoalId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return crate::api_error(StatusCode::BAD_REQUEST, "invalid goal id"),
    };
    let repository = state
        .goal_contract_repository
        .as_ref()
        .map(|repository| repository.scoped_to(&crate::memory_owner_for_principal(&principal)));
    let contracts = match if let Some(repository) = &repository {
        repository.list_goal_contracts(goal_id).await
    } else {
        state.store.list_goal_contracts(goal_id).await
    } {
        Ok(contracts) => contracts,
        Err(error) => {
            return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message());
        }
    };
    let integrity = match if let Some(repository) = &repository {
        repository.check_goal_integrity(goal_id).await
    } else {
        state.store.check_goal_integrity(goal_id).await
    } {
        Ok(integrity) => integrity,
        Err(error) => {
            return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message());
        }
    };
    Json(json!({
        "goal_id": goal_id.to_string(),
        "contracts": contracts.iter().map(contract_json).collect::<Vec<_>>(),
        "integrity": json!({
            "met": integrity.met,
            "unmet": integrity.unmet,
            "tasks_without_result": integrity.tasks_without_result,
            "complete": integrity.complete,
        }),
    }))
    .into_response()
}

/// Write a contract for a goal.
async fn set_goal_contract(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
    Json(body): Json<ContractRequest>,
) -> Response {
    let goal_id = match GoalId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return crate::api_error(StatusCode::BAD_REQUEST, "invalid goal id"),
    };
    let result = if let Some(repository) = state.goal_contract_repository.as_ref() {
        repository
            .scoped_to(&crate::memory_owner_for_principal(&principal))
            .set_goal_contract(goal_id, &body.criteria, body.verification.as_deref())
            .await
    } else {
        state
            .store
            .set_goal_contract(goal_id, &body.criteria, body.verification.as_deref())
            .await
    };
    match result {
        Ok(contract) => (
            StatusCode::CREATED,
            Json(json!({"data": contract_json(&contract)})),
        )
            .into_response(),
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, &error.public_message()),
    }
}

/// The tracked jobs.
async fn list_jobs(State(state): State<AppState>, Query(query): Query<JobQuery>) -> Response {
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    match state.store.list_jobs(query.state.as_deref(), limit).await {
        Ok(jobs) => Json(json!({
            "data": jobs.iter().map(job_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// Record a job.
async fn create_job(State(state): State<AppState>, Json(body): Json<JobRequest>) -> Response {
    let run_id = match body.run_id.as_deref() {
        Some(raw) => match raw.parse::<RunId>() {
            Ok(id) => Some(id),
            Err(_) => return crate::api_error(StatusCode::BAD_REQUEST, "invalid run id"),
        },
        None => None,
    };
    let thread_id = match body.thread_id.as_deref() {
        Some(raw) => match raw.parse::<phoenix_core::ThreadId>() {
            Ok(id) => Some(id),
            Err(_) => return crate::api_error(StatusCode::BAD_REQUEST, "invalid thread id"),
        },
        None => None,
    };
    match state
        .store
        .create_job(&body.kind, run_id, thread_id, body.detail.as_deref())
        .await
    {
        Ok(job) => (StatusCode::CREATED, Json(json!({"data": job_json(&job)}))).into_response(),
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, &error.public_message()),
    }
}

/// Move a job to a new state.
async fn update_job(
    State(state): State<AppState>,
    Path(job_id): Path<String>,
    Json(body): Json<JobStateRequest>,
) -> Response {
    match state
        .store
        .update_job_state(&job_id, &body.state, body.error.as_deref())
        .await
    {
        Ok(true) => Json(json!({"updated": true})).into_response(),
        Ok(false) => crate::api_error(StatusCode::NOT_FOUND, "job not found"),
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, &error.public_message()),
    }
}

/// The delivery receipts of a run.
async fn list_deliveries(State(state): State<AppState>, Path(raw_id): Path<String>) -> Response {
    let run_id = match RunId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return crate::api_error(StatusCode::BAD_REQUEST, "invalid run id"),
    };
    match state.store.list_deliveries(run_id).await {
        Ok(deliveries) => Json(json!({
            "data": deliveries.iter().map(delivery_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// Record a delivery receipt.
///
/// The write is idempotent: the same run and kind are recorded once, and the answer says
/// whether this call was the one that wrote it.
async fn record_delivery(
    State(state): State<AppState>,
    Path(raw_id): Path<String>,
    Json(body): Json<DeliveryRequest>,
) -> Response {
    let run_id = match RunId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return crate::api_error(StatusCode::BAD_REQUEST, "invalid run id"),
    };
    match state
        .store
        .record_delivery(
            run_id,
            &body.kind,
            body.target.as_deref(),
            body.detail.as_deref(),
        )
        .await
    {
        Ok((delivery, existed)) => {
            let status = if existed {
                StatusCode::OK
            } else {
                StatusCode::CREATED
            };
            (
                status,
                Json(json!({"data": delivery_json(&delivery), "existing": existed})),
            )
                .into_response()
        }
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, &error.public_message()),
    }
}

/// The JSON shape of a contract.
fn contract_json(contract: &phoenix_storage::contracts::GoalContract) -> Value {
    json!({
        "id": contract.id,
        "goal_id": contract.goal_id,
        "criteria": contract.criteria,
        "verification": contract.verification,
        "state": contract.state,
        "created_at": contract.created_at,
        "updated_at": contract.updated_at,
    })
}

/// The JSON shape of a job.
fn job_json(job: &phoenix_storage::contracts::Job) -> Value {
    json!({
        "id": job.id,
        "kind": job.kind,
        "state": job.state,
        "run_id": job.run_id,
        "thread_id": job.thread_id,
        "detail": job.detail,
        "error": job.error,
        "created_at": job.created_at,
        "started_at": job.started_at,
        "ended_at": job.ended_at,
    })
}

/// The JSON shape of a delivery receipt.
fn delivery_json(delivery: &phoenix_storage::contracts::Delivery) -> Value {
    json!({
        "id": delivery.id,
        "run_id": delivery.run_id,
        "kind": delivery.kind,
        "target": delivery.target,
        "detail": delivery.detail,
        "created_at": delivery.created_at,
    })
}
