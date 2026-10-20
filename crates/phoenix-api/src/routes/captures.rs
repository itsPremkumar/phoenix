//! The capture routes: the read-only view of the recorded provider traffic.
//!
//! The capture is a diagnostic surface. It answers "what did Phoenix actually send?" when a
//! provider behaves unexpectedly. Everything it holds is redacted, and the coverage report
//! says which transport seams are recorded, so an operator who finds nothing can tell that
//! the seam is not captured rather than guess.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get};
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::AppState;

/// The capture routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/captures", get(list).delete(clear))
        .route("/api/captures/coverage", get(coverage))
        .route("/api/captures/{id}", get(show))
}

/// The recorded exchanges, newest first.
async fn list(State(state): State<AppState>) -> Response {
    let Some(sink) = state.capture.as_ref() else {
        return Json(json!({
            "enabled": false,
            "data": [],
            "note": "the provider capture is off; set [observability] capture_provider_traffic = true to record it",
        }))
        .into_response();
    };
    let events = sink.events();
    let data = events
        .iter()
        .map(|event| {
            json!({
                "id": event.id,
                "at": event.at,
                "provider": event.provider,
                "seam": event.seam,
                "method": event.method,
                "url": event.url,
                "status": event.status,
                "duration_ms": event.duration_ms,
                "error": event.error,
            })
        })
        .collect::<Vec<_>>();
    Json(json!({"enabled": true, "data": data})).into_response()
}

/// One recorded exchange.
async fn show(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    let Some(sink) = state.capture.as_ref() else {
        return api_error(StatusCode::NOT_FOUND, "the provider capture is off");
    };
    match sink.event(&id) {
        Some(event) => Json(serde_json::to_value(&event).unwrap_or(Value::Null)).into_response(),
        None => api_error(StatusCode::NOT_FOUND, "capture not found"),
    }
}

/// Forget every recorded exchange.
async fn clear(State(state): State<AppState>) -> Response {
    let Some(sink) = state.capture.as_ref() else {
        return Json(json!({"cleared": 0})).into_response();
    };
    let cleared = sink.clear();
    Json(json!({"cleared": cleared})).into_response()
}

/// How well the capture covers the transport seams.
async fn coverage(State(state): State<AppState>) -> Response {
    let report = match state.capture.as_ref() {
        Some(sink) => sink.coverage(),
        None => phoenix_models::coverage_report(),
    };
    Json(serde_json::to_value(&report).unwrap_or(Value::Null)).into_response()
}

fn api_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error": message}))).into_response()
}
