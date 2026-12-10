use axum::{
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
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
        "version": env!("CARGO_PKG_VERSION")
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
