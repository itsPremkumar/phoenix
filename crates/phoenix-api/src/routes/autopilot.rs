//! The autopilot routes: hand a goal to the machine, watch it drive.
//!
//! `POST /api/autopilot/goals` is the one call that enrolls a goal into fully
//! goal-driven operation: recon, planning, staffing and supervision happen
//! without further operator steps. `GET /api/self/capabilities` is the
//! self-awareness surface the same engine plans against.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use std::str::FromStr;

use crate::{AppState, Principal};

/// The autopilot routes.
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

/// The create-and-enroll request.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateEnrolledGoal {
    title: String,
    description: Option<String>,
    /// `supervised` (default) leaves goal activation to the operator;
    /// `autonomous` activates planned goals itself.
    mode: Option<String>,
}

/// The enroll-existing-goal request.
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
        other => Err(crate::api_error(
            StatusCode::BAD_REQUEST,
            &format!("mode must be `supervised` or `autonomous`, got `{other}`"),
        )),
    }
}

fn engine(
    state: &AppState,
) -> Result<&std::sync::Arc<phoenix_orchestrator::goal_engine::GoalEngine>, Response> {
    state.autopilot.as_ref().ok_or_else(|| {
        crate::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the autopilot is not running; set [autonomy] enabled = true and restart",
        )
    })
}

/// Can this caller see the goal it is about to enroll? The engine's own
/// repos are serve-scoped, so the ownership check happens here.
async fn goal_visible_to_caller(state: &AppState, principal: &Principal, goal_id: &str) -> bool {
    let Ok(id) = phoenix_core::GoalId::from_str(goal_id) else {
        return false;
    };
    let owner = crate::memory_owner_for_principal(principal);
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

/// Create a goal and enroll it with the autopilot in one call.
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
        return crate::api_error(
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
    let owner = crate::memory_owner_for_principal(&principal);
    let insert = match &state.task_repository {
        Some(repository) => repository.scoped_to(&owner).insert_goal(&goal).await,
        None => state.store.insert_goal(&goal).await,
    };
    if let Err(error) = insert {
        return crate::phoenix_error(error);
    }
    match engine.enroll(&goal.id, &owner, &mode).await {
        Ok(row) => (
            StatusCode::CREATED,
            Json(json!({
                "goal": crate::goal_json(goal),
                "autopilot": row,
            })),
        )
            .into_response(),
        Err(error) => crate::phoenix_error(error),
    }
}

/// Enroll an existing draft or planning goal.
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
        return crate::api_error(StatusCode::NOT_FOUND, "goal not found");
    }
    let owner = crate::memory_owner_for_principal(&principal);
    match engine.enroll(&input.goal_id, &owner, &mode).await {
        Ok(row) => (StatusCode::CREATED, Json(json!(row))).into_response(),
        Err(error) => crate::phoenix_error(error),
    }
}

/// Stop driving a goal. The goal itself is untouched.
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
        return crate::api_error(StatusCode::NOT_FOUND, "goal not found");
    }
    match engine.unenroll(&goal_id).await {
        Ok(()) => Json(json!({"unenrolled": true})).into_response(),
        Err(error) => crate::phoenix_error(error),
    }
}

/// The engine's status: loop health plus one row per enrolled goal.
async fn autopilot_status(State(state): State<AppState>, _principal: Principal) -> Response {
    let engine = match engine(&state) {
        Ok(engine) => engine,
        Err(response) => return response,
    };
    match engine.status().await {
        status => Json(json!(status)).into_response(),
    }
}

/// The self-awareness surface: what this installation can do right now.
async fn self_capabilities(State(state): State<AppState>, _principal: Principal) -> Response {
    let engine = match engine(&state) {
        Ok(engine) => engine,
        Err(response) => return response,
    };
    match engine.capabilities().await {
        Ok(manifest) => Json(json!(manifest)).into_response(),
        Err(error) => crate::phoenix_error(error),
    }
}
