//! The evolution surfaces: the variation operators, the bundles, the adaptive recursion,
//! the self-tuning policy and the metacompiler.
//!
//! Every one of these is a decision the runtime makes about itself, so every one of them
//! is deterministic and every one of them says which rule produced the answer.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use phoenix_evolution::avo::{mutate, CompilerFeedback, Operator};
use phoenix_evolution::bundles::{Bundle, BundleFile};
use phoenix_evolution::metacompiler::{apply as apply_plan, compile as compile_task};
use phoenix_evolution::recursion::{decide as decide_recursion, RecursionState};
use phoenix_evolution::self_tuning::{decide as decide_tuning, TuningInputs, TuningPolicy};
use serde::Deserialize;
use serde_json::json;

use crate::AppState;

/// The evolution routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/evolution/avo/mutate", post(run_mutation))
        .route("/api/evolution/bundles", post(build_bundle))
        .route("/api/evolution/recursion", post(decide_recursion_route))
        .route("/api/evolution/self-tuning", post(decide_tuning_route))
        .route("/api/evolution/metacompiler", post(run_metacompiler))
}

/// The body of a mutation.
#[derive(Debug, Deserialize)]
pub struct MutationRequest {
    /// The body to mutate.
    pub body: String,
    /// What the compiler said about the code the body produced.
    #[serde(default)]
    pub feedback: Option<CompilerFeedback>,
    /// The operator to apply. Without one the feedback chooses.
    #[serde(default)]
    pub operator: Option<Operator>,
}

/// The body of a bundle.
#[derive(Debug, Deserialize)]
pub struct BundleRequest {
    /// The files the bundle holds.
    pub files: Vec<BundleFile>,
}

/// The body of a recursion decision.
#[derive(Debug, Deserialize)]
pub struct RecursionRequest {
    /// The state the decision is made from.
    pub state: RecursionState,
    /// The time the decision is made at, in seconds since the epoch.
    #[serde(default)]
    pub now: Option<i64>,
}

/// The body of a self-tuning decision.
#[derive(Debug, Deserialize)]
pub struct TuningRequest {
    /// The policy the tuner runs under.
    #[serde(default)]
    pub policy: Option<TuningPolicy>,
    /// The state the tuner reads.
    pub inputs: TuningInputs,
}

/// The body of a metacompiler run.
#[derive(Debug, Deserialize)]
pub struct MetacompilerRequest {
    /// The task to compile.
    pub task: phoenix_evolution::metacompiler::MetaTask,
    /// The source the task applies to.
    pub source: String,
}

/// Apply a variation operator.
async fn run_mutation(
    State(_state): State<AppState>,
    Json(body): Json<MutationRequest>,
) -> Response {
    let feedback = body.feedback.unwrap_or_else(CompilerFeedback::clean);
    let mutation = match body.operator {
        Some(operator) => {
            let (mutated, rationale) =
                phoenix_evolution::avo::apply(&body.body, operator, &feedback);
            phoenix_evolution::avo::Mutation {
                operator,
                body: mutated,
                rationale,
            }
        }
        None => mutate(&body.body, &feedback),
    };
    Json(json!({"data": mutation})).into_response()
}

/// Build a content-addressed bundle.
async fn build_bundle(
    State(_state): State<AppState>,
    Json(body): Json<BundleRequest>,
) -> Response {
    match Bundle::build(body.files) {
        Ok(bundle) => Json(json!({"data": bundle})).into_response(),
        Err(reason) => crate::api_error(StatusCode::BAD_REQUEST, reason),
    }
}

/// Decide whether the recursion continues.
async fn decide_recursion_route(
    State(_state): State<AppState>,
    Json(body): Json<RecursionRequest>,
) -> Response {
    let now = body.now.unwrap_or_else(|| chrono::Utc::now().timestamp());
    let decision = decide_recursion(&body.state, now);
    Json(json!({"data": decision})).into_response()
}

/// Decide whether a self-tuning change may be made.
async fn decide_tuning_route(
    State(_state): State<AppState>,
    Json(body): Json<TuningRequest>,
) -> Response {
    let policy = body.policy.unwrap_or_default();
    let decision = decide_tuning(&policy, &body.inputs);
    Json(json!({"data": decision})).into_response()
}

/// Compile a described change and apply it.
async fn run_metacompiler(
    State(_state): State<AppState>,
    Json(body): Json<MetacompilerRequest>,
) -> Response {
    let plan = match compile_task(&body.task, &body.source) {
        Ok(plan) => plan,
        Err(reason) => return crate::api_error(StatusCode::BAD_REQUEST, reason),
    };
    let applied = match apply_plan(&plan, &body.source) {
        Ok(applied) => applied,
        Err(reason) => return crate::api_error(StatusCode::CONFLICT, reason),
    };
    Json(json!({
        "data": {
            "plan": plan,
            "source": applied,
        }
    }))
    .into_response()
}
