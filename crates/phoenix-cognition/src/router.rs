//! Axum router for the `phoenix.memory.cognition` plugin.
//!
//! Exposes namespaced endpoints under `/api/plugins/phoenix.memory.cognition/v1/*`.

use axum::{
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde_json::json;

pub fn create_router() -> Router {
    Router::new()
        .route("/health", get(health_check))
        .route("/graph/summary", get(graph_summary))
        .route("/memory/status", get(memory_status))
}

async fn health_check() -> Response {
    Json(json!({
        "status": "healthy",
        "plugin": "phoenix.memory.cognition",
        "version": "0.1.0"
    }))
    .into_response()
}

async fn graph_summary() -> Response {
    Json(json!({
        "entity_nodes": 0,
        "relation_edges": 0,
        "communities": 0
    }))
    .into_response()
}

async fn memory_status() -> Response {
    Json(json!({
        "status": "ready",
        "hippocampal_ppr": "enabled",
        "reflection_tree": "active",
        "forgetting_curve": "ebbinghaus"
    }))
    .into_response()
}
