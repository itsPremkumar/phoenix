//! The subagent batch routes.
//!
//! A batch is a durable group of subagent tasks. It is created as one unit, its progress
//! is observable, and a task can finish without losing the rest of the batch.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use phoenix_core::GoalId;
use serde::Deserialize;
use serde_json::{json, Value};
use std::str::FromStr;

use crate::AppState;

/// The batch routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/subagents/batches",
            get(list_batches).post(create_batch),
        )
        .route("/api/subagents/batches/{batch_id}/tasks", get(batch_tasks))
        .route(
            "/api/subagents/batches/{batch_id}/tasks/{task_id}",
            patch(update_batch_task),
        )
        .route(
            "/api/subagents/batches/{batch_id}/state",
            patch(update_batch_state),
        )
}

/// The body of a batch.
#[derive(Debug, Deserialize)]
pub struct CreateBatchRequest {
    /// The prompts the batch runs.
    pub prompts: Vec<String>,
    /// The goal the batch belongs to.
    #[serde(default)]
    pub goal_id: Option<String>,
    /// The budget, as JSON.
    #[serde(default)]
    pub budget: Option<serde_json::Value>,
}

/// The body of a task update.
#[derive(Debug, Deserialize)]
pub struct TaskUpdateRequest {
    /// The state of the task: `running`, `completed`, `failed` or `cancelled`.
    pub state: String,
    /// The result, for a completed task.
    #[serde(default)]
    pub result: Option<String>,
    /// The error, for a failed task.
    #[serde(default)]
    pub error: Option<String>,
}

/// The body of a batch state update.
#[derive(Debug, Deserialize)]
pub struct BatchStateRequest {
    /// The state of the batch.
    pub state: String,
    /// The worker that claimed it.
    #[serde(default)]
    pub worker_id: Option<String>,
}

/// The query for the batch list.
#[derive(Debug, Deserialize)]
pub struct BatchQuery {
    /// Only the batches in this state.
    state: Option<String>,
    /// The maximum number of batches to return.
    limit: Option<usize>,
}

/// Create a batch.
async fn create_batch(
    State(state): State<AppState>,
    Json(body): Json<CreateBatchRequest>,
) -> Response {
    let goal_id = match body.goal_id.as_deref() {
        Some(raw) => match GoalId::from_str(raw) {
            Ok(id) => Some(id),
            Err(_) => return crate::api_error(StatusCode::BAD_REQUEST, "invalid goal id"),
        },
        None => None,
    };
    let budget = body.budget.map(|value| value.to_string());
    match state
        .store
        .create_subagent_batch(goal_id, &body.prompts, budget.as_deref())
        .await
    {
        Ok(batch) => (
            StatusCode::CREATED,
            Json(json!({"data": batch_json(&batch)})),
        )
            .into_response(),
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, &error.public_message()),
    }
}

/// The batches.
async fn list_batches(State(state): State<AppState>, Query(query): Query<BatchQuery>) -> Response {
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    match state
        .store
        .list_subagent_batches(query.state.as_deref(), limit)
        .await
    {
        Ok(batches) => Json(json!({
            "data": batches.iter().map(batch_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// The tasks of a batch.
async fn batch_tasks(
    State(state): State<AppState>,
    Path(batch_id): Path<String>,
    Query(query): Query<BatchQuery>,
) -> Response {
    if state
        .store
        .get_subagent_batch(&batch_id)
        .await
        .ok()
        .flatten()
        .is_none()
    {
        return crate::api_error(StatusCode::NOT_FOUND, "batch not found");
    }
    match state
        .store
        .list_subagent_batch_tasks(&batch_id, query.limit.unwrap_or(200))
        .await
    {
        Ok(tasks) => Json(json!({
            "data": tasks.iter().map(task_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// Update one task of a batch.
async fn update_batch_task(
    State(state): State<AppState>,
    Path((batch_id, task_id)): Path<(String, String)>,
    Json(body): Json<TaskUpdateRequest>,
) -> Response {
    let changed = match body.state.as_str() {
        "running" => {
            state
                .store
                .set_subagent_batch_task_running(&task_id, &batch_id)
                .await
        }
        "completed" => {
            state
                .store
                .complete_subagent_batch_task(
                    &task_id,
                    &batch_id,
                    body.result.as_deref().unwrap_or(""),
                    false,
                    None,
                )
                .await
        }
        "failed" => {
            state
                .store
                .complete_subagent_batch_task(
                    &task_id,
                    &batch_id,
                    body.result.as_deref().unwrap_or(""),
                    true,
                    body.error.as_deref(),
                )
                .await
        }
        "cancelled" => {
            let _ = body;
            state
                .store
                .complete_subagent_batch_task(&task_id, &batch_id, "", true, Some("cancelled"))
                .await
        }
        _ => return crate::api_error(StatusCode::BAD_REQUEST, "unknown task state"),
    };
    match changed {
        Ok(true) => Json(json!({"updated": true})).into_response(),
        Ok(false) => crate::api_error(StatusCode::NOT_FOUND, "task not found or not pending"),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// Update the state of a batch.
async fn update_batch_state(
    State(state): State<AppState>,
    Path(batch_id): Path<String>,
    Json(body): Json<BatchStateRequest>,
) -> Response {
    match state
        .store
        .set_subagent_batch_state(&batch_id, &body.state, body.worker_id.as_deref())
        .await
    {
        Ok(true) => Json(json!({"updated": true})).into_response(),
        Ok(false) => crate::api_error(StatusCode::NOT_FOUND, "batch not found"),
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, &error.public_message()),
    }
}

/// The JSON shape of a batch.
fn batch_json(batch: &phoenix_storage_surrealdb::batches::SubagentBatch) -> Value {
    json!({
        "id": batch.id,
        "goal_id": batch.goal_id,
        "worker_id": batch.worker_id,
        "state": batch.state,
        "task_count": batch.task_count,
        "completed": batch.completed,
        "failed": batch.failed,
        "budget": batch.budget_json,
        "created_at": batch.created_at,
        "started_at": batch.started_at,
        "ended_at": batch.ended_at,
    })
}

/// The JSON shape of a task.
fn task_json(task: &phoenix_storage_surrealdb::batches::SubagentBatchTask) -> Value {
    json!({
        "id": task.id,
        "batch_id": task.batch_id,
        "state": task.state,
        "result": task.result,
        "error": task.error,
        "created_at": task.created_at,
        "started_at": task.started_at,
        "ended_at": task.ended_at,
    })
}
