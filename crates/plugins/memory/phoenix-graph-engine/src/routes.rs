//! Graph HTTP route definitions and handlers for Phoenix Graph Engine.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

use crate::{GraphEngine, GraphIngest, GraphQuery, GraphScope, SearchMode};
use phoenix_security::identity::Principal;

#[derive(Clone)]
pub struct GraphRouteState {
    pub engine: Option<Arc<GraphEngine>>,
}

/// The graph-engineering routes.
pub fn router(state: GraphRouteState) -> Router {
    Router::new()
        .route("/api/graph/health", get(health))
        .route("/api/graph/stats", get(stats))
        .route("/api/graph/ingest", post(ingest))
        .route("/api/graph/query", post(query))
        .route("/api/graph/analyze", post(analyze))
        .route("/api/graph/entities", get(list_entities))
        .route("/api/graph/entities/{entity_id}", get(entity_detail))
        .route("/api/graph/communities", get(list_communities))
        .with_state(state)
}

fn unavailable() -> Response {
    api_error(
        StatusCode::NOT_IMPLEMENTED,
        "the graph engine is not enabled; configure `[graph] enabled = true`",
    )
}

pub fn api_error(status: StatusCode, message: impl std::fmt::Display) -> Response {
    (status, Json(json!({ "error": message.to_string() }))).into_response()
}

pub fn scope_of(principal: &Principal, workspace: Option<&str>) -> GraphScope {
    GraphScope {
        owner_id: principal.id.to_string(),
        workspace: workspace.unwrap_or("default").to_string(),
    }
}

pub fn error_response(error: phoenix_core::PhoenixError) -> Response {
    match &error {
        phoenix_core::PhoenixError::Invalid(_) | phoenix_core::PhoenixError::Config(_) => {
            api_error(StatusCode::BAD_REQUEST, error.to_string())
        }
        phoenix_core::PhoenixError::NotFound { .. } => {
            api_error(StatusCode::NOT_FOUND, error.to_string())
        }
        phoenix_core::PhoenixError::Unavailable(_) => {
            api_error(StatusCode::SERVICE_UNAVAILABLE, error.to_string())
        }
        _ => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
}

/// The body of an ingest request.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IngestRequest {
    pub text: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub source_kind: Option<String>,
    #[serde(default)]
    pub source_ref: Option<String>,
    #[serde(default)]
    pub workspace: Option<String>,
}

/// The body of a query request.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueryRequest {
    pub query: String,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub top_k: Option<usize>,
    #[serde(default)]
    pub level: Option<i64>,
    #[serde(default)]
    pub include_expired: Option<bool>,
    #[serde(default)]
    pub workspace: Option<String>,
}

/// The query string of the listing routes.
#[derive(Debug, Default, Deserialize)]
pub struct ListQuery {
    #[serde(default)]
    pub q: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub level: Option<i64>,
    #[serde(default)]
    pub workspace: Option<String>,
}

pub fn mode_of(raw: Option<&str>) -> Result<SearchMode, Response> {
    match raw.unwrap_or("local") {
        "local" => Ok(SearchMode::Local),
        "global" => Ok(SearchMode::Global),
        "drift" => Ok(SearchMode::Drift),
        "ppr" => Ok(SearchMode::Ppr),
        other => Err(api_error(
            StatusCode::BAD_REQUEST,
            format!("unknown graph query mode `{other}`; use local, global, drift or ppr"),
        )),
    }
}

/// Liveness of the graph engine and its datastore.
pub async fn health(State(state): State<GraphRouteState>) -> Response {
    let Some(engine) = state.engine.as_ref() else {
        return unavailable();
    };
    match engine.repository().health().await {
        Ok(()) => Json(json!({"data": {"status": "ok"}})).into_response(),
        Err(error) => api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("the graph datastore is not answering: {error}"),
        ),
    }
}

/// Scope-wide statistics.
pub async fn stats(
    State(state): State<GraphRouteState>,
    Query(query): Query<ListQuery>,
) -> Response {
    let Some(engine) = state.engine.as_ref() else {
        return unavailable();
    };
    let scope = GraphScope {
        owner_id: "default".to_string(),
        workspace: query.workspace.unwrap_or_else(|| "default".to_string()),
    };
    match engine.stats(&scope).await {
        Ok(report) => Json(json!({"data": report})).into_response(),
        Err(error) => error_response(error),
    }
}

/// Ingest one document.
pub async fn ingest(
    State(state): State<GraphRouteState>,
    Json(request): Json<IngestRequest>,
) -> Response {
    let Some(engine) = state.engine.as_ref() else {
        return unavailable();
    };
    let scope = GraphScope {
        owner_id: "default".to_string(),
        workspace: request.workspace.unwrap_or_else(|| "default".to_string()),
    };
    let input = GraphIngest {
        text: request.text,
        title: request
            .title
            .unwrap_or_else(|| "Untitled document".to_string()),
        source_kind: request.source_kind.unwrap_or_else(|| "text".to_string()),
        source_ref: request.source_ref,
    };
    match engine.ingest(&scope, input).await {
        Ok(report) => Json(json!({"data": report})).into_response(),
        Err(error) => error_response(error),
    }
}

/// Query the graph in one of the four retrieval modes.
pub async fn query(
    State(state): State<GraphRouteState>,
    Json(request): Json<QueryRequest>,
) -> Response {
    let Some(engine) = state.engine.as_ref() else {
        return unavailable();
    };
    let mode = match mode_of(request.mode.as_deref()) {
        Ok(mode) => mode,
        Err(response) => return response,
    };
    let scope = GraphScope {
        owner_id: "default".to_string(),
        workspace: request.workspace.unwrap_or_else(|| "default".to_string()),
    };
    let query = GraphQuery {
        query: request.query,
        mode,
        top_k: request.top_k.unwrap_or(engine.config().top_k).clamp(1, 64),
        pool: engine.config().pool,
        level: request.level,
        include_expired: request.include_expired.unwrap_or(false),
    };
    match engine.query(&scope, query).await {
        Ok(bundle) => Json(json!({"data": bundle})).into_response(),
        Err(error) => error_response(error),
    }
}

/// Recompute degrees, PageRank, communities and reports.
pub async fn analyze(
    State(state): State<GraphRouteState>,
    Json(request): Json<AnalyzeRequest>,
) -> Response {
    let Some(engine) = state.engine.as_ref() else {
        return unavailable();
    };
    let scope = GraphScope {
        owner_id: "default".to_string(),
        workspace: request.workspace.unwrap_or_else(|| "default".to_string()),
    };
    match engine.analyze(&scope).await {
        Ok(report) => Json(json!({"data": report})).into_response(),
        Err(error) => error_response(error),
    }
}

/// The body of an analyze request.
#[derive(Debug, Default, Deserialize)]
pub struct AnalyzeRequest {
    #[serde(default)]
    pub workspace: Option<String>,
}

/// Search or list entities.
pub async fn list_entities(
    State(state): State<GraphRouteState>,
    Query(query): Query<ListQuery>,
) -> Response {
    let Some(engine) = state.engine.as_ref() else {
        return unavailable();
    };
    let scope = GraphScope {
        owner_id: "default".to_string(),
        workspace: query.workspace.unwrap_or_else(|| "default".to_string()),
    };
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let text = query.q.as_deref().filter(|s| !s.trim().is_empty());
    match engine.search_entities(&scope, text, limit).await {
        Ok(entities) => Json(json!({"data": entities})).into_response(),
        Err(error) => error_response(error),
    }
}

/// Read one entity with its outgoing and incoming relations.
pub async fn entity_detail(
    State(state): State<GraphRouteState>,
    Path(entity_id): Path<String>,
    Query(query): Query<ListQuery>,
) -> Response {
    let Some(engine) = state.engine.as_ref() else {
        return unavailable();
    };
    let scope = GraphScope {
        owner_id: "default".to_string(),
        workspace: query.workspace.unwrap_or_else(|| "default".to_string()),
    };
    match engine.entity_detail(&scope, &entity_id).await {
        Ok(Some(detail)) => Json(json!({"data": detail})).into_response(),
        Ok(None) => api_error(
            StatusCode::NOT_FOUND,
            format!("no entity `{entity_id}` in scope"),
        ),
        Err(error) => error_response(error),
    }
}

/// List community reports hierarchically.
pub async fn list_communities(
    State(state): State<GraphRouteState>,
    Query(query): Query<ListQuery>,
) -> Response {
    let Some(engine) = state.engine.as_ref() else {
        return unavailable();
    };
    let scope = GraphScope {
        owner_id: "default".to_string(),
        workspace: query.workspace.unwrap_or_else(|| "default".to_string()),
    };
    let level = query.level.unwrap_or(0);
    match engine.communities(&scope, level).await {
        Ok(communities) => Json(json!({"data": communities})).into_response(),
        Err(error) => error_response(error),
    }
}
