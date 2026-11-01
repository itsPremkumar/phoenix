//! The graph-engineering surface over HTTP.
//!
//! Fully delegated to `phoenix_graph_engine::routes`. The graph engine crate
//! owns all business logic, queries, and algorithm dispatches.

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_graph_engine::routes::{
    self as engine_routes, AnalyzeRequest, GraphRouteState, IngestRequest, ListQuery, QueryRequest,
};

use crate::AppState;

fn to_engine_state(state: &AppState) -> GraphRouteState {
    GraphRouteState {
        engine: state.graph.clone(),
    }
}

/// The graph-engineering routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/graph/health",
            get(|State(s): State<AppState>| async move {
                engine_routes::health(State(to_engine_state(&s))).await
            }),
        )
        .route(
            "/api/graph/stats",
            get(
                |State(s): State<AppState>, q: Query<ListQuery>| async move {
                    engine_routes::stats(State(to_engine_state(&s)), q).await
                },
            ),
        )
        .route(
            "/api/graph/ingest",
            post(
                |State(s): State<AppState>, req: Json<IngestRequest>| async move {
                    engine_routes::ingest(State(to_engine_state(&s)), req).await
                },
            ),
        )
        .route(
            "/api/graph/query",
            post(
                |State(s): State<AppState>, req: Json<QueryRequest>| async move {
                    engine_routes::query(State(to_engine_state(&s)), req).await
                },
            ),
        )
        .route(
            "/api/graph/analyze",
            post(
                |State(s): State<AppState>, req: Json<AnalyzeRequest>| async move {
                    engine_routes::analyze(State(to_engine_state(&s)), req).await
                },
            ),
        )
        .route(
            "/api/graph/entities",
            get(
                |State(s): State<AppState>, q: Query<ListQuery>| async move {
                    engine_routes::list_entities(State(to_engine_state(&s)), q).await
                },
            ),
        )
        .route(
            "/api/graph/entities/{entity_id}",
            get(
                |State(s): State<AppState>, p: Path<String>, q: Query<ListQuery>| async move {
                    engine_routes::entity_detail(State(to_engine_state(&s)), p, q).await
                },
            ),
        )
        .route(
            "/api/graph/communities",
            get(
                |State(s): State<AppState>, q: Query<ListQuery>| async move {
                    engine_routes::list_communities(State(to_engine_state(&s)), q).await
                },
            ),
        )
}
