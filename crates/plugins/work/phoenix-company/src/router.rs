//! Axum router for `phoenix.company.core` plugin.
//!
//! Exposes namespaced endpoints under `/api/plugins/phoenix.company.core/v1/*`.

use axum::{
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde_json::json;

pub fn create_router() -> Router {
    Router::new()
        .route("/health", get(health_check))
        .route("/companies", get(list_companies))
}

async fn health_check() -> Response {
    Json(json!({
        "status": "healthy",
        "plugin": "phoenix.company.core",
        "version": "0.1.0"
    }))
    .into_response()
}

async fn list_companies() -> Response {
    Json(json!({
        "companies": []
    }))
    .into_response()
}
