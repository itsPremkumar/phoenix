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
        "version": env!("CARGO_PKG_VERSION")
    }))
    .into_response()
}

async fn list_companies() -> Response {
    Json(json!({
        "companies": []
    }))
    .into_response()
}
