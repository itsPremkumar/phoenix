use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use phoenix_api_kernel::{api_error, AppState, Principal};
use phoenix_core::PhoenixError;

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

#[derive(Debug, Deserialize)]
pub struct InstructionRequest {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub owner_id: Option<String>,
    pub body: String,
}

#[derive(Debug, Deserialize)]
pub struct AttachRequest {
    pub thread_id: String,
    #[serde(default)]
    pub owner_id: Option<String>,
}

/// Map a storage failure of the instruction surface to an honest status.
///
/// The facade answers [`PhoenixError::Unavailable`] for an operation that has
/// no typed repository yet: that is an unimplemented feature, not a server
/// fault, so it is reported as 501 and never as a 500 or as an empty list.
/// Every other failure keeps its real server-error status.
fn instruction_error(error: PhoenixError) -> Response {
    if matches!(&error, PhoenixError::Unavailable(_)) {
        return (
            StatusCode::NOT_IMPLEMENTED,
            Json(json!({"detail": error.public_message(), "unimplemented": true})),
        )
            .into_response();
    }
    api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message())
}

/// The addressed project, or the 404 every sibling project route answers.
async fn project(
    state: &AppState,
    principal: &Principal,
    project_id: &str,
) -> Result<phoenix_storage_surrealdb::ProjectRow, Response> {
    super::projects::resolve(state, principal, project_id).await
}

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

async fn list_instructions(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let project = match project(&state, &principal, &project_id).await {
        Ok(project) => project,
        Err(response) => return response,
    };
    let owner = phoenix_api_kernel::resolve_owner(&state, &principal).await;
    match state
        .store
        .list_project_instructions(&project.id, owner.as_deref())
        .await
    {
        Ok(instructions) => Json(json!({
            "data": instructions.iter().map(instruction_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => instruction_error(error),
    }
}

async fn save_instruction(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<InstructionRequest>,
) -> Response {
    let project = match project(&state, &principal, &project_id).await {
        Ok(project) => project,
        Err(response) => return response,
    };
    let id = body
        .id
        .unwrap_or_else(|| format!("instr_{}", uuid::Uuid::new_v4()));
    match state
        .store
        .upsert_project_instruction(&id, &project.id, body.owner_id.as_deref(), &body.body)
        .await
    {
        Ok(instruction) => (
            StatusCode::CREATED,
            Json(json!({"data": instruction_json(&instruction)})),
        )
            .into_response(),
        Err(error) => instruction_error(error),
    }
}

async fn list_threads(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    let project = match project(&state, &principal, &project_id).await {
        Ok(project) => project,
        Err(response) => return response,
    };
    match state.store.list_project_threads(&project.id).await {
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
        Err(error) => instruction_error(error),
    }
}

async fn attach_thread(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<AttachRequest>,
) -> Response {
    let project = match project(&state, &principal, &project_id).await {
        Ok(project) => project,
        Err(response) => return response,
    };
    match state
        .store
        .attach_project_thread(&project.id, &body.thread_id, body.owner_id.as_deref())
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
        Err(error) => instruction_error(error),
    }
}

async fn detach_thread(
    State(state): State<AppState>,
    principal: Principal,
    Path((project_id, thread_id)): Path<(String, String)>,
) -> Response {
    let project = match project(&state, &principal, &project_id).await {
        Ok(project) => project,
        Err(response) => return response,
    };
    match state
        .store
        .detach_project_thread(&project.id, &thread_id)
        .await
    {
        Ok(true) => Json(
            json!({"data": {"project_id": project.id, "thread_id": thread_id, "detached": true}}),
        )
        .into_response(),
        Ok(false) => api_error(
            StatusCode::NOT_FOUND,
            "the thread is not attached to the project",
        ),
        Err(error) => instruction_error(error),
    }
}

#[cfg(test)]
mod tests {
    use super::instruction_error;
    use axum::http::StatusCode;
    use phoenix_core::PhoenixError;

    #[test]
    fn an_unavailable_operation_is_not_reported_as_a_server_fault() {
        let response = instruction_error(PhoenixError::Unavailable(
            "SurrealDB facade operation list_project_instructions is not yet exposed by a typed repository"
                .into(),
        ));
        assert_eq!(response.status(), StatusCode::NOT_IMPLEMENTED);
    }

    #[test]
    fn a_real_storage_failure_keeps_its_server_error_status() {
        let response = instruction_error(PhoenixError::Storage("the store failed".into()));
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }
}
