//! Axum router for `phoenix.evolution.core` plugin.
//!
//! Exposes namespaced endpoints under `/api/plugins/phoenix.evolution.core/v1/*`.

use axum::{
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde_json::json;

pub fn create_router() -> Router {
    Router::new()
        .route("/health", get(health_check))
        .route("/generations/summary", get(get_generations_summary))
}

async fn health_check() -> Response {
    Json(json!({
        "status": "healthy",
        "plugin": "phoenix.evolution.core",
        "version": "0.1.0"
    }))
    .into_response()
}

async fn get_generations_summary() -> Response {
    Json(json!({
        "active_candidates": 0,
        "promoted_variants": 0
    }))
    .into_response()
}
