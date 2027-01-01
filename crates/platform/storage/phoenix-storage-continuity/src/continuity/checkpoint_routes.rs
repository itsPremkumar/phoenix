use std::path::PathBuf;

use crate::checkpoint::{Checkpoint, CheckpointStore};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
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

fn open_checkpoint_store(root: &std::path::Path) -> Result<CheckpointStore, Response> {
    CheckpointStore::open(root).map_err(|error| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": error.to_string()})),
        )
            .into_response()
    })
}

fn checkpoint_store(state: &CheckpointRouteState) -> Result<CheckpointStore, Response> {
    let Some(root) = state.workspace_root.as_ref() else {
        return Err((
            StatusCode::CONFLICT,
            Json(json!({"error": "no workspace root is a git repository"})),
        )
            .into_response());
    };
    open_checkpoint_store(root)
}

fn checkpoint_json(checkpoint: Checkpoint) -> serde_json::Value {
    json!({
        "id": checkpoint.id,
        "commit": checkpoint.commit,
        "tree": checkpoint.tree,
        "parent": checkpoint.parent,
        "message": checkpoint.message,
        "changed_files": checkpoint.changed_files,
    })
}

pub async fn list_checkpoints(State(state): State<CheckpointRouteState>) -> Response {
    let Some(root) = state.workspace_root.as_ref() else {
        return Json(json!({"data": [], "reason": "no workspace root is a git repository"}))
            .into_response();
    };
    match open_checkpoint_store(root) {
        Ok(store) => match store.list() {
            Ok(checkpoints) => Json(json!({
                "data": checkpoints.into_iter().map(checkpoint_json).collect::<Vec<_>>()
            }))
            .into_response(),
            Err(error) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": error.to_string()})),
            )
                .into_response(),
        },
        Err(response) => response,
    }
}

pub async fn create_checkpoint(
    State(state): State<CheckpointRouteState>,
    Json(body): Json<CreateCheckpoint>,
) -> Response {
    let store = match checkpoint_store(&state) {
        Ok(store) => store,
        Err(response) => return response,
    };
    let message = body
        .message
        .unwrap_or_else(|| "phoenix checkpoint".to_string());
    match store.create(&body.id, &message) {
        Ok(checkpoint) => (StatusCode::CREATED, Json(checkpoint_json(checkpoint))).into_response(),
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
    let store = match checkpoint_store(&state) {
        Ok(store) => store,
        Err(response) => return response,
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
    let store = match checkpoint_store(&state) {
        Ok(store) => store,
        Err(response) => return response,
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

#[cfg(test)]
mod tests {
    use super::{checkpoint_json, checkpoint_store, Checkpoint, CheckpointRouteState};
    use axum::http::StatusCode;
    use serde_json::json;

    #[test]
    fn checkpoint_operations_keep_the_missing_workspace_conflict() {
        let result = checkpoint_store(&CheckpointRouteState::default());

        assert!(result.is_err());
        if let Err(response) = result {
            assert_eq!(response.status(), StatusCode::CONFLICT);
        }
    }

    #[test]
    fn checkpoint_json_keeps_the_complete_checkpoint_response_shape() {
        let value = checkpoint_json(Checkpoint {
            id: "cp-1".into(),
            commit: "abc123".into(),
            tree: "def456".into(),
            parent: Some("parent".into()),
            message: "save work".into(),
            changed_files: vec!["src/lib.rs".into()],
        });

        assert_eq!(
            value,
            json!({
                "id": "cp-1",
                "commit": "abc123",
                "tree": "def456",
                "parent": "parent",
                "message": "save work",
                "changed_files": ["src/lib.rs"],
            })
        );
    }
}
