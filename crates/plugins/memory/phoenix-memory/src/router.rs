//! Memory Plugin API Routes.
//!
//! Provides namespaced HTTP endpoints for Phoenix Memory services:
//! `/api/plugins/phoenix.memory.core/v1/*`

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;

use crate::service::{MemoryKind, MemoryService};
use crate::types::MemoryType;

#[derive(Clone)]
pub struct MemoryApiState {
    pub service: MemoryService,
}

#[derive(Debug, Deserialize)]
pub struct RecallRequest {
    pub query: String,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub strategy: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub memory_type: Option<String>,
    #[serde(default)]
    pub about: Option<String>,
    #[serde(default)]
    pub include_uncertain: bool,
}

#[derive(Debug, Deserialize)]
pub struct RememberRequest {
    pub content: String,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub pillar: Option<String>,
    #[serde(default)]
    pub about: Option<String>,
    #[serde(default)]
    pub source_kind: Option<String>,
    #[serde(default)]
    pub confidence: Option<f64>,
}

#[derive(Debug, Deserialize)]
pub struct ForgetRequest {
    #[serde(default)]
    pub record_id: String,
}

pub fn create_router(service: MemoryService) -> Router {
    let state = Arc::new(MemoryApiState { service });

    Router::new()
        .route("/health", get(health_check))
        .route("/status", get(status_handler))
        .route("/recall", post(recall_handler))
        .route("/remember", post(remember_handler))
        .route("/forget", post(forget_handler))
        .route("/inspect/{id}", get(inspect_handler))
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
    use crate::strategies::{MemoryServiceRecaller, MemoryStrategy, RecallQuery, StrategyRecaller};

    let limit = payload.limit.unwrap_or(10);
    let scope = payload.scope.as_deref().unwrap_or("default");

    let mut strat_query = RecallQuery::new(&state.service.owner_id(), &payload.query);
    strat_query.workspace = scope.to_string();
    strat_query.limit = limit;
    strat_query.include_uncertain = payload.include_uncertain;
    if let Some(strategy_name) = payload.strategy.as_deref() {
        if let Some(strategy) = MemoryStrategy::parse(strategy_name) {
            strat_query = strategy.preset(&strat_query);
        }
    }
    if payload.category.is_some() {
        strat_query.category = payload.category.clone();
    }
    if payload.about.is_some() {
        strat_query.about = payload.about.clone();
    }
    let recaller = MemoryServiceRecaller::new(state.service.clone());
    let substrate_hits = recaller.recall(&strat_query).await.unwrap_or_default();

    match state
        .service
        .search(&payload.query, Some(scope), limit)
        .await
    {
        Ok(items) => Ok(Json(json!({
            "query": payload.query,
            "count": items.len().max(substrate_hits.len()),
            "items": items,
            "hits": substrate_hits,
        }))),
        Err(err) => Err((StatusCode::INTERNAL_SERVER_ERROR, err.to_string())),
    }
}

async fn remember_handler(
    State(state): State<Arc<MemoryApiState>>,
    Json(payload): Json<RememberRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let kind_str = payload
        .category
        .as_deref()
        .or(payload.kind.as_deref())
        .unwrap_or("semantic");
    let scope = payload.scope.as_deref().unwrap_or("default");
    let mem_type = payload
        .memory_type
        .as_deref()
        .and_then(MemoryType::parse)
        .or_else(|| crate::strategies::parse_category(kind_str))
        .unwrap_or_else(|| MemoryKind::parse(kind_str).memory_type());

    if state.service.substrate().is_some() {
        let pillar = payload
            .pillar
            .as_deref()
            .unwrap_or("experiential")
            .to_string();
        let category = crate::strategies::category_of(mem_type).to_string();
        let confidence = payload
            .confidence
            .unwrap_or(if pillar == "authoritative" { 0.9 } else { 0.7 })
            .clamp(0.0, 1.0);
        let trust = if pillar == "authoritative" { 0.9 } else { 0.5 };
        let req = crate::storage_backend::memory_substrate::RememberRequest {
            workspace: Some(scope.to_string()),
            content: payload.content.clone(),
            memory_type: Some(mem_type.as_str().to_string()),
            pillar,
            category,
            about: payload.about.clone(),
            source_kind: payload.source_kind.clone().or_else(|| Some("api".into())),
            confidence,
            trust,
            ..Default::default()
        };
        let outcome = state
            .service
            .reconcile_or_remember_substrate_record(req)
            .await
            .map_err(|err| (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()))?;
        let record_id = outcome
            .new_record_id
            .clone()
            .or(outcome.existing_record_id.clone())
            .unwrap_or_default();
        let stored = state.service.get(&record_id).await.ok().flatten();
        return Ok(Json(json!({
            "status": "stored",
            "record_id": record_id,
            "reconcile": outcome,
            "item": stored,
        })));
    }

    match state
        .service
        .remember(mem_type, scope, payload.content)
        .await
    {
        Ok(stored) => Ok(Json(json!({ "status": "stored", "item": stored }))),
        Err(err) => Err((StatusCode::INTERNAL_SERVER_ERROR, err.to_string())),
    }
}

async fn forget_handler(
    State(state): State<Arc<MemoryApiState>>,
    Json(payload): Json<ForgetRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let record_id = payload.record_id.trim();
    if record_id.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "record_id is required".into()));
    }
    match state
        .service
        .forget_substrate_or_invalidate(record_id)
        .await
    {
        Ok(forgotten) => Ok(Json(json!({
            "record_id": record_id,
            "forgotten": forgotten,
        }))),
        Err(err) => Err((StatusCode::INTERNAL_SERVER_ERROR, err.to_string())),
    }
}

async fn inspect_handler(
    State(state): State<Arc<MemoryApiState>>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    use phoenix_plugin_sdk::PhoenixTool;
    let tool = crate::memory_tools::MemoryInspectTool::new(state.service.clone());
    let output = tool.execute(&json!({ "record_id": id })).await;
    if output.is_error {
        return Err((StatusCode::NOT_FOUND, output.content));
    }
    Ok(Json(
        output
            .structured
            .unwrap_or_else(|| json!({ "summary": output.content })),
    ))
}

async fn consolidate_handler(
    State(state): State<Arc<MemoryApiState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let lifecycle_pass = if state.service.substrate().is_some() {
        crate::lifecycle_jobs::runner::run_owner_pass(
            state.service.repository(),
            &state.service.owner_id(),
            "default",
        )
        .await
        .ok()
    } else {
        None
    };
    match state.service.consolidate().await {
        Ok(count) => Ok(Json(json!({
            "status": "consolidated",
            "records_processed": count,
            "lifecycle_pass": lifecycle_pass,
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
