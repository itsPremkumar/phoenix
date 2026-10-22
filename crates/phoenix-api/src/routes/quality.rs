//! The plan quality routes.
//!
//! The plan's eight dimensions, the grounding of a worker's claims and the audit of the
//! receipts a report cites. All three are deterministic: the evidence is the plan, the
//! workspace and the recorded calls.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use phoenix_orchestrator::quality::{self, QualityTask};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::AppState;

/// The quality routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/quality/plan", post(check_plan))
        .route("/api/quality/grounding", post(ground_claims))
        .route("/api/quality/citations", post(audit_citations))
}

/// The body of a plan check.
#[derive(Debug, Deserialize)]
pub struct PlanRequest {
    /// The goal the plan belongs to.
    pub goal_title: String,
    /// The plan's tasks.
    pub tasks: Vec<QualityTask>,
}

/// The body of a grounding check.
#[derive(Debug, Deserialize)]
pub struct GroundingRequest {
    /// The worker's result.
    pub result: String,
    /// The workspace the claim is checked against. Defaults to the first workspace root.
    #[serde(default)]
    pub root: Option<String>,
}

/// The body of a citation audit.
#[derive(Debug, Deserialize)]
pub struct CitationRequest {
    /// The report that cites the receipts.
    pub report: String,
    /// The receipts that were recorded.
    pub recorded_calls: Vec<String>,
}

/// Check a plan against the eight dimensions.
async fn check_plan(State(_state): State<AppState>, Json(body): Json<PlanRequest>) -> Response {
    let report = quality::check_plan(&body.goal_title, &body.tasks);
    Json(report).into_response()
}

/// Ground the claims of a worker's result against the workspace.
async fn ground_claims(
    State(state): State<AppState>,
    Json(body): Json<GroundingRequest>,
) -> Response {
    let root = match body.root {
        Some(raw) => std::path::PathBuf::from(raw),
        None => match state.config.security.workspace_roots.first() {
            Some(root) => root.clone(),
            None => {
                return crate::api_error(
                    StatusCode::CONFLICT,
                    "no workspace root is configured to check the claims against",
                )
            }
        },
    };
    let report = quality::ground(&body.result, &root);
    Json(report).into_response()
}

/// Audit the receipts a report cites against the calls that were recorded.
async fn audit_citations(
    State(_state): State<AppState>,
    Json(body): Json<CitationRequest>,
) -> Response {
    let report = quality::audit_citations(&body.report, &body.recorded_calls);
    let value: Value = serde_json::to_value(&report).unwrap_or(Value::Null);
    Json(value).into_response()
}
