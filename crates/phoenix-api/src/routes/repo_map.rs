//! The repository map route.
//!
//! The map is the shape of the codebase: what depends on what, which modules everything
//! leans on, and which groups of files depend on each other in a circle.

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use phoenix_tools::repo_map::{self, MapLimits};
use serde::Deserialize;
use serde_json::json;

use crate::AppState;

/// The repository map routes.
pub fn router() -> Router<AppState> {
    Router::new().route("/api/repo-map", get(read_map))
}

/// The query for the map.
#[derive(Debug, Deserialize)]
pub struct MapQuery {
    /// The maximum number of files the walk reads.
    #[serde(default)]
    pub max_files: Option<usize>,
    /// How many of the most-depended-on files are reported.
    #[serde(default)]
    pub top: Option<usize>,
}

/// The dependency map of the workspace.
async fn read_map(State(state): State<AppState>, Query(query): Query<MapQuery>) -> Response {
    let roots = state.config.security.workspace_roots.clone();
    if roots.is_empty() {
        return crate::api_error(
            StatusCode::CONFLICT,
            "no workspace root is configured to map",
        );
    }
    let root = roots[0].clone();
    let mut limits = MapLimits::default();
    if let Some(max_files) = query.max_files {
        limits.max_files = max_files.clamp(1, 20_000);
    }
    let map = match repo_map::build(&root, &roots, &limits) {
        Ok(map) => map,
        Err(reason) => return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, reason),
    };
    let top = query.top.unwrap_or(10).clamp(0, 100);
    Json(json!({
        "data": {
            "map": map.to_json(),
            "most_depended_on": map
                .most_depended_on(top)
                .into_iter()
                .map(|(path, count)| json!({"path": path, "dependents": count}))
                .collect::<Vec<_>>(),
        }
    }))
    .into_response()
}
