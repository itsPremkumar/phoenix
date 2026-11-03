//! Axum router for `phoenix.codeintel.core` plugin.
//!
//! Exposes namespaced endpoints under `/api/plugins/phoenix.codeintel.core/v1/*`.

use axum::{
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde_json::json;

pub fn create_router() -> Router {
    Router::new()
        .route("/health", get(health_check))
        .route("/symbols/summary", get(get_symbols_summary))
}

async fn health_check() -> Response {
    Json(json!({
        "status": "healthy",
        "plugin": "phoenix.codeintel.core",
        "version": "0.1.0"
    }))
    .into_response()
}

async fn get_symbols_summary() -> Response {
    Json(json!({
        "languages": ["rust", "python", "javascript", "typescript", "go"],
        "indexed_files": 0
    }))
    .into_response()
}
