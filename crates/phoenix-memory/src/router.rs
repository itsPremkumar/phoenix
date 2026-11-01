//! Memory Plugin API Routes.
//!
//! Provides namespaced HTTP endpoints for Phoenix Memory services:
//! `/api/plugins/phoenix.memory.core/v1/*`

use std::sync::Arc;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::service::{MemoryKind, MemoryService};
use crate::types::MemoryType;

#[derive(Clone)]
pub struct MemoryApiState {
    pub service: MemoryService,
}

#[derive(Debug, Deserialize)]
pub struct RecallRequest {
    pub query: String,
    pub limit: Option<usize>,
    pub scope: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RememberRequest {
    pub content: String,
    pub kind: Option<String>,
    pub scope: Option<String>,
}

pub fn create_router(service: MemoryService) -> Router {
    let state = Arc::new(MemoryApiState { service });

    Router::new()
        .route("/health", get(health_check))
        .route("/status", get(status_handler))
        .route("/recall", post(recall_handler))
        .route("/remember", post(remember_handler))
        .route("/consolidate", post(consolidate_handler))
        .route("/overview", get(overview_handler))
        .with_state(state)
}

async fn health_check() -> impl IntoResponse {
    Json(json!({
        "status": "ok",
        "plugin": "phoenix.memory.core",
        "tier": "sovereign_memory"
    }))
}

async fn status_handler(State(state): State<Arc<MemoryApiState>>) -> impl IntoResponse {
    let counts = state.service.overview("default").await.unwrap_or_default();
    Json(json!({
        "status": "active",
        "plugin_id": "phoenix.memory.core",
        "breakdown": counts.into_iter().map(|(t, c)| (format!("{t:?}"), c)).collect::<std::collections::HashMap<_, _>>()
    }))
}

async fn recall_handler(
    State(state): State<Arc<MemoryApiState>>,
    Json(payload): Json<RecallRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let limit = payload.limit.unwrap_or(10);
    let scope = payload.scope.as_deref().unwrap_or("default");
    
    match state.service.search(&payload.query, Some(scope), limit).await {
        Ok(items) => Ok(Json(json!({
            "query": payload.query,
            "count": items.len(),
            "items": items
        }))),
        Err(err) => Err((StatusCode::INTERNAL_SERVER_ERROR, err.to_string())),
    }
}

async fn remember_handler(
    State(state): State<Arc<MemoryApiState>>,
    Json(payload): Json<RememberRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let kind_str = payload.kind.as_deref().unwrap_or("semantic");
    let scope = payload.scope.as_deref().unwrap_or("default");
    let mem_type = MemoryKind::parse(kind_str).memory_type();

    match state.service.remember(mem_type, scope, payload.content).await {
        Ok(stored) => Ok(Json(json!({ "status": "stored", "item": stored }))),
        Err(err) => Err((StatusCode::INTERNAL_SERVER_ERROR, err.to_string())),
    }
}

async fn consolidate_handler(
    State(state): State<Arc<MemoryApiState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    match state.service.consolidate().await {
        Ok(count) => Ok(Json(json!({
            "status": "consolidated",
            "records_processed": count,
            "timestamp": chrono::Utc::now().to_rfc3339()
        }))),
        Err(err) => Err((StatusCode::INTERNAL_SERVER_ERROR, err.to_string())),
    }
}

async fn overview_handler(
    State(state): State<Arc<MemoryApiState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    match state.service.overview("default").await {
        Ok(counts) => Ok(Json(json!({
            "scope": "default",
            "counts": counts
        }))),
        Err(err) => Err((StatusCode::INTERNAL_SERVER_ERROR, err.to_string())),
    }
}
