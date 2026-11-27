use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use phoenix_api_kernel::AppState;

/// The composition currently has no typed harness repository: the storage
/// facade returns empty vectors / `None` for these reads, which made the UI
/// claim "no data" when the truth is "not implemented". Writes already return
/// `Unavailable`. Report that honestly until a typed repository is injected.
fn unimplemented_response(operation: &str) -> Response {
    (
        StatusCode::NOT_IMPLEMENTED,
        Json(json!({
            "error": format!("{operation} is not implemented: no typed harness repository is wired"),
            "unimplemented": true,
        })),
    )
        .into_response()
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/harness/config", get(get_config))
        .route("/api/harness/runs", get(list_runs))
        .route("/api/harness/runs/{run_id}", get(get_run))
        .route(
            "/api/harness/runs/{run_id}/selections",
            get(list_selections),
        )
        .route("/api/harness/lessons", get(list_lessons))
}

#[derive(Debug, Default, Deserialize)]
pub struct RunQuery {
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Default, Deserialize)]
pub struct LessonQuery {
    #[serde(default)]
    pub domain: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
}

async fn get_config(State(state): State<AppState>) -> Response {
    Json(json!({
        "harness": state.config.harness,
        "surfaces": ["phoenix", "opencode", "codex"],
        "budget": {
            "rollouts_per_mode": "4k",
            "sessions_per_mode": "3k",
        },
    }))
    .into_response()
}

async fn list_runs(State(_state): State<AppState>, Query(_query): Query<RunQuery>) -> Response {
    unimplemented_response("listing harness runs")
}

async fn get_run(State(_state): State<AppState>, Path(_run_id): Path<String>) -> Response {
    unimplemented_response("reading a harness run")
}

async fn list_selections(State(_state): State<AppState>, Path(_run_id): Path<String>) -> Response {
    unimplemented_response("listing harness selections")
}

async fn list_lessons(State(_state): State<AppState>, Query(_query): Query<LessonQuery>) -> Response {
    unimplemented_response("listing harness lessons")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn harness_read_surfaces_explicit_unimplemented_instead_of_fake_empty_data() {
        let response = unimplemented_response("listing harness runs");
        assert_eq!(response.status(), StatusCode::NOT_IMPLEMENTED);
    }
}
