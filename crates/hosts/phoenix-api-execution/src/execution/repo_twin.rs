use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use phoenix_tools::repo_twin::{self, ProposedWrite, TwinLimits};
use serde::Deserialize;
use serde_json::json;

use phoenix_api_kernel::AppState;

pub fn router() -> Router<AppState> {
    Router::new().route("/api/repo-twin/preview", post(preview))
}

#[derive(Debug, Deserialize)]
pub struct PreviewRequest {
    #[serde(default)]
    pub writes: Vec<WriteBody>,
    #[serde(default)]
    pub removals: Vec<String>,
    #[serde(default)]
    pub max_files: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct WriteBody {
    pub path: String,
    pub content: String,
}

async fn preview(State(state): State<AppState>, Json(body): Json<PreviewRequest>) -> Response {
    let roots = state.config.security.workspace_roots.clone();
    let Some(root) = roots.first().cloned() else {
        return phoenix_api_kernel::api_error(
            StatusCode::CONFLICT,
            "no workspace root is configured to preview against",
        );
    };
    let mut limits = TwinLimits::default();
    if let Some(max_files) = body.max_files {
        limits.max_files = max_files.clamp(1, 20_000);
    }
    let writes: Vec<ProposedWrite> = body
        .writes
        .into_iter()
        .map(|write| ProposedWrite::new(write.path, write.content))
        .collect();
    match repo_twin::preview(&root, &writes, &body.removals, &limits) {
        Ok(report) => Json(json!({"data": report.to_json()})).into_response(),
        Err(reason) => phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, reason),
    }
}
