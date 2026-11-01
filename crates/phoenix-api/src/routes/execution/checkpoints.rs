//! The git shadow checkpoint routes, delegated to `phoenix-continuity`.

use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_continuity::checkpoint_routes::{
    self as engine_routes, CheckpointRouteState, CreateCheckpoint,
};

use crate::AppState;

fn to_checkpoint_state(state: &AppState) -> CheckpointRouteState {
    let workspace_root = state
        .config
        .security
        .workspace_roots
        .first()
        .cloned()
        .filter(|root| root.join(".git").exists());
    CheckpointRouteState { workspace_root }
}

/// The checkpoint routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/checkpoints",
            get(|State(s): State<AppState>| async move {
                engine_routes::list_checkpoints(State(to_checkpoint_state(&s))).await
            })
            .post(
                |State(s): State<AppState>, req: Json<CreateCheckpoint>| async move {
                    engine_routes::create_checkpoint(State(to_checkpoint_state(&s)), req).await
                },
            ),
        )
        .route(
            "/api/checkpoints/{id}/diff",
            get(
                |State(s): State<AppState>, p: Path<String>| async move {
                    engine_routes::checkpoint_diff(State(to_checkpoint_state(&s)), p).await
                },
            ),
        )
        .route(
            "/api/checkpoints/{id}/restore",
            post(
                |State(s): State<AppState>, p: Path<String>| async move {
                    engine_routes::restore_checkpoint(State(to_checkpoint_state(&s)), p).await
                },
            ),
        )
        .route(
            "/api/checkpoints/{id}/rollback",
            post(
                |State(s): State<AppState>, p: Path<String>| async move {
                    engine_routes::restore_checkpoint(State(to_checkpoint_state(&s)), p).await
                },
            ),
        )
}
