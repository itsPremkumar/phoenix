use axum::{
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde_json::json;

pub fn create_router() -> Router {
    Router::new()
        .route("/health", get(health_check))
        .route("/adapters", get(list_adapters))
}

async fn health_check() -> Response {
    Json(json!({
        "status": "healthy",
        "plugin": "phoenix.channels.core",
        "version": env!("CARGO_PKG_VERSION")
    }))
    .into_response()
}

async fn list_adapters() -> Response {
    Json(json!({
        "adapters": ["discord", "slack", "telegram"]
    }))
    .into_response()
}
