use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use chrono::DateTime;
use phoenix_storage_surrealdb::assistants::{compat_status, CompatThreadRow};
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_api_kernel::{memory_owner_for_principal, AppState, Principal};

fn assistant_repository(
    state: &AppState,
    principal: &Principal,
) -> std::sync::Arc<dyn phoenix_storage_surrealdb::AssistantRepository> {
    state
        .assistants()
        .scoped_to(&memory_owner_for_principal(principal))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/v1/assistants",
            get(list_assistants).post(create_assistant),
        )
        .route(
            "/v1/assistants/{assistant_id}",
            get(get_assistant).delete(delete_assistant),
        )
        .route("/v1/threads", get(list_threads).post(create_thread))
        .route("/v1/threads/{thread_id}", get(get_thread))
        .route(
            "/v1/threads/{thread_id}/messages",
            get(list_messages).post(add_message),
        )
        .route(
            "/v1/threads/{thread_id}/runs",
            get(list_runs).post(create_run),
        )
        .route("/v1/threads/{thread_id}/runs/{run_id}", get(get_run))
}

fn epoch(created_at: &str) -> i64 {
    DateTime::parse_from_rfc3339(created_at)
        .map(|parsed| parsed.timestamp())
        .unwrap_or_else(|_| chrono::Utc::now().timestamp())
}

#[derive(Debug, Deserialize)]
pub struct CreateAssistant {
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub instructions: Option<String>,
}

async fn create_assistant(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<CreateAssistant>,
) -> Response {
    match assistant_repository(&state, &principal)
        .create_assistant(
            body.model.as_deref(),
            body.name.as_deref(),
            body.instructions.as_deref(),
        )
        .await
    {
        Ok(row) => {
            let created = epoch(&row.created_at);
            (
                StatusCode::CREATED,
                Json(json!({
                    "id": row.id,
                    "object": "assistant",
                    "created_at": created,
                    "name": row.name,
                    "model": row.model,
                    "instructions": row.instructions,
                })),
            )
                .into_response()
        }
        Err(error) => phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, error.to_string()),
    }
}

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    #[serde(default)]
    pub limit: Option<usize>,
}

async fn list_assistants(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<ListQuery>,
) -> Response {
    match assistant_repository(&state, &principal)
        .list_assistants(query.limit.unwrap_or(20))
        .await
    {
        Ok(rows) => {
            let data: Vec<Value> = rows
                .iter()
                .map(|row| {
                    json!({
                        "id": row.id,
                        "object": "assistant",
                        "created_at": epoch(&row.created_at),
                        "model": row.model,
                        "instructions": row.instructions,
                    })
                })
                .collect();
            Json(json!({ "object": "list", "data": data })).into_response()
        }
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
        }
    }
}

async fn get_assistant(
    State(state): State<AppState>,
    principal: Principal,
    Path(assistant_id): Path<String>,
) -> Response {
    match assistant_repository(&state, &principal)
        .get_assistant(&assistant_id)
        .await
    {
        Ok(Some(row)) => Json(json!({
            "id": row.id,
            "object": "assistant",
            "created_at": epoch(&row.created_at),
            "model": row.model,
            "instructions": row.instructions,
        }))
        .into_response(),
        Ok(None) => phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, "no such assistant"),
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
        }
    }
}

async fn delete_assistant(
    State(state): State<AppState>,
    principal: Principal,
    Path(assistant_id): Path<String>,
) -> Response {
    match assistant_repository(&state, &principal)
        .delete_assistant(&assistant_id)
        .await
    {
        Ok(true) => Json(json!({
            "id": assistant_id,
            "object": "assistant.deleted",
            "deleted": true,
        }))
        .into_response(),
        Ok(false) => phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, "no such live assistant"),
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct CreateThread {
    #[serde(default)]
    pub assistant_id: Option<String>,
}

async fn create_thread(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<CreateThread>,
) -> Response {
    match assistant_repository(&state, &principal)
        .open_compat_thread(body.assistant_id.as_deref())
        .await
    {
        Ok(CompatThreadRow {
            compat_id,
            created_at,
            ..
        }) => (
            StatusCode::CREATED,
            Json(json!({
                "id": compat_id,
                "object": "thread",
                "created_at": epoch(&created_at),
            })),
        )
            .into_response(),
        Err(error) if error.to_string().contains("not found") => {
            phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, error.to_string())
        }
        Err(error) => phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, error.to_string()),
    }
}

async fn list_threads(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<ListQuery>,
) -> Response {
    match assistant_repository(&state, &principal)
        .list_compat_threads(query.limit.unwrap_or(20))
        .await
    {
        Ok(rows) => {
            let data: Vec<Value> = rows
                .iter()
                .map(|row| {
                    json!({
                        "id": row.compat_id,
                        "object": "thread",
                        "created_at": epoch(&row.created_at),
                    })
                })
                .collect();
            Json(json!({ "object": "list", "data": data })).into_response()
        }
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
        }
    }
}

async fn get_thread(
    State(state): State<AppState>,
    principal: Principal,
    Path(thread_id): Path<String>,
) -> Response {
    match assistant_repository(&state, &principal)
        .get_compat_thread(&thread_id)
        .await
    {
        Ok(Some(CompatThreadRow {
            compat_id,
            created_at,
            ..
        })) => Json(json!({
            "id": compat_id,
            "object": "thread",
            "created_at": epoch(&created_at),
        }))
        .into_response(),
        Ok(None) => phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, "no such thread"),
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct AddMessage {
    #[serde(default)]
    pub role: Option<String>,
    pub content: String,
}

async fn add_message(
    State(state): State<AppState>,
    principal: Principal,
    Path(thread_id): Path<String>,
    Json(body): Json<AddMessage>,
) -> Response {
    let repository = assistant_repository(&state, &principal);
    let native = match repository.get_compat_thread(&thread_id).await {
        Ok(Some(native)) => native,
        Ok(None) => return phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, "no such thread"),
        Err(error) => {
            return phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                error.to_string(),
            );
        }
    };
    match repository
        .add_compat_message(
            &native.thread_id,
            body.role.as_deref().unwrap_or("user"),
            &body.content,
        )
        .await
    {
        Ok((id, created_at)) => (
            StatusCode::CREATED,
            Json(json!({
                "id": id,
                "object": "thread.message",
                "created_at": epoch(&created_at),
                "role": body.role.as_deref().unwrap_or("user"),
                "content": [{ "type": "text", "text": body.content }],
            })),
        )
            .into_response(),
        Err(error) => phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, error.to_string()),
    }
}

async fn list_messages(
    State(state): State<AppState>,
    principal: Principal,
    Path(thread_id): Path<String>,
    Query(query): Query<ListQuery>,
) -> Response {
    let repository = assistant_repository(&state, &principal);
    let native = match repository.get_compat_thread(&thread_id).await {
        Ok(Some(native)) => native,
        Ok(None) => return phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, "no such thread"),
        Err(error) => {
            return phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                error.to_string(),
            );
        }
    };
    match repository
        .list_compat_messages(&native.thread_id, query.limit.unwrap_or(20))
        .await
    {
        Ok(rows) => {
            let data: Vec<Value> = rows
                .into_iter()
                .map(|(id, role, parts, created_at)| {
                    json!({
                        "id": id,
                        "object": "thread.message",
                        "created_at": epoch(&created_at),
                        "role": role,
                        "content": [{ "type": "text", "text": phoenix_storage_surrealdb::assistants::parts_text(&parts) }],
                    })
                })
                .collect();
            Json(json!({ "object": "list", "data": data })).into_response()
        }
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct CreateRun {
    pub assistant_id: Option<String>,
    #[serde(default)]
    pub input: Option<String>,
}

async fn create_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(thread_id): Path<String>,
    Json(body): Json<CreateRun>,
) -> Response {
    let repository = assistant_repository(&state, &principal);
    let native = match repository.get_compat_thread(&thread_id).await {
        Ok(Some(native)) => native,
        Ok(None) => return phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, "no such thread"),
        Err(error) => {
            return phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                error.to_string(),
            );
        }
    };
    match repository
        .open_compat_run(
            &native.thread_id,
            body.assistant_id.as_deref(),
            body.input.as_deref().unwrap_or(""),
        )
        .await
    {
        Ok(run) => (
            StatusCode::CREATED,
            Json(json!({
                "id": run.compat_id,
                "object": "thread.run",
                "created_at": epoch(&run.created_at),
                "thread_id": thread_id,
                "assistant_id": run.assistant_id,
                "status": "queued",
                "native_state": "created",
            })),
        )
            .into_response(),
        Err(error) => phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, error.to_string()),
    }
}

async fn list_runs(
    State(state): State<AppState>,
    principal: Principal,
    Path(thread_id): Path<String>,
    Query(query): Query<ListQuery>,
) -> Response {
    let repository = assistant_repository(&state, &principal);
    let native = match repository.get_compat_thread(&thread_id).await {
        Ok(Some(native)) => native,
        Ok(None) => return phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, "no such thread"),
        Err(error) => {
            return phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                error.to_string(),
            );
        }
    };
    match repository
        .list_compat_runs(&native.thread_id, query.limit.unwrap_or(20))
        .await
    {
        Ok(rows) => {
            let data: Vec<Value> = rows
                .iter()
                .map(|row| {
                    json!({
                        "id": row.compat_id,
                        "object": "thread.run",
                        "created_at": epoch(&row.created_at),
                        "thread_id": thread_id,
                        "assistant_id": row.assistant_id,
                    })
                })
                .collect();
            Json(json!({ "object": "list", "data": data })).into_response()
        }
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
        }
    }
}

async fn get_run(
    State(state): State<AppState>,
    principal: Principal,
    Path((thread_id, run_id)): Path<(String, String)>,
) -> Response {
    let repository = assistant_repository(&state, &principal);
    let native = match repository.get_compat_thread(&thread_id).await {
        Ok(Some(native)) => native,
        Ok(None) => return phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, "no such thread"),
        Err(error) => {
            return phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                error.to_string(),
            );
        }
    };
    match repository.compat_run_state(&run_id).await {
        Ok(Some((compat, native_state)))
            if compat.thread_id.as_deref() == Some(native.thread_id.as_str()) =>
        {
            Json(json!({
                "id": compat.compat_id,
                "object": "thread.run",
                "created_at": epoch(&compat.created_at),
                "thread_id": thread_id,
                "assistant_id": compat.assistant_id,
                "status": compat_status(&native_state),
                "native_state": native_state,
            }))
            .into_response()
        }
        Ok(_) => phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, "no such run on that thread"),
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
        }
    }
}
