//! Checkpoint HTTP route definitions and handlers for Phoenix Continuity.

use std::path::PathBuf;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_checkpoint::CheckpointStore;
use serde::Deserialize;
use serde_json::json;

#[derive(Clone, Default)]
pub struct CheckpointRouteState {
    pub workspace_root: Option<PathBuf>,
}

pub fn router(state: CheckpointRouteState) -> Router {
    Router::new()
        .route(
            "/api/checkpoints",
            get(list_checkpoints).post(create_checkpoint),
        )
        .route("/api/checkpoints/{id}/diff", get(checkpoint_diff))
        .route("/api/checkpoints/{id}/restore", post(restore_checkpoint))
        .route("/api/checkpoints/{id}/rollback", post(restore_checkpoint))
        .with_state(state)
}

#[derive(Debug, Deserialize)]
pub struct CreateCheckpoint {
    pub id: String,
    #[serde(default)]
    pub message: Option<String>,
}

pub async fn list_checkpoints(State(state): State<CheckpointRouteState>) -> Response {
    let Some(root) = state.workspace_root.as_ref() else {
        return Json(json!({"data": [], "reason": "no workspace root is a git repository"}))
            .into_response();
    };
    match CheckpointStore::open(root) {
        Ok(store) => match store.list() {
            Ok(checkpoints) => Json(json!({
                "data": checkpoints.into_iter().map(|item| json!({
                    "id": item.id,
                    "commit": item.commit,
                    "tree": item.tree,
                    "parent": item.parent,
                    "message": item.message,
                    "changed_files": item.changed_files,
                })).collect::<Vec<_>>()
            }))
            .into_response(),
            Err(error) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": error.to_string()})),
            )
                .into_response(),
        },
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

pub async fn create_checkpoint(
    State(state): State<CheckpointRouteState>,
    Json(body): Json<CreateCheckpoint>,
) -> Response {
    let Some(root) = state.workspace_root.as_ref() else {
        return (
            StatusCode::CONFLICT,
            Json(json!({"error": "no workspace root is a git repository"})),
        )
            .into_response();
    };
    let store = match CheckpointStore::open(root) {
        Ok(store) => store,
        Err(error) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": error.to_string()})),
            )
                .into_response();
        }
    };
    let message = body
        .message
        .unwrap_or_else(|| "phoenix checkpoint".to_string());
    match store.create(&body.id, &message) {
        Ok(checkpoint) => (
            StatusCode::CREATED,
            Json(json!({
                "id": checkpoint.id,
                "commit": checkpoint.commit,
                "tree": checkpoint.tree,
                "parent": checkpoint.parent,
                "message": checkpoint.message,
                "changed_files": checkpoint.changed_files,
            })),
        )
            .into_response(),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

pub async fn checkpoint_diff(
    State(state): State<CheckpointRouteState>,
    Path(id): Path<String>,
) -> Response {
    let Some(root) = state.workspace_root.as_ref() else {
        return (
            StatusCode::CONFLICT,
            Json(json!({"error": "no workspace root is a git repository"})),
        )
            .into_response();
    };
    let store = match CheckpointStore::open(root) {
        Ok(store) => store,
        Err(error) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": error.to_string()})),
            )
                .into_response();
        }
    };
    match store.diff(&id) {
        Ok(diff) => Json(json!({"id": id, "diff": diff})).into_response(),
        Err(error) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

pub async fn restore_checkpoint(
    State(state): State<CheckpointRouteState>,
    Path(id): Path<String>,
) -> Response {
    let Some(root) = state.workspace_root.as_ref() else {
        return (
            StatusCode::CONFLICT,
            Json(json!({"error": "no workspace root is a git repository"})),
        )
            .into_response();
    };
    let store = match CheckpointStore::open(root) {
        Ok(store) => store,
        Err(error) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": error.to_string()})),
            )
                .into_response();
        }
    };
    match store.restore(&id) {
        Ok(changed) => Json(json!({
            "id": id,
            "restored": true,
            "changed_files": changed,
        }))
        .into_response(),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}
