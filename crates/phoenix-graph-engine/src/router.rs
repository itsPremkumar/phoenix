//! Axum HTTP Router for `phoenix.graph.engine` Plugin.
//!
//! Exposes namespaced endpoints under `/api/plugins/phoenix.graph.engine/v1/*`.

use axum::{
    extract::{Query, State},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use crate::api::GraphPanelApi;

#[derive(Clone)]
pub struct GraphApiState {
    pub panel_api: Arc<GraphPanelApi>,
}

#[derive(Deserialize)]
pub struct NeighborhoodParams {
    pub workspace: Option<String>,
    pub entity_id: String,
    pub max_depth: Option<u8>,
}

#[derive(Deserialize)]
pub struct ReconcileRequest {
    pub file_path: String,
    pub new_content: String,
}

#[derive(Deserialize)]
pub struct DeliberationRequest {
    pub goal_id: String,
    pub initial_hypothesis: String,
    pub branches: Vec<String>,
}

pub fn create_router(panel_api: Arc<GraphPanelApi>) -> Router {
    let state = GraphApiState { panel_api };

    Router::new()
        .route("/neighborhood", get(get_neighborhood))
        .route("/cpm", post(compute_cpm))
        .route("/reconcile", post(reconcile_drift))
        .route("/proactive/inbox", get(get_proactive_inbox))
        .route("/got/deliberate", post(run_deliberation))
        .with_state(state)
}

async fn get_neighborhood(
    State(state): State<GraphApiState>,
    Query(params): Query<NeighborhoodParams>,
) -> Response {
    let workspace = params.workspace.as_deref().unwrap_or("default");
    let max_depth = params.max_depth.unwrap_or(2);

    match state
        .panel_api
        .get_neighborhood(workspace, &params.entity_id, max_depth)
        .await
    {
        Ok(json_data) => Json(json_data).into_response(),
        Err(err) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

async fn compute_cpm(
    State(state): State<GraphApiState>,
    Json(payload): Json<Value>,
) -> Response {
    let nodes = payload.get("nodes").cloned().unwrap_or_else(|| json!([]));
    let edges = payload.get("edges").cloned().unwrap_or_else(|| json!([]));

    match state.panel_api.get_cpm_schedule(nodes, edges).await {
        Ok(result) => Json(result).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

async fn reconcile_drift(
    State(state): State<GraphApiState>,
    Json(req): Json<ReconcileRequest>,
) -> Response {
    match state
        .panel_api
        .reconcile_source_drift(&req.file_path, &req.new_content)
        .await
    {
        Ok(report) => Json(report).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

async fn get_proactive_inbox(State(state): State<GraphApiState>) -> Response {
    match state.panel_api.get_proactive_inbox().await {
        Ok(inbox) => Json(inbox).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

async fn run_deliberation(
    State(state): State<GraphApiState>,
    Json(req): Json<DeliberationRequest>,
) -> Response {
    match state
        .panel_api
        .run_got_deliberation(&req.goal_id, &req.initial_hypothesis, req.branches)
        .await
    {
        Ok(top) => Json(top).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}
