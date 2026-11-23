use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use std::str::FromStr;

use phoenix_api_kernel::{AppState, Principal};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/autopilot/goals", post(create_enrolled_goal))
        .route("/api/autopilot/enroll", post(enroll_goal))
        .route(
            "/api/autopilot/goals/{goal_id}",
            axum::routing::delete(unenroll_goal),
        )
        .route("/api/autopilot/status", get(autopilot_status))
        .route("/api/self/capabilities", get(self_capabilities))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateEnrolledGoal {
    title: String,
    description: Option<String>,
    mode: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EnrollGoal {
    goal_id: String,
    mode: Option<String>,
}

fn normalized_mode(mode: Option<&str>) -> Result<String, Response> {
    match mode.unwrap_or("supervised").trim() {
        "supervised" => Ok("supervised".to_string()),
        "autonomous" => Ok("autonomous".to_string()),
        other => Err(phoenix_api_kernel::api_error(
            StatusCode::BAD_REQUEST,
            &format!("mode must be `supervised` or `autonomous`, got `{other}`"),
        )),
    }
}

fn engine(
    state: &AppState,
) -> Result<&std::sync::Arc<phoenix_orchestrator::goal_engine::GoalEngine>, Response> {
    state.autopilot.as_ref().ok_or_else(|| {
        phoenix_api_kernel::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the autopilot is not running; set [autonomy] enabled = true and restart",
        )
    })
}

async fn goal_visible_to_caller(state: &AppState, principal: &Principal, goal_id: &str) -> bool {
    let Ok(id) = phoenix_core::GoalId::from_str(goal_id) else {
        return false;
    };
    let owner = phoenix_api_kernel::memory_owner_for_principal(principal);
    if let Some(repository) = &state.task_repository {
        return repository
            .scoped_to(&owner)
            .get_goal(id)
            .await
            .map(|goal| goal.is_some())
            .unwrap_or(false);
    }
    state
        .store
        .get_goal(id)
        .await
        .map(|goal| goal.is_some())
        .unwrap_or(false)
}

async fn create_enrolled_goal(
    State(state): State<AppState>,
    principal: Principal,
    Json(input): Json<CreateEnrolledGoal>,
) -> Response {
    let engine = match engine(&state) {
        Ok(engine) => engine,
        Err(response) => return response,
    };
    let mode = match normalized_mode(input.mode.as_deref()) {
        Ok(mode) => mode,
        Err(response) => return response,
    };
    let title = input.title.trim();
    if title.is_empty()
        || title.len() > 512
        || input
            .description
            .as_ref()
            .is_some_and(|text| text.len() > 16 * 1024)
    {
        return phoenix_api_kernel::api_error(
            StatusCode::BAD_REQUEST,
            "title must be 1-512 bytes and the description at most 16 KiB",
        );
    }
    let goal = phoenix_storage_surrealdb::GoalRow {
        id: phoenix_core::GoalId::new().to_string(),
        title: title.to_owned(),
        description: input.description,
        state: phoenix_core::GoalState::Draft.as_str().into(),
        plan: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        completed_at: None,
        budget: None,
        result: None,
    };
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    let insert = match &state.task_repository {
        Some(repository) => repository.scoped_to(&owner).insert_goal(&goal).await,
        None => state.store.insert_goal(&goal).await,
    };
    if let Err(error) = insert {
        return phoenix_api_kernel::phoenix_error(error);
    }
    match engine.enroll(&goal.id, &owner, &mode).await {
        Ok(row) => (
            StatusCode::CREATED,
            Json(json!({
                "goal": phoenix_api_kernel::goal_json(goal),
                "autopilot": row,
            })),
        )
            .into_response(),
        Err(error) => phoenix_api_kernel::phoenix_error(error),
    }
}

async fn enroll_goal(
    State(state): State<AppState>,
    principal: Principal,
    Json(input): Json<EnrollGoal>,
) -> Response {
    let engine = match engine(&state) {
        Ok(engine) => engine,
        Err(response) => return response,
    };
    let mode = match normalized_mode(input.mode.as_deref()) {
        Ok(mode) => mode,
        Err(response) => return response,
    };
    if !goal_visible_to_caller(&state, &principal, &input.goal_id).await {
        return phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, "goal not found");
    }
    let owner = phoenix_api_kernel::memory_owner_for_principal(&principal);
    match engine.enroll(&input.goal_id, &owner, &mode).await {
        Ok(row) => (StatusCode::CREATED, Json(json!(row))).into_response(),
        Err(error) => phoenix_api_kernel::phoenix_error(error),
    }
}

async fn unenroll_goal(
    State(state): State<AppState>,
    principal: Principal,
    Path(goal_id): Path<String>,
) -> Response {
    let engine = match engine(&state) {
        Ok(engine) => engine,
        Err(response) => return response,
    };
    if !goal_visible_to_caller(&state, &principal, &goal_id).await {
        return phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, "goal not found");
    }
    match engine.unenroll(&goal_id).await {
        Ok(()) => Json(json!({"unenrolled": true})).into_response(),
        Err(error) => phoenix_api_kernel::phoenix_error(error),
    }
}

async fn autopilot_status(State(state): State<AppState>, _principal: Principal) -> Response {
    let autopilot_state = phoenix_superagent::autopilot_routes::AutopilotRouteState {
        engine: state.autopilot.clone(),
    };
    phoenix_superagent::autopilot_routes::autopilot_status(State(autopilot_state)).await
}

async fn self_capabilities(State(state): State<AppState>, _principal: Principal) -> Response {
    let autopilot_state = phoenix_superagent::autopilot_routes::AutopilotRouteState {
        engine: state.autopilot.clone(),
    };
    phoenix_superagent::autopilot_routes::self_capabilities(State(autopilot_state)).await
}
