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

use phoenix_api_kernel::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/evolution/avo/mutate", post(run_mutation))
        .route("/api/evolution/bundles", post(build_bundle))
        .route("/api/evolution/recursion", post(decide_recursion_route))
        .route("/api/evolution/self-tuning", post(decide_tuning_route))
        .route("/api/evolution/metacompiler", post(run_metacompiler))
}

#[derive(Debug, Deserialize)]
pub struct MutationRequest {
    pub body: String,
    #[serde(default)]
    pub feedback: Option<CompilerFeedback>,
    #[serde(default)]
    pub operator: Option<Operator>,
}

#[derive(Debug, Deserialize)]
pub struct BundleRequest {
    pub files: Vec<BundleFile>,
}

#[derive(Debug, Deserialize)]
pub struct RecursionRequest {
    pub state: RecursionState,
    #[serde(default)]
    pub now: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct TuningRequest {
    #[serde(default)]
    pub policy: Option<TuningPolicy>,
    pub inputs: TuningInputs,
}

#[derive(Debug, Deserialize)]
pub struct MetacompilerRequest {
    pub task: phoenix_evolution::metacompiler::MetaTask,
    pub source: String,
}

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

async fn build_bundle(State(_state): State<AppState>, Json(body): Json<BundleRequest>) -> Response {
    match Bundle::build(body.files) {
        Ok(bundle) => Json(json!({"data": bundle})).into_response(),
        Err(reason) => phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, reason),
    }
}

async fn decide_recursion_route(
    State(_state): State<AppState>,
    Json(body): Json<RecursionRequest>,
) -> Response {
    let now = body.now.unwrap_or_else(|| chrono::Utc::now().timestamp());
    let decision = decide_recursion(&body.state, now);
    Json(json!({"data": decision})).into_response()
}

async fn decide_tuning_route(
    State(_state): State<AppState>,
    Json(body): Json<TuningRequest>,
) -> Response {
    let policy = body.policy.unwrap_or_default();
    let decision = decide_tuning(&policy, &body.inputs);
    Json(json!({"data": decision})).into_response()
}

async fn run_metacompiler(
    State(_state): State<AppState>,
    Json(body): Json<MetacompilerRequest>,
) -> Response {
    let plan = match compile_task(&body.task, &body.source) {
        Ok(plan) => plan,
        Err(reason) => return phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, reason),
    };
    let applied = match apply_plan(&plan, &body.source) {
        Ok(applied) => applied,
        Err(reason) => return phoenix_api_kernel::api_error(StatusCode::CONFLICT, reason),
    };
    Json(json!({
        "data": {
            "plan": plan,
            "source": applied,
        }
    }))
    .into_response()
}
