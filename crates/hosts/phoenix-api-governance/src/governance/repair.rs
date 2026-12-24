use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use phoenix_orchestrator::repair;
use serde::Deserialize;
use serde_json::json;

use phoenix_api_kernel::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/repair/handoffs", get(list_handoffs))
        .route(
            "/api/repair/handoffs/{id}/resolve",
            axum::routing::post(resolve_handoff),
        )
        .route("/api/repair/attempts", get(list_attempts))
        .route("/api/repair/classify", axum::routing::post(classify))
}

#[derive(Debug, Deserialize)]
pub struct HandoffQuery {
    #[serde(default)]
    pub state: Option<String>,
    limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct AttemptQuery {
    pub loop_id: String,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct ClassifyRequest {
    pub output: String,
}

#[derive(Debug, Deserialize)]
pub struct ResolveRequest {
    pub resolution: String,
}

fn attempt_json(attempt: &phoenix_storage_surrealdb::repair::RepairAttempt) -> serde_json::Value {
    json!({
        "id": attempt.id,
        "loop_id": attempt.loop_id,
        "iteration": attempt.iteration,
        "command": attempt.command,
        "outcome": attempt.outcome,
        "failure_class": attempt.failure_class,
        "detail": attempt.detail,
        "created_at": attempt.created_at,
    })
}

fn handoff_json(handoff: &phoenix_storage_surrealdb::repair::RepairHandoff) -> serde_json::Value {
    json!({
        "id": handoff.id,
        "loop_id": handoff.loop_id,
        "reason": handoff.reason,
        "summary": handoff.summary,
        "attempts": handoff.attempts,
        "state": handoff.state,
        "owner_id": handoff.owner_id,
        "created_at": handoff.created_at,
        "resolved_at": handoff.resolved_at,
        "resolution": handoff.resolution,
    })
}

async fn list_handoffs(
    State(state): State<AppState>,
    Query(query): Query<HandoffQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(50).clamp(1, 500);
    let filter = query
        .state
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    match state.repair_repository().list_handoffs(filter, limit).await {
        Ok(handoffs) => Json(json!({
            "data": handoffs.iter().map(handoff_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => phoenix_api_kernel::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.public_message(),
        ),
    }
}

async fn list_attempts(
    State(state): State<AppState>,
    Query(query): Query<AttemptQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(50).clamp(1, 500);
    match state
        .repair_repository()
        .list_attempts(&query.loop_id, limit)
        .await
    {
        Ok(attempts) => Json(json!({
            "data": attempts.iter().map(attempt_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => phoenix_api_kernel::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.public_message(),
        ),
    }
}

async fn resolve_handoff(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Path(id): Path<String>,
    Json(body): Json<ResolveRequest>,
) -> Response {
    match state
        .repair_repository()
        .resolve_handoff(&id, &principal.id.to_string(), &body.resolution)
        .await
    {
        Ok(Some(handoff)) => Json(json!({"data": handoff_json(&handoff)})).into_response(),
        Ok(None) => phoenix_api_kernel::api_error(
            StatusCode::NOT_FOUND,
            "no open handoff with that identifier",
        ),
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, &error.public_message())
        }
    }
}

async fn classify(Json(body): Json<ClassifyRequest>) -> Response {
    let class = repair::classify_output(&body.output);
    let fix = repair::propose_fix(class, &body.output);
    Json(json!({
        "data": {
            "failure_class": class.as_str(),
            "rule": class.rule(),
            "retryable": class.is_retryable(),
            "needs_human": class.needs_human(),
            "candidate_fix": fix.map(|fix| json!({
                "description": fix.description,
                "command": fix.command,
            })),
            "summary": repair::summarize(&body.output, 8),
        }
    }))
    .into_response()
}
