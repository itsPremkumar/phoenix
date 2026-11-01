//! Channel HTTP route definitions and handlers for Phoenix Channels.

use std::sync::Arc;
use tokio::sync::RwLock;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::json;

use crate::manager::ChannelManager;

#[derive(Clone)]
pub struct ChannelRouteState {
    pub manager: Arc<RwLock<ChannelManager>>,
}

pub fn router(state: ChannelRouteState) -> Router {
    Router::new()
        .route("/health", get(health_check))
        .route("/adapters", get(list_adapters))
        .route("/channels", get(list_channels))
        .route("/channels/{channel_id}/health", get(channel_health))
        .with_state(state)
}

pub async fn health_check() -> Response {
    Json(json!({
        "status": "healthy",
        "plugin": "phoenix.channels.core",
        "version": "0.1.0"
    }))
    .into_response()
}

pub async fn list_adapters() -> Response {
    Json(json!({
        "adapters": ["discord", "slack", "telegram", "webhook"]
    }))
    .into_response()
}

pub async fn list_channels(State(state): State<ChannelRouteState>) -> Response {
    let manager = state.manager.read().await;
    let health = manager.health().await;
    let mut rows = Vec::new();
    for (id, status) in health {
        let config = manager.config(&id);
        rows.push(json!({
            "id": id,
            "state": status.as_str(),
            "enabled": config.map(|config| config.enabled).unwrap_or(false),
            "respond_to": config.and_then(|config| config.respond_to.clone()),
            "allowed_users": config.map(|config| config.allowed_users.len()).unwrap_or(0),
        }));
    }
    Json(json!({"channels": rows, "count": rows.len()})).into_response()
}

pub async fn channel_health(
    State(state): State<ChannelRouteState>,
    Path(channel_id): Path<String>,
) -> Response {
    let manager = state.manager.read().await;
    match manager.adapter(&channel_id) {
        Some(adapter) => {
            let health = adapter.health().await;
            Json(json!({"id": channel_id, "state": health.as_str()})).into_response()
        }
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "no such channel"})),
        )
            .into_response(),
    }
}
