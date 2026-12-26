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

/// Only the surfaces with no other implementation stay here.
///
/// The run list/detail/events/resume/cancel routes are owned by the parity
/// harness router (`phoenix-api-parity-rest`), which reads and writes the
/// capability ledger. Registering `/api/harness/runs` or
/// `/api/harness/runs/{run_id}` here as well would shadow those with this
/// router's 501 handlers, because a static axum route always wins over the
/// parity router's `/api/harness/{*rest}` wildcard.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/harness/config", get(get_config))
        .route(
            "/api/harness/runs/{run_id}/selections",
            get(list_selections),
        )
        .route("/api/harness/lessons", get(list_lessons))
}

#[derive(Debug, Default, Deserialize)]
pub struct LessonQuery {
    #[serde(default)]
    pub domain: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
}

async fn get_config(State(state): State<AppState>) -> Response {
    Json(json!({ "harness": state.config.harness })).into_response()
}

async fn list_selections(State(_state): State<AppState>, Path(_run_id): Path<String>) -> Response {
    unimplemented_response("listing harness selections")
}

async fn list_lessons(
    State(_state): State<AppState>,
    Query(_query): Query<LessonQuery>,
) -> Response {
    unimplemented_response("listing harness lessons")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn harness_read_surfaces_explicit_unimplemented_instead_of_fake_empty_data() {
        for operation in ["listing harness selections", "listing harness lessons"] {
            let response = unimplemented_response(operation);
            assert_eq!(response.status(), StatusCode::NOT_IMPLEMENTED);
        }
    }

    /// The parity harness router owns `GET /api/harness/runs` and
    /// `GET /api/harness/runs/{run_id}`. If this router registered either
    /// path again, axum would panic on the overlapping method route when the
    /// two families are merged - which is exactly the shadowing this pins
    /// against (the static route would win over the parity wildcard).
    #[test]
    fn the_run_reads_are_not_shadowed_by_this_router() {
        let probe = Router::<AppState>::new()
            .route("/api/harness/runs", get(|| async {}))
            .route("/api/harness/runs/{run_id}", get(|| async {}));
        drop(router().merge(probe));
    }
}
