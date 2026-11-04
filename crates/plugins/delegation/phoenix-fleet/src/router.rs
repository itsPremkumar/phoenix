//! Axum router for `phoenix.fleet.core` plugin.
//!
//! Exposes namespaced endpoints under `/api/plugins/phoenix.fleet.core/v1/*`.

use axum::{
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};

pub fn create_router() -> Router {
    Router::new()
        .route("/health", get(health_check))
        .route("/batches/summary", get(get_batches_summary))
}

async fn health_check() -> Response {
    Json(json!({
        "status": "healthy",
        "plugin": "phoenix.fleet.core",
        "version": "0.1.0"
    }))
    .into_response()
}

async fn get_batches_summary() -> Response {
    Json(json!({
        "active_batches": 0,
        "completed_batches": 0
    }))
    .into_response()
}
