//! The plan quality routes.
//!
//! The plan's eight dimensions, the grounding of a worker's claims and the audit of the
//! receipts a report cites. All three are deterministic: the evidence is the plan, the
//! workspace and the recorded calls.
//!
//! The rubric judge and the decision models live here too: both are ways of deciding
//! whether work is finished, and both read typed evidence rather than prose.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use phoenix_orchestrator::acceptance::EvidenceRecord;
use phoenix_orchestrator::decisions::{self, DecisionAnswer, DecisionModel};
use phoenix_orchestrator::quality::{self, QualityTask};
use phoenix_orchestrator::rubric::{self, Rubric};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::AppState;

/// The quality routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/quality/plan", post(check_plan))
        .route("/api/quality/grounding", post(ground_claims))
        .route("/api/quality/citations", post(audit_citations))
        .route("/api/quality/rubric", post(judge_rubric))
        .route("/api/quality/decision", post(make_decision))
}

/// The body of a rubric judgement.
#[derive(Debug, Deserialize)]
pub struct RubricRequest {
    /// The rubric.
    pub rubric: Rubric,
    /// The evidence the rubric is judged against.
    pub evidence: Vec<EvidenceRecord>,
}

/// The body of a decision.
#[derive(Debug, Deserialize)]
pub struct DecisionRequest {
    /// The model the decision is made under.
    pub model: DecisionModel,
    /// The answer.
    pub answer: DecisionAnswer,
    /// The confidence the answer came with. Without it the decision is not gated.
    #[serde(default)]
    pub confidence: Option<f64>,
    /// The confidence the decision has to reach to stand.
    #[serde(default)]
    pub threshold: Option<f64>,
    /// The answer to take when the confidence is too low.
    #[serde(default)]
    pub fallback: Option<DecisionAnswer>,
}

/// Judge a result against a rubric.
///
/// The judge is opt-in: a rubric with no criteria judges nothing and passes nothing.
async fn judge_rubric(Json(body): Json<RubricRequest>) -> Response {
    let report = rubric::judge(&body.rubric, &body.evidence);
    Json(json!({"data": report})).into_response()
}

/// Make a decision under a model.
///
/// An answer that does not fit the model is refused with the reason, not recorded. When
/// a confidence is given, the decision is gated: below the threshold the fallback is
/// taken, and the answer that was refused is still recorded.
async fn make_decision(Json(body): Json<DecisionRequest>) -> Response {
    let decision = match (body.confidence, body.threshold) {
        (None, _) => decisions::decide(&body.model, &body.answer)
            .map(|record| json!({"data": record})),
        (Some(confidence), threshold) => {
            decisions::decide_gated(
                &body.model,
                &body.answer,
                confidence,
                threshold.unwrap_or(0.6),
                body.fallback.as_ref(),
            )
            .map(|gated| json!({"data": gated}))
        }
    };
    match decision {
        Ok(value) => Json(value).into_response(),
        Err(refusal) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"detail": "the answer does not fit the model", "refusal": refusal})),
        )
            .into_response(),
    }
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
