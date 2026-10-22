//! The operator surfaces for the restored conversation, bot-led crews, the scoped
//! chat, the computer control and the artifact verification.
//!
//! Each surface is a thin pass-through to a store or library function that already
//! carries its own refusals. Where a surface holds state — the computer-control
//! policy — the state is one per installation, held here, disabled by default.

use std::sync::{LazyLock, Mutex};

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use phoenix_storage::restore::{RestoreOptions, RESTORABLE_VERSIONS};
use phoenix_tools::artifact_verify as artifact;
use phoenix_tools::computer;
use serde::Deserialize;
use serde_json::json;

use crate::AppState;

/// The one computer-control policy. Off until the operator turns it on.
static CONTROL_POLICY: LazyLock<Mutex<computer::ControlPolicy>> =
    LazyLock::new(|| Mutex::new(computer::ControlPolicy::default()));

/// The operator routes.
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
        .route(
            "/api/computer/policy",
            get(get_policy).put(set_policy),
        )
        .route("/api/computer/dispatch", post(dispatch))
}

/// The restore request.
#[derive(Debug, Deserialize)]
pub struct RestoreRequest {
    /// The exported thread, as `GET /api/threads/{id}/export` produced it.
    pub export: phoenix_storage::export::ThreadExport,
    /// Whether the restore only counts what it would do.
    #[serde(default)]
    pub dry_run: bool,
    /// A prefix for the restored thread's title.
    #[serde(default)]
    pub title_prefix: Option<String>,
}

/// Restore a chat-history backup as a NEW thread.
///
/// The restore never writes into a live thread: the restored conversation appears
/// beside the original, prefixed. An export from a version this build does not restore
/// is refused, and the answer says which versions are restorable.
async fn restore_thread(State(state): State<AppState>, Json(body): Json<RestoreRequest>) -> Response {
    let options = RestoreOptions {
        dry_run: body.dry_run,
        title_prefix: body.title_prefix.or_else(|| Some("Restored".to_string())),
    };
    match state.store.restore_export(&body.export, &options).await {
        Ok(report) => {
            (StatusCode::CREATED, Json(json!({ "data": report }))).into_response()
        }
        Err(error) => {
            let detail = error.to_string();
            if detail.contains("not one this build restores") {
                crate::api_error(
                    StatusCode::BAD_REQUEST,
                    format!("{detail} (restorable: {})", RESTORABLE_VERSIONS.join(", ")),
                )
            } else {
                crate::api_error(StatusCode::BAD_REQUEST, detail)
            }
        }
    }
}

/// The bot a thread is scoped to, if any.
async fn get_thread_bot(
    State(state): State<AppState>,
    Path(thread_id): Path<String>,
) -> Response {
    match state.store.thread_bot(&thread_id).await {
        Ok(bot) => Json(json!({ "data": { "bot_id": bot } })).into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

/// The body of a chat scope.
#[derive(Debug, Deserialize)]
pub struct ThreadBotRequest {
    /// The specialist the chat is with.
    pub bot_id: String,
}

/// Scope a chat to a specialist.
///
/// Given before the first turn, the specialist carries through the first turn; an
/// active chat restores its bot from exactly this metadata.
async fn set_thread_bot(
    State(state): State<AppState>,
    Path(thread_id): Path<String>,
    Json(body): Json<ThreadBotRequest>,
) -> Response {
    match state.store.set_thread_bot(&thread_id, &body.bot_id).await {
        Ok(true) => Json(json!({ "data": { "thread_id": thread_id, "bot_id": body.bot_id } }))
            .into_response(),
        Ok(false) => crate::api_error(StatusCode::NOT_FOUND, "no such thread"),
        Err(error) if error.to_string().contains("not found") => {
            crate::api_error(StatusCode::NOT_FOUND, error.to_string())
        }
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, error.to_string()),
    }
}

/// The crew of a bot-led project.
async fn list_members(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
) -> Response {
    let lead = state.store.project_lead(&project_id).await;
    let members = state.store.list_project_members(&project_id).await;
    match (lead, members) {
        (Ok(lead), Ok(members)) => {
            Json(json!({ "data": { "lead": lead, "members": members } })).into_response()
        }
        (Err(error), _) | (_, Err(error)) => {
            crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
        }
    }
}

/// The body of a crew assignment.
#[derive(Debug, Deserialize)]
pub struct MemberRequest {
    /// The bot joining the project. It has to exist.
    pub bot_id: String,
    /// `lead`, `engineer`, `reviewer`, `analyst` or `observer`.
    #[serde(default = "default_member_role")]
    pub role: String,
    /// Who assigned it.
    #[serde(default)]
    pub assigned_by: Option<String>,
}

/// The default role of an assignment.
fn default_member_role() -> String {
    phoenix_storage::bot_led::ROLE_ENGINEER.to_string()
}

/// Assign a bot to the crew.
///
/// The lead is one: a second lead is refused until the first steps down. Assigning the
/// sitting lead again is a re-assignment, not a refusal, because a project whose lead
/// re-affirms themselves is not two leads.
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
            crate::api_error(StatusCode::NOT_FOUND, error.to_string())
        }
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, error.to_string()),
    }
}

/// Step a bot off the crew.
///
/// Removing the lead is allowed: their seat frees, and the next lead is whoever is
/// assigned it, exactly once.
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
        Ok(false) => crate::api_error(StatusCode::NOT_FOUND, "no such member on the crew"),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

/// The project's lead, if there is one.
async fn get_lead(State(state): State<AppState>, Path(project_id): Path<String>) -> Response {
    match state.store.project_lead(&project_id).await {
        Ok(lead) => Json(json!({ "data": { "lead": lead } })).into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

/// The body of an artifact verification.
#[derive(Debug, Deserialize)]
pub struct VerifyRequest {
    /// The artifact's kind, the discrimination `type` is the field the caller sends.
    #[serde(rename = "type")]
    pub kind: artifact::ArtifactKind,
    /// The artifact's body.
    pub body: String,
    /// The limits to verify under. Absent means the defaults.
    #[serde(default)]
    pub limits: Option<artifact::ArtifactLimits>,
}

/// Verify a generated artifact before it is shown.
async fn verify_artifact(Json(body): Json<VerifyRequest>) -> Response {
    let limits = body.limits.unwrap_or_default();
    let verification = artifact::verify(&body.kind, &body.body, &limits);
    let passed = matches!(verification, artifact::Verification::Passed { .. });
    (StatusCode::OK, Json(json!({ "data": { "accepted": passed, "verification": verification } })))
        .into_response()
}

/// The computer-control policy in force.
async fn get_policy() -> Response {
    let policy = CONTROL_POLICY.lock().unwrap();
    Json(json!({
        "data": {
            "policy": policy.clone(),
            "note": "control is disabled by default; actions are element indexes only, and dispatch re-resolves against a fresh observation",
        }
    }))
    .into_response()
}

/// Set the computer-control policy.
async fn set_policy(Json(policy): Json<computer::ControlPolicy>) -> Response {
    let mut held = CONTROL_POLICY.lock().unwrap();
    *held = policy.clone();
    Json(json!({ "data": { "policy": policy } })).into_response()
}

/// The body of a dispatch.
#[derive(Debug, Deserialize)]
pub struct DispatchRequest {
    /// The fresh observation, taken by the OS probe at dispatch time.
    pub fresh: computer::Observation,
    /// The sentinel the model's observation carried.
    pub carried_sentinel: String,
    /// What the model asked for: an element index and nothing else.
    pub action: computer::ElementAction,
}

/// Resolve a dispatch against the fresh observation.
///
/// The model never says where; it says which. The type of the action has no
/// coordinates, no selector, no key and no text, and the resolution refuses an element
/// that is gone from the fresh snapshot, a sentinel from another capture, and anything
/// the policy does not allow. A refusal is reported as a refusal.
async fn dispatch(Json(body): Json<DispatchRequest>) -> Response {
    let policy = CONTROL_POLICY.lock().unwrap().clone();
    let decision = computer::resolve_dispatch(
        &policy,
        &body.fresh,
        &body.carried_sentinel,
        &body.action,
    );
    let step = computer::to_step(&body.fresh, &decision);
    Json(json!({ "data": { "decision": decision, "step": step } })).into_response()
}
