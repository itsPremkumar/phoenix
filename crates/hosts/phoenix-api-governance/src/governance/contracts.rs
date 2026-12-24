use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch};
use axum::{Json, Router};
use phoenix_core::{GoalId, RunId};
use phoenix_security::identity::Principal;
use serde::Deserialize;
use serde_json::{json, Value};
use std::str::FromStr;

use phoenix_api_kernel::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/goals/{goal_id}/contract",
            get(goal_contract).post(set_goal_contract),
        )
        .route(
            "/api/goals/{goal_id}/assessments",
            get(list_goal_assessments).post(create_goal_assessment),
        )
        .route(
            "/api/goals/{goal_id}/assessments/{assessment_id}/iterations",
            get(list_assessment_iterations).post(record_assessment_iteration),
        )
        .route("/api/contracts/jobs", get(list_jobs).post(create_job))
        .route("/api/contracts/jobs/{job_id}", patch(update_job))
        .route(
            "/api/runs/{run_id}/deliveries",
            get(list_deliveries).post(record_delivery),
        )
}

#[derive(Debug, Deserialize)]
pub struct ContractRequest {
    pub criteria: String,
    #[serde(default)]
    pub verification: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct GoalAssessmentRequest {
    pub name: String,
    pub metric: String,
    pub direction: String,
    pub baseline: f64,
    pub target: f64,
    #[serde(default)]
    pub tolerance: f64,
    #[serde(default)]
    pub min_improvement: f64,
    #[serde(default = "default_assessment_iterations")]
    pub max_iterations: u32,
    #[serde(default = "default_assessment_patience")]
    pub patience: u32,
}

fn default_assessment_iterations() -> u32 {
    10
}
fn default_assessment_patience() -> u32 {
    3
}

#[derive(Debug, Deserialize)]
pub struct GoalAssessmentIterationRequest {
    pub value: f64,
    pub evidence: Value,
}

#[derive(Debug, Deserialize)]
pub struct AssessmentIterationQuery {
    limit: Option<usize>,
}

async fn list_goal_assessments(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
) -> Response {
    let goal_id = match GoalId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, "invalid goal id"),
    };
    let Some(repository) = state.goal_contract_repository.as_ref() else {
        return phoenix_api_kernel::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "goal assessments require SurrealDB storage",
        );
    };
    match repository
        .scoped_to(&phoenix_api_kernel::memory_owner_for_principal(&principal))
        .list_goal_assessments(goal_id)
        .await
    {
        Ok(rows) => Json(json!({"data": rows.iter().map(assessment_json).collect::<Vec<_>>()}))
            .into_response(),
        Err(error) => phoenix_api_kernel::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.public_message(),
        ),
    }
}

async fn create_goal_assessment(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
    Json(body): Json<GoalAssessmentRequest>,
) -> Response {
    let goal_id = match GoalId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, "invalid goal id"),
    };
    let Some(repository) = state.goal_contract_repository.as_ref() else {
        return phoenix_api_kernel::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "goal assessments require SurrealDB storage",
        );
    };
    match repository
        .scoped_to(&phoenix_api_kernel::memory_owner_for_principal(&principal))
        .create_goal_assessment(phoenix_storage_surrealdb::contracts::GoalAssessmentSpec {
            goal_id,
            name: &body.name,
            metric: &body.metric,
            direction: &body.direction,
            baseline: body.baseline,
            target: body.target,
            tolerance: body.tolerance,
            min_improvement: body.min_improvement,
            max_iterations: body.max_iterations,
            patience: body.patience,
        })
        .await
    {
        Ok(row) => (
            StatusCode::CREATED,
            Json(json!({"data": assessment_json(&row)})),
        )
            .into_response(),
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, &error.public_message())
        }
    }
}

async fn list_assessment_iterations(
    State(state): State<AppState>,
    principal: Principal,
    Path((raw_goal_id, assessment_id)): Path<(String, String)>,
    Query(query): Query<AssessmentIterationQuery>,
) -> Response {
    let goal_id = match GoalId::from_str(&raw_goal_id) {
        Ok(id) => id,
        Err(_) => return phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, "invalid goal id"),
    };
    let Some(repository) = state.goal_contract_repository.as_ref() else {
        return phoenix_api_kernel::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "goal assessments require SurrealDB storage",
        );
    };
    let repository =
        repository.scoped_to(&phoenix_api_kernel::memory_owner_for_principal(&principal));
    match repository
        .goal_assessment_belongs_to(goal_id, &assessment_id)
        .await
    {
        Ok(true) => {}
        Ok(false) => {
            return phoenix_api_kernel::api_error(
                StatusCode::NOT_FOUND,
                "goal assessment not found",
            )
        }
        Err(error) => {
            return phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, &error.public_message())
        }
    }
    match repository
        .list_goal_assessment_iterations(&assessment_id, query.limit.unwrap_or(100).clamp(1, 100))
        .await
    {
        Ok(rows) => {
            Json(json!({"data": rows.iter().map(assessment_iteration_json).collect::<Vec<_>>()}))
                .into_response()
        }
        Err(error) => phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, &error.public_message()),
    }
}

async fn record_assessment_iteration(
    State(state): State<AppState>,
    principal: Principal,
    Path((raw_goal_id, assessment_id)): Path<(String, String)>,
    Json(body): Json<GoalAssessmentIterationRequest>,
) -> Response {
    let goal_id = match GoalId::from_str(&raw_goal_id) {
        Ok(id) => id,
        Err(_) => return phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, "invalid goal id"),
    };
    if body.evidence.is_null()
        || serde_json::to_vec(&body.evidence).map_or(true, |bytes| bytes.len() > 16 * 1024)
    {
        return phoenix_api_kernel::api_error(
            StatusCode::BAD_REQUEST,
            "evidence must be non-null JSON no larger than 16 KiB",
        );
    }
    let Some(repository) = state.goal_contract_repository.as_ref() else {
        return phoenix_api_kernel::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "goal assessments require SurrealDB storage",
        );
    };
    let repository =
        repository.scoped_to(&phoenix_api_kernel::memory_owner_for_principal(&principal));
    match repository
        .goal_assessment_belongs_to(goal_id, &assessment_id)
        .await
    {
        Ok(true) => {}
        Ok(false) => {
            return phoenix_api_kernel::api_error(
                StatusCode::NOT_FOUND,
                "goal assessment not found",
            )
        }
        Err(error) => {
            return phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, &error.public_message())
        }
    }
    match repository
        .record_goal_assessment_iteration(&assessment_id, body.value, &body.evidence)
        .await
    {
        Ok(row) => (
            StatusCode::CREATED,
            Json(json!({"data": assessment_iteration_json(&row)})),
        )
            .into_response(),
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, &error.public_message())
        }
    }
}

fn assessment_json(row: &phoenix_storage_surrealdb::GoalAssessment) -> Value {
    json!({"id": row.id, "goal_id": row.goal_id, "name": row.name, "metric": row.metric,
        "direction": row.direction, "baseline": row.baseline, "target": row.target,
        "tolerance": row.tolerance, "min_improvement": row.min_improvement,
        "max_iterations": row.max_iterations, "patience": row.patience,
        "iteration_count": row.iteration_count, "stale_iterations": row.stale_iterations,
        "best_value": row.best_value, "state": row.state, "stop_reason": row.stop_reason,
        "created_at": row.created_at, "updated_at": row.updated_at})
}

fn assessment_iteration_json(row: &phoenix_storage_surrealdb::GoalAssessmentIteration) -> Value {
    json!({"id": row.id, "assessment_id": row.assessment_id, "sequence": row.sequence,
        "value": row.value, "improved": row.improved, "best_value": row.best_value,
        "state": row.state, "stop_reason": row.stop_reason, "evidence": row.evidence,
        "created_at": row.created_at})
}

#[derive(Debug, Deserialize)]
pub struct JobRequest {
    pub kind: String,
    #[serde(default)]
    pub run_id: Option<String>,
    #[serde(default)]
    pub thread_id: Option<String>,
    #[serde(default)]
    pub detail: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct JobStateRequest {
    pub state: String,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct DeliveryRequest {
    pub kind: String,
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub detail: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct JobQuery {
    state: Option<String>,
    limit: Option<usize>,
}

async fn goal_contract(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
) -> Response {
    let goal_id = match GoalId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, "invalid goal id"),
    };
    let repository = state.goal_contract_repository.as_ref().map(|repository| {
        repository.scoped_to(&phoenix_api_kernel::memory_owner_for_principal(&principal))
    });
    let contracts = match if let Some(repository) = &repository {
        repository.list_goal_contracts(goal_id).await
    } else {
        state.store.list_goal_contracts(goal_id).await
    } {
        Ok(contracts) => contracts,
        Err(error) => {
            return phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &error.public_message(),
            );
        }
    };
    let integrity = match if let Some(repository) = &repository {
        repository.check_goal_integrity(goal_id).await
    } else {
        state.store.check_goal_integrity(goal_id).await
    } {
        Ok(integrity) => integrity,
        Err(error) => {
            return phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &error.public_message(),
            );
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

async fn set_goal_contract(
    State(state): State<AppState>,
    principal: Principal,
    Path(raw_id): Path<String>,
    Json(body): Json<ContractRequest>,
) -> Response {
    let goal_id = match GoalId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, "invalid goal id"),
    };
    let result = if let Some(repository) = state.goal_contract_repository.as_ref() {
        repository
            .scoped_to(&phoenix_api_kernel::memory_owner_for_principal(&principal))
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
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, &error.public_message())
        }
    }
}

async fn list_jobs(State(state): State<AppState>, Query(query): Query<JobQuery>) -> Response {
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    match state.store.list_jobs(query.state.as_deref(), limit).await {
        Ok(jobs) => Json(json!({
            "data": jobs.iter().map(job_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => phoenix_api_kernel::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.public_message(),
        ),
    }
}

async fn create_job(State(state): State<AppState>, Json(body): Json<JobRequest>) -> Response {
    let run_id = match body.run_id.as_deref() {
        Some(raw) => match raw.parse::<RunId>() {
            Ok(id) => Some(id),
            Err(_) => {
                return phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, "invalid run id")
            }
        },
        None => None,
    };
    let thread_id = match body.thread_id.as_deref() {
        Some(raw) => match raw.parse::<phoenix_core::ThreadId>() {
            Ok(id) => Some(id),
            Err(_) => {
                return phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, "invalid thread id")
            }
        },
        None => None,
    };
    match state
        .store
        .create_job(&body.kind, run_id, thread_id, body.detail.as_deref())
        .await
    {
        Ok(job) => (StatusCode::CREATED, Json(json!({"data": job_json(&job)}))).into_response(),
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, &error.public_message())
        }
    }
}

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
        Ok(false) => phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, "job not found"),
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, &error.public_message())
        }
    }
}

async fn list_deliveries(State(state): State<AppState>, Path(raw_id): Path<String>) -> Response {
    let run_id = match RunId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, "invalid run id"),
    };
    match state.store.list_deliveries(run_id).await {
        Ok(deliveries) => Json(json!({
            "data": deliveries.iter().map(delivery_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => phoenix_api_kernel::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.public_message(),
        ),
    }
}

async fn record_delivery(
    State(state): State<AppState>,
    Path(raw_id): Path<String>,
    Json(body): Json<DeliveryRequest>,
) -> Response {
    let run_id = match RunId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => return phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, "invalid run id"),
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
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, &error.public_message())
        }
    }
}

fn contract_json(contract: &phoenix_storage_surrealdb::contracts::GoalContract) -> Value {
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

fn job_json(job: &phoenix_storage_surrealdb::contracts::Job) -> Value {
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

fn delivery_json(delivery: &phoenix_storage_surrealdb::contracts::Delivery) -> Value {
    json!({
        "id": delivery.id,
        "run_id": delivery.run_id,
        "kind": delivery.kind,
        "target": delivery.target,
        "detail": delivery.detail,
        "created_at": delivery.created_at,
    })
}
