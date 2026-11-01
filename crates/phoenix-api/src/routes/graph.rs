//! The graph-engineering surface over HTTP.
//!
//! These routes expose the Phoenix Graph Engine: ingest documents, run
//! analysis, query the graph in four retrieval modes, and read the entities,
//! communities and statistics. The design brief is `GRAPH_ENGINEERING.md`.
//!
//! When the engine is not enabled every route answers `501`, the same rule
//! the stateful-agent layer follows: a surface that is not implemented reads
//! as unavailable rather than as empty.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use phoenix_graph_engine::{GraphIngest, GraphQuery, GraphScope, SearchMode};

use crate::AppState;

/// The graph-engineering routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/graph/health", get(health))
        .route("/api/graph/stats", get(stats))
        .route("/api/graph/ingest", post(ingest))
        .route("/api/graph/query", post(query))
        .route("/api/graph/analyze", post(analyze))
        .route("/api/graph/entities", get(list_entities))
        .route("/api/graph/entities/{entity_id}", get(entity_detail))
        .route("/api/graph/communities", get(list_communities))
}

fn unavailable() -> Response {
    crate::api_error(
        StatusCode::NOT_IMPLEMENTED,
        "the graph engine is not enabled; configure `[graph] enabled = true`",
    )
}

fn scope_of(principal: &crate::Principal, workspace: Option<&str>) -> GraphScope {
    GraphScope {
        owner_id: principal.id.to_string(),
        workspace: workspace.unwrap_or("default").to_string(),
    }
}

fn error_response(error: phoenix_core::PhoenixError) -> Response {
    match &error {
        phoenix_core::PhoenixError::Invalid(_) | phoenix_core::PhoenixError::Config(_) => {
            crate::api_error(StatusCode::BAD_REQUEST, &error.to_string())
        }
        phoenix_core::PhoenixError::NotFound { .. } => {
            crate::api_error(StatusCode::NOT_FOUND, &error.to_string())
        }
        phoenix_core::PhoenixError::Unavailable(_) => {
            crate::api_error(StatusCode::SERVICE_UNAVAILABLE, &error.to_string())
        }
        _ => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// The body of an ingest request.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IngestRequest {
    /// The document text.
    pub text: String,
    /// A human-facing title.
    #[serde(default)]
    pub title: Option<String>,
    /// Where the document came from.
    #[serde(default)]
    pub source_kind: Option<String>,
    /// A stable reference to the source.
    #[serde(default)]
    pub source_ref: Option<String>,
    /// The workspace to build the graph in.
    #[serde(default)]
    pub workspace: Option<String>,
}

/// The body of a query request.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueryRequest {
    /// The question.
    pub query: String,
    /// `local`, `global`, `drift` or `ppr`.
    #[serde(default)]
    pub mode: Option<String>,
    /// How many entities/communities to return.
    #[serde(default)]
    pub top_k: Option<usize>,
    /// The community level global/drift operate on.
    #[serde(default)]
    pub level: Option<i64>,
    /// Whether expired (contradicted) facts may appear.
    #[serde(default)]
    pub include_expired: Option<bool>,
    /// The workspace to search.
    #[serde(default)]
    pub workspace: Option<String>,
}

/// The query string of the listing routes.
#[derive(Debug, Default, Deserialize)]
pub struct ListQuery {
    /// Free-text entity search.
    #[serde(default)]
    pub q: Option<String>,
    /// The most entries to return.
    #[serde(default)]
    pub limit: Option<usize>,
    /// The community level.
    #[serde(default)]
    pub level: Option<i64>,
    /// The workspace.
    #[serde(default)]
    pub workspace: Option<String>,
}

fn mode_of(raw: Option<&str>) -> Result<SearchMode, Response> {
    match raw.unwrap_or("local") {
        "local" => Ok(SearchMode::Local),
        "global" => Ok(SearchMode::Global),
        "drift" => Ok(SearchMode::Drift),
        "ppr" => Ok(SearchMode::Ppr),
        other => Err(crate::api_error(
            StatusCode::BAD_REQUEST,
            format!("unknown graph query mode `{other}`; use local, global, drift or ppr"),
        )),
    }
}

/// Liveness of the graph engine and its datastore.
async fn health(State(state): State<AppState>) -> Response {
    let Some(engine) = state.graph.as_ref() else {
        return unavailable();
    };
    match engine.repository().health().await {
        Ok(()) => Json(json!({"data": {"status": "ok"}})).into_response(),
        Err(error) => crate::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("the graph datastore is not answering: {error}"),
        ),
    }
}

/// Scope-wide statistics.
async fn stats(
    State(state): State<AppState>,
    principal: crate::Principal,
    Query(query): Query<ListQuery>,
) -> Response {
    let Some(engine) = state.graph.as_ref() else {
        return unavailable();
    };
    let scope = scope_of(&principal, query.workspace.as_deref());
    match engine.stats(&scope).await {
        Ok(report) => Json(json!({"data": report})).into_response(),
        Err(error) => error_response(error),
    }
}

/// Ingest one document.
async fn ingest(
    State(state): State<AppState>,
    principal: crate::Principal,
    Json(request): Json<IngestRequest>,
) -> Response {
    let Some(engine) = state.graph.as_ref() else {
        return unavailable();
    };
    let scope = scope_of(&principal, request.workspace.as_deref());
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
async fn query(
    State(state): State<AppState>,
    principal: crate::Principal,
    Json(request): Json<QueryRequest>,
) -> Response {
    let Some(engine) = state.graph.as_ref() else {
        return unavailable();
    };
    let mode = match mode_of(request.mode.as_deref()) {
        Ok(mode) => mode,
        Err(response) => return response,
    };
    let scope = scope_of(&principal, request.workspace.as_deref());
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
async fn analyze(
    State(state): State<AppState>,
    principal: crate::Principal,
    Json(request): Json<AnalyzeRequest>,
) -> Response {
    let Some(engine) = state.graph.as_ref() else {
        return unavailable();
    };
    let scope = scope_of(&principal, request.workspace.as_deref());
    match engine.analyze(&scope).await {
        Ok(report) => Json(json!({"data": report})).into_response(),
        Err(error) => error_response(error),
    }
}

/// The body of an analyze request.
#[derive(Debug, Default, Deserialize)]
pub struct AnalyzeRequest {
    /// The workspace to analyze.
    #[serde(default)]
    pub workspace: Option<String>,
}

/// Search or list entities.
async fn list_entities(
    State(state): State<AppState>,
    principal: crate::Principal,
    Query(query): Query<ListQuery>,
) -> Response {
    let Some(engine) = state.graph.as_ref() else {
        return unavailable();
    };
    let scope = scope_of(&principal, query.workspace.as_deref());
    let limit = query.limit.unwrap_or(20).clamp(1, 200);
    match engine
        .search_entities(&scope, query.q.as_deref(), limit)
        .await
    {
        Ok(hits) => Json(json!({"data": hits})).into_response(),
        Err(error) => error_response(error),
    }
}

/// One entity's neighbourhood, relations, claims and timeline.
async fn entity_detail(
    State(state): State<AppState>,
    principal: crate::Principal,
    Path(entity_id): Path<String>,
    Query(query): Query<ListQuery>,
) -> Response {
    let Some(engine) = state.graph.as_ref() else {
        return unavailable();
    };
    let scope = scope_of(&principal, query.workspace.as_deref());
    match engine.entity_detail(&scope, &entity_id).await {
        Ok(Some(detail)) => Json(json!({"data": detail})).into_response(),
        Ok(None) => crate::api_error(
            StatusCode::NOT_FOUND,
            format!("no graph entity `{entity_id}` in this workspace"),
        ),
        Err(error) => error_response(error),
    }
}

/// The community hierarchy at one level.
async fn list_communities(
    State(state): State<AppState>,
    principal: crate::Principal,
    Query(query): Query<ListQuery>,
) -> Response {
    let Some(engine) = state.graph.as_ref() else {
        return unavailable();
    };
    let scope = scope_of(&principal, query.workspace.as_deref());
    let level = query.level.unwrap_or(0);
    match engine.communities(&scope, level).await {
        Ok(hits) => Json(json!({"data": hits})).into_response(),
        Err(error) => error_response(error),
    }
}
