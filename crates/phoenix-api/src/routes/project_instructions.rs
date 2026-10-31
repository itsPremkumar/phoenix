//! The persistent project instructions.
//!
//! A project's instructions are read for every turn of every thread the project is
//! attached to. They are carried on the request as user-level guidance, so the
//! conversation keeps the user's own words, and they grant no tool and no permission.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use crate::AppState;

/// The project instruction routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/projects/{project_id}/instructions",
            get(list_instructions).post(save_instruction),
        )
        .route(
            "/api/projects/{project_id}/instruction-threads",
            get(list_threads).post(attach_thread),
        )
        .route(
            "/api/projects/{project_id}/instruction-threads/{thread_id}/detach",
            post(detach_thread),
        )
}

/// The body of an instruction.
#[derive(Debug, Deserialize)]
pub struct InstructionRequest {
    /// The instruction's identifier. A new one is made when it is not given.
    #[serde(default)]
    pub id: Option<String>,
    /// The owner the instruction is scoped to. Without one the instruction is read for
    /// every thread of the project.
    #[serde(default)]
    pub owner_id: Option<String>,
    /// The instruction itself.
    pub body: String,
}

/// The body of an attachment.
#[derive(Debug, Deserialize)]
pub struct AttachRequest {
    /// The thread to attach.
    pub thread_id: String,
    /// The owner of the thread, recorded when it is attached.
    #[serde(default)]
    pub owner_id: Option<String>,
}

/// The JSON shape of one instruction.
fn instruction_json(
    instruction: &phoenix_storage_surrealdb::project_instructions::ProjectInstructionRow,
) -> serde_json::Value {
    json!({
        "id": instruction.id,
        "project_id": instruction.project_id,
        "owner_id": instruction.owner_id,
        "body": instruction.body,
        "created_at": instruction.created_at,
        "updated_at": instruction.updated_at,
    })
}

/// The instructions of a project that the caller may read.
///
/// The read is owner-scoped: the project's own instructions are read for everyone, and
/// an instruction that names an owner is read only for that owner.
async fn list_instructions(
    State(state): State<AppState>,
    principal: crate::Principal,
    Path(project_id): Path<String>,
) -> Response {
    let owner = crate::resolve_owner(&state, &principal).await;
    match state
        .store
        .list_project_instructions(&project_id, owner.as_deref())
        .await
    {
        Ok(instructions) => Json(json!({
            "data": instructions.iter().map(instruction_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// Write an instruction.
async fn save_instruction(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Json(body): Json<InstructionRequest>,
) -> Response {
    let id = body
        .id
        .unwrap_or_else(|| format!("instr_{}", uuid::Uuid::new_v4()));
    match state
        .store
        .upsert_project_instruction(&id, &project_id, body.owner_id.as_deref(), &body.body)
        .await
    {
        Ok(instruction) => (
            StatusCode::CREATED,
            Json(json!({"data": instruction_json(&instruction)})),
        )
            .into_response(),
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, &error.public_message()),
    }
}

/// The threads the project's instructions are read for.
async fn list_threads(State(state): State<AppState>, Path(project_id): Path<String>) -> Response {
    match state.store.list_project_threads(&project_id).await {
        Ok(threads) => Json(json!({
            "data": threads
                .iter()
                .map(|thread| json!({
                    "thread_id": thread.thread_id,
                    "owner_id": thread.owner_id,
                    "created_at": thread.created_at,
                }))
                .collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// Attach a thread to the project.
async fn attach_thread(
    State(state): State<AppState>,
    Path(project_id): Path<String>,
    Json(body): Json<AttachRequest>,
) -> Response {
    match state
        .store
        .attach_project_thread(&project_id, &body.thread_id, body.owner_id.as_deref())
        .await
    {
        Ok(thread) => (
            StatusCode::CREATED,
            Json(json!({
                "data": {
                    "project_id": thread.project_id,
                    "thread_id": thread.thread_id,
                    "owner_id": thread.owner_id,
                    "created_at": thread.created_at,
                }
            })),
        )
            .into_response(),
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, &error.public_message()),
    }
}

/// Detach a thread from the project.
async fn detach_thread(
    State(state): State<AppState>,
    Path((project_id, thread_id)): Path<(String, String)>,
) -> Response {
    match state
        .store
        .detach_project_thread(&project_id, &thread_id)
        .await
    {
        Ok(true) => Json(
            json!({"data": {"project_id": project_id, "thread_id": thread_id, "detached": true}}),
        )
        .into_response(),
        Ok(false) => crate::api_error(
            StatusCode::NOT_FOUND,
            "the thread is not attached to the project",
        ),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}
