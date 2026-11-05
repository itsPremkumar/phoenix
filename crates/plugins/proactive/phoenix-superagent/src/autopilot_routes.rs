//! Autopilot HTTP routes and handlers for Phoenix Superagent.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::json;
use std::sync::Arc;

use phoenix_orchestrator::goal_engine::GoalEngine;

#[derive(Clone, Default)]
pub struct AutopilotRouteState {
    pub engine: Option<Arc<GoalEngine>>,
}

pub fn router(state: AutopilotRouteState) -> Router {
    Router::new()
        .route("/api/autopilot/status", get(autopilot_status))
        .route("/api/self/capabilities", get(self_capabilities))
        .with_state(state)
}

fn unavailable() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({"error": "the autopilot is not running; set [autonomy] enabled = true and restart"})),
    )
        .into_response()
}

pub async fn autopilot_status(State(state): State<AutopilotRouteState>) -> Response {
    let Some(engine) = state.engine.as_ref() else {
        return unavailable();
    };
    let status = engine.status().await;
    Json(json!(status)).into_response()
}

pub async fn self_capabilities(State(state): State<AutopilotRouteState>) -> Response {
    let Some(engine) = state.engine.as_ref() else {
        return unavailable();
    };
    match engine.capabilities().await {
        Ok(manifest) => Json(json!(manifest)).into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}
