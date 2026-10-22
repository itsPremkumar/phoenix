//! The repository twin route.
//!
//! The twin is a shadow copy of the working tree: the proposed changes are applied to
//! the copy, the difference is reported, and the working tree is never written. The
//! report says so explicitly, so a reader does not have to take it on trust.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use phoenix_tools::repo_twin::{self, ProposedWrite, TwinLimits};
use serde::Deserialize;
use serde_json::json;

use crate::AppState;

/// The repository twin routes.
pub fn router() -> Router<AppState> {
    Router::new().route("/api/repo-twin/preview", post(preview))
}

/// The body of a preview.
#[derive(Debug, Deserialize)]
pub struct PreviewRequest {
    /// The files that would be written.
    #[serde(default)]
    pub writes: Vec<WriteBody>,
    /// The files that would be removed.
    #[serde(default)]
    pub removals: Vec<String>,
    /// The maximum number of files the shadow copies.
    #[serde(default)]
    pub max_files: Option<usize>,
}

/// One proposed write.
#[derive(Debug, Deserialize)]
pub struct WriteBody {
    /// The path, relative to the root of the tree.
    pub path: String,
    /// The content the file would have.
    pub content: String,
}

/// Preview a set of changes against the working tree.
async fn preview(State(state): State<AppState>, Json(body): Json<PreviewRequest>) -> Response {
    let roots = state.config.security.workspace_roots.clone();
    let Some(root) = roots.first().cloned() else {
        return crate::api_error(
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
        Err(reason) => crate::api_error(StatusCode::BAD_REQUEST, reason),
    }
}
