//! The git shadow checkpoint routes.
//!
//! A checkpoint records the working tree on a dedicated ref, so an operator can take one
//! before a risky change and roll back to it afterwards. The routes never move a branch and
//! never stage anything: the repository's own index and `HEAD` are untouched.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_checkpoint::CheckpointStore;
use serde::Deserialize;
use serde_json::json;

use crate::AppState;

/// The checkpoint routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/checkpoints",
            get(list_checkpoints).post(create_checkpoint),
        )
        .route("/api/checkpoints/{id}/diff", get(checkpoint_diff))
        .route("/api/checkpoints/{id}/restore", post(restore_checkpoint))
        // Alpha names the same operation `rollback`; one handler serves both paths.
        .route("/api/checkpoints/{id}/rollback", post(restore_checkpoint))
}

/// The body of `POST /api/checkpoints`.
#[derive(Debug, Deserialize)]
pub struct CreateCheckpoint {
    /// The checkpoint's identifier.
    pub id: String,
    /// The message the checkpoint carries.
    #[serde(default)]
    pub message: Option<String>,
}

/// The repository the checkpoints belong to.
fn repository(state: &AppState) -> Option<std::path::PathBuf> {
    state
        .config
        .security
        .workspace_roots
        .first()
        .cloned()
        .filter(|root| root.join(".git").exists())
}

/// The checkpoints of the repository.
async fn list_checkpoints(State(state): State<AppState>) -> Response {
    let Some(root) = repository(&state) else {
        return Json(json!({"data": [], "reason": "no workspace root is a git repository"}))
            .into_response();
    };
    match CheckpointStore::open(root) {
        Ok(store) => match store.list() {
            Ok(checkpoints) => Json(json!({
                "data": checkpoints
                    .iter()
                    .map(|checkpoint| json!({
                        "id": checkpoint.id,
                        "commit": checkpoint.commit,
                        "tree": checkpoint.tree,
                        "parent": checkpoint.parent,
                        "message": checkpoint.message,
                        "changed_files": checkpoint.changed_files,
                    }))
                    .collect::<Vec<_>>(),
            }))
            .into_response(),
            Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
        },
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

/// Take a checkpoint of the working tree.
async fn create_checkpoint(
    State(state): State<AppState>,
    axum::Json(body): axum::Json<CreateCheckpoint>,
) -> Response {
    let Some(root) = repository(&state) else {
        return crate::api_error(
            StatusCode::CONFLICT,
            "no workspace root is a git repository",
        );
    };
    let store = match CheckpointStore::open(root) {
        Ok(store) => store,
        Err(error) => {
            return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
        }
    };
    let message = body
        .message
        .unwrap_or_else(|| "phoenix checkpoint".to_string());
    match store.create(&body.id, &message) {
        Ok(checkpoint) => Json(json!({
            "id": checkpoint.id,
            "commit": checkpoint.commit,
            "tree": checkpoint.tree,
            "parent": checkpoint.parent,
            "message": checkpoint.message,
            "changed_files": checkpoint.changed_files,
        }))
        .into_response(),
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    }
}

/// The difference between a checkpoint and the working tree.
async fn checkpoint_diff(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    let Some(root) = repository(&state) else {
        return crate::api_error(
            StatusCode::CONFLICT,
            "no workspace root is a git repository",
        );
    };
    let store = match CheckpointStore::open(root) {
        Ok(store) => store,
        Err(error) => {
            return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
        }
    };
    match store.diff(&id) {
        Ok(diff) => Json(json!({"id": id, "diff": diff})).into_response(),
        Err(error) => crate::api_error(StatusCode::NOT_FOUND, &error.to_string()),
    }
}

/// Restore the tracked files to a checkpoint.
async fn restore_checkpoint(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    let Some(root) = repository(&state) else {
        return crate::api_error(
            StatusCode::CONFLICT,
            "no workspace root is a git repository",
        );
    };
    let store = match CheckpointStore::open(root) {
        Ok(store) => store,
        Err(error) => {
            return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
        }
    };
    match store.restore(&id) {
        Ok(changed) => Json(json!({"id": id, "restored": changed})).into_response(),
        Err(error) => crate::api_error(StatusCode::NOT_FOUND, &error.to_string()),
    }
}
