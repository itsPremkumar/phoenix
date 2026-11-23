use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use phoenix_orchestrator::contrast::{contrast, ContrastInput};
use phoenix_orchestrator::parallel::{run_probes, ParallelSettings};
use phoenix_orchestrator::proposals::{judge_pair, ProposalPair};
use phoenix_orchestrator::transfer::{check_isolation, TransferCase};
use serde::Deserialize;
use serde_json::json;

use phoenix_api_kernel::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/adaptive/proposals", post(check_proposals))
        .route("/api/adaptive/contrast", post(run_contrast))
        .route("/api/adaptive/transfer", post(check_transfer))
        .route("/api/adaptive/parallel", post(run_parallel))
}

#[derive(Debug, Deserialize)]
pub struct ProposalRequest {
    pub pair: ProposalPair,
    #[serde(default)]
    pub observation: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ContrastRequest {
    #[serde(flatten)]
    pub input: ContrastInput,
}

#[derive(Debug, Deserialize)]
pub struct TransferRequest {
    pub cases: Vec<TransferCase>,
    #[serde(default)]
    pub held_out: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct ParallelRequest {
    pub labels: Vec<String>,
    #[serde(default)]
    pub max_concurrency: Option<usize>,
    #[serde(default)]
    pub max_probes: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct NowQuery {
    #[serde(default)]
    pub now: Option<i64>,
}

async fn check_proposals(
    State(_state): State<AppState>,
    Json(body): Json<ProposalRequest>,
) -> Response {
    if let Err(reason) = body.pair.validate() {
        return phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, reason);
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

async fn run_contrast(
    State(_state): State<AppState>,
    Json(body): Json<ContrastRequest>,
) -> Response {
    let report = contrast(&body.input);
    Json(json!({"data": report})).into_response()
}

async fn check_transfer(
    State(_state): State<AppState>,
    Query(query): Query<NowQuery>,
    Json(body): Json<TransferRequest>,
) -> Response {
    let now = query.now.unwrap_or_else(|| chrono::Utc::now().timestamp());
    let report = check_isolation(&body.cases, &body.held_out, now);
    Json(json!({"data": report.to_json()})).into_response()
}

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
