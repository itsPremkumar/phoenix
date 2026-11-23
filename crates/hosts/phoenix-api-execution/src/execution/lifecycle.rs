use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use phoenix_agent::lifecycle;
use serde::Deserialize;
use serde_json::json;

use phoenix_api_kernel::AppState;

pub fn router() -> Router<AppState> {
    Router::new().route("/api/lifecycle/intent", post(evaluate_intent))
}

#[derive(Debug, Deserialize)]
pub struct IntentRequest {
    pub content: String,
}

async fn evaluate_intent(_state: State<AppState>, Json(body): Json<IntentRequest>) -> Response {
    let directive = lifecycle::evaluate(&body.content);
    Json(json!({
        "data": {
            "intent": directive.intent.as_str(),
            "dispatch_verification": directive.dispatch_verification,
            "reason": directive.reason,
            "evidence": directive.evidence,
        }
    }))
    .into_response()
}
