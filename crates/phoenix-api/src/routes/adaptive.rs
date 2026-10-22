//! The adaptive surfaces: the proposals, the contrast, the transfer tests and the
//! parallel exploration.
//!
//! These are the harness's decisions. They are deterministic: the same inputs give the
//! same answers, and every answer says which rule produced it.

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_orchestrator::contrast::{contrast, ContrastInput};
use phoenix_orchestrator::parallel::{run_probes, ParallelSettings};
use phoenix_orchestrator::proposals::{judge_pair, ProposalPair};
use phoenix_orchestrator::transfer::{check_isolation, TransferCase};
use serde::Deserialize;
use serde_json::json;

use crate::AppState;

/// The adaptive routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/adaptive/proposals", post(check_proposals))
        .route("/api/adaptive/contrast", post(run_contrast))
        .route("/api/adaptive/transfer", post(check_transfer))
        .route("/api/adaptive/parallel", post(run_parallel))
}

/// The body of a proposal check.
#[derive(Debug, Deserialize)]
pub struct ProposalRequest {
    /// The two proposals.
    pub pair: ProposalPair,
    /// The observation the pair is judged against.
    #[serde(default)]
    pub observation: Option<String>,
}

/// The body of a contrast.
#[derive(Debug, Deserialize)]
pub struct ContrastRequest {
    /// The comparison.
    #[serde(flatten)]
    pub input: ContrastInput,
}

/// The body of a transfer check.
#[derive(Debug, Deserialize)]
pub struct TransferRequest {
    /// The cases of the suite.
    pub cases: Vec<TransferCase>,
    /// The tasks that were held out for the final comparison.
    #[serde(default)]
    pub held_out: Vec<String>,
}

/// The body of a parallel run.
#[derive(Debug, Deserialize)]
pub struct ParallelRequest {
    /// The labels of the probes.
    pub labels: Vec<String>,
    /// How many probes may run at once.
    #[serde(default)]
    pub max_concurrency: Option<usize>,
    /// How many probes there may be in all.
    #[serde(default)]
    pub max_probes: Option<usize>,
}

/// The query for the transfer check.
#[derive(Debug, Deserialize)]
pub struct NowQuery {
    /// The time the check runs at, in seconds since the epoch.
    #[serde(default)]
    pub now: Option<i64>,
}

/// Check the two bounded proposals.
async fn check_proposals(
    State(_state): State<AppState>,
    Json(body): Json<ProposalRequest>,
) -> Response {
    if let Err(reason) = body.pair.validate() {
        return crate::api_error(StatusCode::BAD_REQUEST, reason);
    }
    let observation = body.observation.unwrap_or_default();
    let (general, scoped) = judge_pair(&body.pair, &observation);
    Json(json!({
        "data": {
            "general": general.as_str(),
            "scoped": scoped.as_str(),
            "observation": observation,
        }
    }))
    .into_response()
}

/// Run the eight-question contrast.
async fn run_contrast(State(_state): State<AppState>, Json(body): Json<ContrastRequest>) -> Response {
    let report = contrast(&body.input);
    Json(json!({"data": report})).into_response()
}

/// Check that a transfer suite really transfers.
async fn check_transfer(
    State(_state): State<AppState>,
    Query(query): Query<NowQuery>,
    Json(body): Json<TransferRequest>,
) -> Response {
    let now = query.now.unwrap_or_else(|| {
        chrono::Utc::now().timestamp()
    });
    let report = check_isolation(&body.cases, &body.held_out, now);
    Json(json!({"data": report.to_json()})).into_response()
}

/// Run the probes concurrently, each in its own workspace.
///
/// The route runs the probes itself; the probes are the labels. The route reports what
/// each probe produced, in the order the labels were given.
async fn run_parallel(
    State(state): State<AppState>,
    Json(body): Json<ParallelRequest>,
) -> Response {
    let settings = ParallelSettings {
        max_concurrency: body.max_concurrency.unwrap_or(4).clamp(1, 64),
        workspace_root: state
            .config
            .security
            .workspace_roots
            .first()
            .cloned()
            .unwrap_or_else(std::env::temp_dir),
        max_probes: body.max_probes.unwrap_or(32).clamp(1, 1_000),
    };
    let outcomes = run_probes(&body.labels, &settings, |label, _workspace| async move {
        Ok(label)
    })
    .await;
    Json(json!({
        "data": outcomes
            .iter()
            .map(|outcome| json!({
                "label": outcome.label,
                "workspace": outcome.workspace.to_string_lossy(),
                "result": outcome.result,
                "error": outcome.error,
            }))
            .collect::<Vec<_>>(),
    }))
    .into_response()
}


