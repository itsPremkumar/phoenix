use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::json;
use std::sync::Arc;

use phoenix_orchestrator::goal_engine::{EngineStatus, GoalEngine};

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

/// The `/api/autopilot/status` contract. `enabled` reports whether the
/// autopilot engine runs in this process; the flattened engine status keeps
/// the same field set in both states so clients do not branch on the shape.
#[derive(Debug, serde::Serialize)]
struct AutopilotStatusPayload {
    enabled: bool,
    #[serde(flatten)]
    status: EngineStatus,
}

pub async fn autopilot_status(State(state): State<AutopilotRouteState>) -> Response {
    let Some(engine) = state.engine.as_ref() else {
        // Autonomy being disabled is a normal configuration, not a service
        // failure: answer 200 with a disabled payload so status clients can
        // render the state instead of treating it as an outage.
        return Json(AutopilotStatusPayload {
            enabled: false,
            status: EngineStatus {
                running: false,
                ticks: 0,
                last_tick_at: None,
                last_tick_note: Some(
                    "the autopilot is not running; set [autonomy] enabled = true and restart"
                        .to_owned(),
                ),
                autopilot_suppressed: false,
                stale: false,
                goals: Vec::new(),
            },
        })
        .into_response();
    };
    Json(AutopilotStatusPayload {
        enabled: true,
        status: engine.status().await,
    })
    .into_response()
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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;

    async fn body_json(response: Response) -> serde_json::Value {
        let bytes = to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap_or_default();
        serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null)
    }

    #[tokio::test]
    async fn status_without_an_engine_is_a_200_disabled_payload() {
        let response = autopilot_status(State(AutopilotRouteState::default())).await;
        assert_eq!(response.status(), StatusCode::OK);
        let payload = body_json(response).await;
        assert_eq!(payload["enabled"], json!(false));
        assert_eq!(payload["running"], json!(false));
        assert_eq!(payload["goals"], json!([]));
        assert!(payload["last_tick_note"].as_str().is_some());
    }
}
