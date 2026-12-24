use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use phoenix_tools::repo_map::{self, MapLimits};
use serde::Deserialize;
use serde_json::json;

use phoenix_api_kernel::AppState;

pub fn router() -> Router<AppState> {
    Router::new().route("/api/repo-map", get(read_map))
}

#[derive(Debug, Deserialize)]
pub struct MapQuery {
    #[serde(default)]
    pub max_files: Option<usize>,
    #[serde(default)]
    pub top: Option<usize>,
}

async fn read_map(State(state): State<AppState>, Query(query): Query<MapQuery>) -> Response {
    let roots = state.config.security.workspace_roots.clone();
    if roots.is_empty() {
        return phoenix_api_kernel::api_error(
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
        Err(reason) => {
            return phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, reason)
        }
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
