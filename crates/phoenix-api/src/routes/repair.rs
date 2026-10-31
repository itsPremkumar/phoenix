//! The repair queue routes.
//!
//! The self-healing loop is bounded, and when the bound is reached or the failure is one
//! no automatic fix is known for, the work is handed to a human rather than dropped.
//! These routes are that handoff: the queue, the attempts behind it, and the closure of
//! one that somebody has picked up.
//!
//! The routes do not run commands. The classification of a failure and the decision to
//! hand it over are exposed, but the execution of a test command goes through the
//! policy-gated tool registry, not through the API.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use phoenix_orchestrator::repair;
use serde::Deserialize;
use serde_json::json;

use crate::AppState;

/// The repair routes.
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

/// The query for the handoff list.
#[derive(Debug, Deserialize)]
pub struct HandoffQuery {
    /// The state to filter by: `open` or `resolved`.
    #[serde(default)]
    pub state: Option<String>,
    /// The maximum number of handoffs to return.
    limit: Option<usize>,
}

/// The query for the attempts.
#[derive(Debug, Deserialize)]
pub struct AttemptQuery {
    /// The loop whose attempts are wanted.
    pub loop_id: String,
    /// The maximum number of attempts to return.
    #[serde(default)]
    pub limit: Option<usize>,
}

/// The body of a classification.
#[derive(Debug, Deserialize)]
pub struct ClassifyRequest {
    /// What the test run printed.
    pub output: String,
}

/// The body of a closure.
#[derive(Debug, Deserialize)]
pub struct ResolveRequest {
    /// How the work was closed.
    pub resolution: String,
}

/// The JSON shape of one attempt.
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

/// The JSON shape of one handoff.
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

/// The handoffs waiting for a human.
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
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// The attempts of one loop.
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
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// Close a handoff somebody has picked up.
async fn resolve_handoff(
    State(state): State<AppState>,
    principal: crate::Principal,
    Path(id): Path<String>,
    Json(body): Json<ResolveRequest>,
) -> Response {
    match state
        .repair_repository()
        .resolve_handoff(&id, &principal.id.to_string(), &body.resolution)
        .await
    {
        Ok(Some(handoff)) => Json(json!({"data": handoff_json(&handoff)})).into_response(),
        Ok(None) => crate::api_error(
            StatusCode::NOT_FOUND,
            "no open handoff with that identifier",
        ),
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, &error.public_message()),
    }
}

/// Classify what a test run printed and say whether a fix is known.
///
/// The answer is deterministic: the same output always gives the same class and the same
/// proposal, or the same refusal.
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
