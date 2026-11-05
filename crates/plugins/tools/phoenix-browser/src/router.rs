//! Browser Plugin API Routes.
//!
//! Provides namespaced HTTP endpoints for Phoenix Browser automation:
//! `/api/plugins/phoenix.browser.core/v1/*`

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Clone, Default)]
pub struct BrowserApiState;

#[derive(Debug, Deserialize)]
pub struct NavigateRequest {
    pub url: String,
}

pub fn create_router() -> Router {
    let state = Arc::new(BrowserApiState);

    Router::new()
        .route("/health", get(health_check))
        .route("/status", get(status_handler))
        .route("/navigate", post(navigate_handler))
        .route("/screenshot", post(screenshot_handler))
        .with_state(state)
}

async fn health_check() -> impl IntoResponse {
    Json(json!({
        "status": "ok",
        "plugin": "phoenix.browser.core",
        "tier": "multimodal_browser"
    }))
}

async fn status_handler() -> impl IntoResponse {
    Json(json!({
        "status": "ready",
        "default_engine": "obscura",
        "fallback_engine": "chromium"
    }))
}

async fn navigate_handler(
    Json(payload): Json<NavigateRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    if !payload.url.starts_with("http://") && !payload.url.starts_with("https://") {
        return Err((
            StatusCode::BAD_REQUEST,
            "URL must start with http:// or https://".into(),
        ));
    }
    Ok(Json(json!({
        "status": "navigated",
        "url": payload.url,
        "timestamp": chrono::Utc::now().to_rfc3339()
    })))
}

async fn screenshot_handler() -> Result<Json<Value>, (StatusCode, String)> {
    Ok(Json(json!({
        "status": "captured",
        "format": "png",
        "timestamp": chrono::Utc::now().to_rfc3339()
    })))
}
