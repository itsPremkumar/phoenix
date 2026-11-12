//! HTTP surface owned by the canonical goals plugin.

use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use phoenix_core::{GoalId, GoalState};
use phoenix_storage_surrealdb::{GoalIntegrity, GoalRow, TaskRow};
use serde_json::{json, Value};
use std::sync::Arc;

use crate::service::{GoalsService, RepositoryGoalsService};

#[derive(Clone)]
struct GoalsApiState {
    service: Arc<dyn GoalsService>,
}

/// Create a plugin-relative router; the API host nests it under this plugin's namespace.
pub fn create_router(service: Arc<RepositoryGoalsService>) -> Router {
    let service: Arc<dyn GoalsService> = service;
    Router::new()
        .route("/goals", get(list_goals).post(create_goal))
        .route("/goals/{goal_id}", get(get_goal))
        .route("/goals/{goal_id}/transition", post(transition_goal))
        .route("/goals/{goal_id}/tasks", get(goal_tasks))
        .route("/goals/{goal_id}/integrity", get(goal_integrity))
        .with_state(GoalsApiState { service })
}

#[derive(Debug)]
struct ApiError {
    status: StatusCode,
    kind: &'static str,
    message: String,
}

impl ApiError {
    fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            kind: "invalid_request",
            message: message.into(),
        }
    }

    fn not_found(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            kind: "not_found",
            message: message.into(),
        }
    }

    fn storage(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            kind: "storage",
            message: message.into(),
        }
    }
}

fn service_error(error: phoenix_core::PhoenixError) -> ApiError {
    let (status, kind) = match &error {
        phoenix_core::PhoenixError::Invalid(_) => (StatusCode::BAD_REQUEST, "invalid_state"),
        phoenix_core::PhoenixError::NotFound { .. } => (StatusCode::NOT_FOUND, "not_found"),
        _ => (StatusCode::INTERNAL_SERVER_ERROR, "storage"),
    };
    ApiError {
        status,
        kind,
        message: error.to_string(),
    }
}

fn optional_string(body: &Value, field: &str) -> Result<Option<String>, ApiError> {
    match body.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(ApiError::bad_request(format!(
            "{field} must be a string or null"
        ))),
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(json!({"error": self.message, "kind": self.kind})),
        )
            .into_response()
    }
}

async fn list_goals(State(state): State<GoalsApiState>) -> Result<Json<Value>, ApiError> {
    let goals = state
        .service
        .goals(100)
        .await
        .map_err(|error| ApiError::storage(error.to_string()))?;
    Ok(Json(
        json!({"goals": goals.iter().map(goal_value).collect::<Vec<_>>()}),
    ))
}

async fn create_goal(
    State(state): State<GoalsApiState>,
    Json(body): Json<Value>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let title = body
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .ok_or_else(|| ApiError::bad_request("title must be a non-empty string"))?;
    let goal = state
        .service
        .create_goal(
            title,
            optional_string(&body, "description")?,
            optional_string(&body, "plan")?,
            optional_string(&body, "budget")?,
        )
        .await
        .map_err(|error| ApiError::storage(error.to_string()))?;
    Ok((StatusCode::CREATED, Json(goal_value(&goal))))
}

async fn get_goal(
    State(state): State<GoalsApiState>,
    Path(goal_id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let id = parse_goal_id(&goal_id)?;
    let goal = state
        .service
        .goal(id)
        .await
        .map_err(|error| ApiError::storage(error.to_string()))?
        .ok_or_else(|| ApiError::not_found(format!("goal {goal_id} was not found")))?;
    Ok(Json(goal_value(&goal)))
}

async fn transition_goal(
    State(state): State<GoalsApiState>,
    Path(goal_id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let id = parse_goal_id(&goal_id)?;
    let next_state = body
        .get("state")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::bad_request("state must be a goal state string"))?;
    let next_state = GoalState::parse(next_state)
        .ok_or_else(|| ApiError::bad_request("state is not a recognized goal state"))?;
    let goal = state
        .service
        .transition_goal(id, next_state)
        .await
        .map_err(service_error)?;
    Ok(Json(goal_value(&goal)))
}

async fn goal_tasks(
    State(state): State<GoalsApiState>,
    Path(goal_id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let id = parse_goal_id(&goal_id)?;
    if state
        .service
        .goal(id)
        .await
        .map_err(|error| ApiError::storage(error.to_string()))?
        .is_none()
    {
        return Err(ApiError::not_found(format!("goal {goal_id} was not found")));
    }
    let tasks = state
        .service
        .goal_tasks(id)
        .await
        .map_err(|error| ApiError::storage(error.to_string()))?;
    Ok(Json(
        json!({"tasks": tasks.iter().map(task_value).collect::<Vec<_>>()}),
    ))
}

async fn goal_integrity(
    State(state): State<GoalsApiState>,
    Path(goal_id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let id = parse_goal_id(&goal_id)?;
    if state
        .service
        .goal(id)
        .await
        .map_err(service_error)?
        .is_none()
    {
        return Err(ApiError::not_found(format!("goal {goal_id} was not found")));
    }
    let integrity = state
        .service
        .goal_integrity(id)
        .await
        .map_err(service_error)?;
    Ok(Json(integrity_value(&integrity)))
}

fn parse_goal_id(value: &str) -> Result<GoalId, ApiError> {
    value
        .parse()
        .map_err(|_| ApiError::bad_request("goal_id is not a valid goal identifier"))
}

fn goal_value(goal: &GoalRow) -> Value {
    json!({
        "id": goal.id,
        "title": goal.title,
        "description": goal.description,
        "state": goal.state,
        "plan": goal.plan,
        "created_at": goal.created_at,
        "updated_at": goal.updated_at,
        "completed_at": goal.completed_at,
        "budget": goal.budget,
        "result": goal.result,
    })
}

fn task_value(task: &TaskRow) -> Value {
    json!({
        "id": task.id,
        "goal_id": task.goal_id,
        "parent_id": task.parent_id,
        "title": task.title,
        "description": task.description,
        "role": task.role,
        "state": task.state,
        "priority": task.priority,
        "acceptance": task.acceptance,
        "result": task.result,
        "error": task.error,
        "attempts": task.attempts,
        "max_attempts": task.max_attempts,
        "model": task.model,
        "created_at": task.created_at,
        "updated_at": task.updated_at,
        "started_at": task.started_at,
        "ended_at": task.ended_at,
        "tokens_in": task.tokens_in,
        "tokens_out": task.tokens_out,
        "cost_micros": task.cost_micros,
        "owner_agent": task.owner_agent,
    })
}

fn integrity_value(integrity: &GoalIntegrity) -> Value {
    json!({
        "goal_id": integrity.goal_id,
        "met": integrity.met,
        "unmet": integrity.unmet,
        "tasks_without_result": integrity.tasks_without_result,
        "complete": integrity.complete,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use phoenix_storage_surrealdb::SurrealRepositories;
    use tower::ServiceExt;

    async fn in_memory_service() -> (Arc<RepositoryGoalsService>, SurrealRepositories) {
        let repositories = SurrealRepositories::open_in_memory(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE).await.unwrap();
        let repositories = repositories.scoped_to(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
        (
            RepositoryGoalsService::new(
                "local",
                repositories.tasks.clone(),
                repositories.goals.clone(),
                Some(repositories.goal_contracts.clone()),
                Some(repositories.ownership.clone()),
            ),
            repositories,
        )
    }

    #[tokio::test]
    async fn plugin_api_creates_and_reads_a_goal_through_its_service() {
        let (service, _) = in_memory_service().await;
        let app = create_router(service.clone());
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/goals")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"title":"plugin-owned goal"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        let created: Value = serde_json::from_slice(
            &axum::body::to_bytes(response.into_body(), 64 * 1024)
                .await
                .unwrap(),
        )
        .unwrap();
        let goal_id = created["id"].as_str().unwrap();
        let _: GoalId = goal_id.parse().unwrap();

        let response = app
            .oneshot(
                Request::builder()
                    .uri(format!("/goals/{goal_id}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let fetched: Value = serde_json::from_slice(
            &axum::body::to_bytes(response.into_body(), 64 * 1024)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(fetched["title"], "plugin-owned goal");
    }

    #[tokio::test]
    async fn plugin_api_rejects_empty_titles_and_invalid_goal_ids() {
        let (service, _) = in_memory_service().await;
        let app = create_router(service);
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/goals")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"title":"  "}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/goals/not-a-goal-id")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }
}
