//! The lifecycle directive routes.
//!
//! A turn is evaluated once, at the top of the turn, and the evaluation is what the rest
//! of the turn acts on. These routes expose that evaluation so a caller can see what the
//! runtime will make of a turn before it runs: a turn that asks for a check dispatches a
//! verification, and a turn that merely mentions one does not.

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use phoenix_agent::lifecycle;
use serde::Deserialize;
use serde_json::json;

use crate::AppState;

/// The lifecycle routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/lifecycle/intent", post(evaluate_intent))
}

/// The body of an evaluation.
#[derive(Debug, Deserialize)]
pub struct IntentRequest {
    /// The turn's text.
    pub content: String,
}

/// Evaluate what a turn is asking for.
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
