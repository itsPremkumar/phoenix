use std::sync::{LazyLock, Mutex};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use phoenix_storage_surrealdb::restore::{RestoreOptions, RESTORABLE_VERSIONS};
use phoenix_tools::artifact_verify as artifact;
use phoenix_tools::computer;
use serde::Deserialize;
use serde_json::json;

use phoenix_api_kernel::{AppState, Principal};

static CONTROL_POLICY: LazyLock<Mutex<computer::ControlPolicy>> =
    LazyLock::new(|| Mutex::new(computer::ControlPolicy::default()));

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/threads/restore", post(restore_thread))
        .route(
            "/api/threads/{thread_id}/bot",
            get(get_thread_bot).put(set_thread_bot),
        )
        .route(
            "/api/projects/{project_id}/members",
            get(list_members).post(assign_member),
        )
        .route(
            "/api/projects/{project_id}/members/{bot_id}",
            delete(remove_member),
        )
        .route("/api/projects/{project_id}/lead", get(get_lead))
        .route("/api/artifacts/verify", post(verify_artifact))
        .route("/api/computer/policy", get(get_policy).put(set_policy))
        .route("/api/computer/dispatch", post(dispatch))
}

#[derive(Debug, Deserialize)]
pub struct RestoreRequest {
    pub export: phoenix_storage_surrealdb::export::ThreadExport,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub title_prefix: Option<String>,
}

async fn restore_thread(
    State(state): State<AppState>,
    Json(body): Json<RestoreRequest>,
) -> Response {
    let options = RestoreOptions {
        dry_run: body.dry_run,
        title_prefix: body.title_prefix.or_else(|| Some("Restored".to_string())),
    };
    match state.store.restore_export(&body.export, &options).await {
        Ok(report) => (StatusCode::CREATED, Json(json!({ "data": report }))).into_response(),
        Err(error) => {
            let detail = error.to_string();
            if detail.contains("not one this build restores") {
                phoenix_api_kernel::api_error(
                    StatusCode::BAD_REQUEST,
                    format!("{detail} (restorable: {})", RESTORABLE_VERSIONS.join(", ")),
                )
            } else {
                phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, detail)
            }
        }
    }
}

async fn get_thread_bot(State(state): State<AppState>, Path(thread_id): Path<String>) -> Response {
    match state.store.thread_bot(&thread_id).await {
        Ok(bot) => Json(json!({ "data": { "bot_id": bot } })).into_response(),
        Err(error) => phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

#[derive(Debug, Deserialize)]
pub struct ThreadBotRequest {
    pub bot_id: String,
}

async fn set_thread_bot(
    State(state): State<AppState>,
    Path(thread_id): Path<String>,
    Json(body): Json<ThreadBotRequest>,
) -> Response {
    match state.store.set_thread_bot(&thread_id, &body.bot_id).await {
        Ok(true) => Json(json!({ "data": { "thread_id": thread_id, "bot_id": body.bot_id } }))
            .into_response(),
        Ok(false) => phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, "no such thread"),
        Err(error) if error.to_string().contains("not found") => {
            phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, error.to_string())
        }
        Err(error) => phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, error.to_string()),
    }
}

async fn list_members(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let project = match super::projects::resolve(&state, &principal, &project_id).await {
        Ok(project) => project,
        Err(response) => return response,
    };
    let lead = state.store.project_lead(&project.id).await;
    let members = state.store.list_project_members(&project.id).await;
    match (lead, members) {
        (Ok(lead), Ok(members)) => {
            Json(json!({ "data": { "lead": lead, "members": members } })).into_response()
        }
        (Err(error), _) | (_, Err(error)) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct MemberRequest {
    pub bot_id: String,
    #[serde(default = "default_member_role")]
    pub role: String,
    #[serde(default)]
    pub assigned_by: Option<String>,
}

fn default_member_role() -> String {
    phoenix_storage_surrealdb::bot_led::ROLE_ENGINEER.to_string()
}

async fn assign_member(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Json(body): Json<MemberRequest>,
) -> Response {
    match state
        .store
        .assign_project_member(
            &project_id,
            &body.bot_id,
            &body.role,
            body.assigned_by.as_deref(),
        )
        .await
    {
        Ok(row) => (StatusCode::CREATED, Json(json!({ "data": row }))).into_response(),
        Err(error) if error.to_string().contains("not found") => {
            phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, error.to_string())
        }
        Err(error) => phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, error.to_string()),
    }
}

async fn remove_member(
    State(state): State<AppState>,
    Path((project_id, bot_id)): Path<(String, String)>,
) -> Response {
    match state
        .store
        .remove_project_member(&project_id, &bot_id)
        .await
    {
        Ok(true) => Json(json!({ "data": { "removed": true } })).into_response(),
        Ok(false) => phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, "no such member on the crew"),
        Err(error) => phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

async fn get_lead(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let project = match super::projects::resolve(&state, &principal, &project_id).await {
        Ok(project) => project,
        Err(response) => return response,
    };
    match state.store.project_lead(&project.id).await {
        Ok(lead) => Json(json!({ "data": { "lead": lead } })).into_response(),
        Err(error) => phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

#[derive(Debug, Deserialize)]
pub struct VerifyRequest {
    #[serde(rename = "type")]
    pub kind: artifact::ArtifactKind,
    pub body: String,
    #[serde(default)]
    pub limits: Option<artifact::ArtifactLimits>,
}

async fn verify_artifact(Json(body): Json<VerifyRequest>) -> Response {
    let limits = body.limits.unwrap_or_default();
    let verification = artifact::verify(&body.kind, &body.body, &limits);
    let passed = matches!(verification, artifact::Verification::Passed { .. });
    (
        StatusCode::OK,
        Json(json!({ "data": { "accepted": passed, "verification": verification } })),
    )
        .into_response()
}

async fn get_policy() -> Response {
    // The policy is a plain value that is only read or wholly replaced, so a
    // panic elsewhere cannot leave it half written; recovering the guard keeps
    // the operator surface answerable instead of panicking on a poisoned lock.
    let policy = CONTROL_POLICY
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    Json(json!({
        "data": {
            "policy": policy.clone(),
            "note": "control is disabled by default; actions are element indexes only, and dispatch re-resolves against a fresh observation",
        }
    }))
    .into_response()
}

async fn set_policy(Json(policy): Json<computer::ControlPolicy>) -> Response {
    let mut held = CONTROL_POLICY
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *held = policy.clone();
    Json(json!({ "data": { "policy": policy } })).into_response()
}

#[derive(Debug, Deserialize)]
pub struct DispatchRequest {
    pub fresh: computer::Observation,
    pub carried_sentinel: String,
    pub action: computer::ElementAction,
}

async fn dispatch(Json(body): Json<DispatchRequest>) -> Response {
    let policy = CONTROL_POLICY
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let decision =
        computer::resolve_dispatch(&policy, &body.fresh, &body.carried_sentinel, &body.action);
    let step = computer::to_step(&body.fresh, &decision);
    Json(json!({ "data": { "decision": decision, "step": step } })).into_response()
}
