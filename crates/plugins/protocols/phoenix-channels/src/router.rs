use axum::{
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde_json::json;

use crate::routes::health_check;

pub fn create_router() -> Router {
    Router::new()
        .route("/health", get(health_check))
        .route("/adapters", get(list_adapters))
}

async fn list_adapters() -> Response {
    Json(json!({
        "adapters": ["discord", "slack", "telegram"]
    }))
    .into_response()
}
