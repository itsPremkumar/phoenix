use axum::http::StatusCode;
use axum::{
    extract::{Query, State},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

use crate::continuity::assembler::{AssemblerConfig, ContextAssembler};
use crate::continuity::context_graph::{ContextDecision, ContextFact};
use crate::continuity::handoff::{SessionHandoffManager, SessionSnapshot};
use crate::continuity::identity::{IdentityResolver, PlatformKind};

#[derive(Clone)]
pub struct ContinuityApiState {
    pub identity: Arc<IdentityResolver>,
    pub handoff: Arc<SessionHandoffManager>,
    pub assembler: Arc<ContextAssembler>,
}

#[derive(Deserialize)]
pub struct ResolveIdentityRequest {
    pub platform: PlatformKind,
    pub external_id: String,
    pub display_name: Option<String>,
    pub workspace_id: Option<String>,
}

#[derive(Deserialize)]
pub struct AssembleContextRequest {
    pub task_id: String,
    pub facts: Vec<ContextFact>,
    pub decisions: Vec<ContextDecision>,
}

#[derive(Deserialize)]
pub struct RestoreSessionParams {
    pub session_id: String,
}

pub fn create_router(
    identity: Arc<IdentityResolver>,
    handoff: Arc<SessionHandoffManager>,
    assembler_config: Option<AssemblerConfig>,
) -> Router {
    let assembler = Arc::new(ContextAssembler::new(assembler_config.unwrap_or_default()));
    let state = ContinuityApiState {
        identity,
        handoff,
        assembler,
    };

    Router::new()
        .route("/identity/resolve", post(resolve_identity))
        .route("/context/assemble", post(assemble_context))
        .route(
            "/session/snapshot",
            post(save_session_snapshot).delete(delete_session_snapshot),
        )
        .route("/session/restore", get(restore_session))
        .with_state(state)
}

async fn resolve_identity(
    State(state): State<ContinuityApiState>,
    Json(req): Json<ResolveIdentityRequest>,
) -> Response {
    let display_name = req.display_name.as_deref().unwrap_or("Unknown");
    let workspace_id = req.workspace_id.as_deref().unwrap_or("default");

    let user = state
        .identity
        .resolve_or_create(req.platform, &req.external_id, display_name, workspace_id)
        .await;

    Json(json!(user)).into_response()
}

async fn assemble_context(
    State(state): State<ContinuityApiState>,
    Json(req): Json<AssembleContextRequest>,
) -> Response {
    let pkg = state
        .assembler
        .assemble(&req.task_id, req.facts, req.decisions);
    Json(json!(pkg)).into_response()
}

async fn save_session_snapshot(
    State(state): State<ContinuityApiState>,
    Json(snapshot): Json<SessionSnapshot>,
) -> Response {
    state.handoff.capture_snapshot(snapshot).await;
    Json(json!({ "status": "captured" })).into_response()
}

async fn restore_session(
    State(state): State<ContinuityApiState>,
    Query(params): Query<RestoreSessionParams>,
) -> Response {
    match state.handoff.restore_session(&params.session_id).await {
        Some(snapshot) => Json(json!(snapshot)).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Session snapshot not found" })),
        )
            .into_response(),
    }
}

async fn delete_session_snapshot(
    State(state): State<ContinuityApiState>,
    Query(params): Query<RestoreSessionParams>,
) -> Response {
    if state.handoff.remove_session(&params.session_id).await {
        Json(json!({ "status": "removed" })).into_response()
    } else {
        (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Session snapshot not found" })),
        )
            .into_response()
    }
}
