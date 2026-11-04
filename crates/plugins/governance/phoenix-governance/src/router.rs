//! Axum router for the `phoenix.governance.core` plugin.
//!
//! Exposes namespaced endpoints under `/api/plugins/phoenix.governance.core/v1/*`.

use axum::{
    extract::State,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use crate::estop::EstopController;
use crate::repair::RepairDiagnostician;

#[derive(Clone)]
pub struct GovernanceApiState {
    pub estop: Arc<EstopController>,
}

#[derive(Deserialize)]
pub struct EngageEstopRequest {
    pub operator_id: Option<String>,
    pub reason: Option<String>,
}

#[derive(Deserialize)]
pub struct ReleaseEstopRequest {
    pub operator_id: Option<String>,
}

#[derive(Deserialize)]
pub struct DiagnoseRequest {
    pub error_message: String,
}

pub fn create_router(estop: Arc<EstopController>) -> Router {
    let state = GovernanceApiState { estop };

    Router::new()
        .route("/health", get(health_check))
        .route("/estop/status", get(get_estop_status))
        .route("/estop/engage", post(engage_estop))
        .route("/estop/release", post(release_estop))
        .route("/repair/diagnose", post(diagnose_failure))
        .with_state(state)
}

async fn health_check() -> Response {
    Json(json!({
        "status": "healthy",
        "plugin": "phoenix.governance.core",
        "version": "0.1.0"
    }))
    .into_response()
}

async fn get_estop_status(State(state): State<GovernanceApiState>) -> Response {
    Json(json!(state.estop.status())).into_response()
}

async fn engage_estop(
    State(state): State<GovernanceApiState>,
    Json(req): Json<EngageEstopRequest>,
) -> Response {
    let updated = state.estop.engage(req.operator_id, req.reason);
    tracing::warn!(?updated, "Emergency stop engaged via governance plugin");
    Json(json!(updated)).into_response()
}

async fn release_estop(
    State(state): State<GovernanceApiState>,
    Json(req): Json<ReleaseEstopRequest>,
) -> Response {
    let updated = state.estop.release(req.operator_id);
    tracing::info!(?updated, "Emergency stop released via governance plugin");
    Json(json!(updated)).into_response()
}

async fn diagnose_failure(Json(req): Json<DiagnoseRequest>) -> Response {
    let report = RepairDiagnostician::diagnose(&req.error_message);
    Json(json!(report)).into_response()
}
