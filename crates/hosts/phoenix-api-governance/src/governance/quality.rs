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

use phoenix_api_kernel::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/quality/plan", post(check_plan))
        .route("/api/quality/grounding", post(ground_claims))
        .route("/api/quality/citations", post(audit_citations))
        .route("/api/quality/rubric", post(judge_rubric))
        .route("/api/quality/decision", post(make_decision))
}

#[derive(Debug, Deserialize)]
pub struct RubricRequest {
    pub rubric: Rubric,
    pub evidence: Vec<EvidenceRecord>,
}

#[derive(Debug, Deserialize)]
pub struct DecisionRequest {
    pub model: DecisionModel,
    pub answer: DecisionAnswer,
    #[serde(default)]
    pub confidence: Option<f64>,
    #[serde(default)]
    pub threshold: Option<f64>,
    #[serde(default)]
    pub fallback: Option<DecisionAnswer>,
}

async fn judge_rubric(Json(body): Json<RubricRequest>) -> Response {
    let report = rubric::judge(&body.rubric, &body.evidence);
    Json(json!({"data": report})).into_response()
}

async fn make_decision(Json(body): Json<DecisionRequest>) -> Response {
    let decision = match (body.confidence, body.threshold) {
        (None, _) => {
            decisions::decide(&body.model, &body.answer).map(|record| json!({"data": record}))
        }
        (Some(confidence), threshold) => decisions::decide_gated(
            &body.model,
            &body.answer,
            confidence,
            threshold.unwrap_or(0.6),
            body.fallback.as_ref(),
        )
        .map(|gated| json!({"data": gated})),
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

#[derive(Debug, Deserialize)]
pub struct PlanRequest {
    pub goal_title: String,
    pub tasks: Vec<QualityTask>,
}

#[derive(Debug, Deserialize)]
pub struct GroundingRequest {
    pub result: String,
    #[serde(default)]
    pub root: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CitationRequest {
    pub report: String,
    pub recorded_calls: Vec<String>,
}

async fn check_plan(State(_state): State<AppState>, Json(body): Json<PlanRequest>) -> Response {
    let report = quality::check_plan(&body.goal_title, &body.tasks);
    Json(report).into_response()
}

async fn ground_claims(
    State(state): State<AppState>,
    Json(body): Json<GroundingRequest>,
) -> Response {
    let configured = match state.config.security.workspace_roots.first() {
        Some(root) => root.clone(),
        None => {
            return phoenix_api_kernel::api_error(
                StatusCode::CONFLICT,
                "no workspace root is configured to check the claims against",
            );
        }
    };
    // Never trust a client-supplied root: that turns grounding into a
    // filesystem-existence oracle for arbitrary paths. Constrain it to the
    // configured workspace root (canonicalized, so .. / symlinks can't escape).
    let root = match body.root {
        Some(raw) => {
            let candidate = std::path::PathBuf::from(&raw);
            let canonical_candidate = std::fs::canonicalize(&candidate).ok();
            let canonical_configured = std::fs::canonicalize(&configured).ok();
            match (canonical_candidate, canonical_configured) {
                (Some(c), Some(base)) if c.starts_with(&base) => c,
                _ => {
                    return phoenix_api_kernel::api_error(
                        StatusCode::BAD_REQUEST,
                        "the grounding root must be inside a configured workspace root",
                    );
                }
            }
        }
        None => configured,
    };
    let report = quality::ground(&body.result, &root);
    Json(report).into_response()
}

async fn audit_citations(
    State(_state): State<AppState>,
    Json(body): Json<CitationRequest>,
) -> Response {
    let report = quality::audit_citations(&body.report, &body.recorded_calls);
    let value: Value = serde_json::to_value(&report).unwrap_or(Value::Null);
    Json(value).into_response()
}
