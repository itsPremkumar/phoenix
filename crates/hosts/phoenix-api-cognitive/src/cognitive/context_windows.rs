use std::str::FromStr;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use phoenix_core::ThreadId;
use serde::Deserialize;
use serde_json::json;

use phoenix_api_kernel::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/threads/{thread_id}/context-windows",
            get(list_context_windows),
        )
        .route(
            "/api/threads/{thread_id}/context-windows/search",
            get(search_context_windows),
        )
        .route(
            "/api/threads/{thread_id}/context-windows/{seq}",
            get(get_context_window),
        )
}

#[derive(Debug, Deserialize)]
pub struct ContextWindowQuery {
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub offset: Option<usize>,
    #[serde(default)]
    pub q: Option<String>,
}

async fn list_context_windows(
    State(state): State<AppState>,
    Path(raw_id): Path<String>,
    Query(query): Query<ContextWindowQuery>,
) -> Response {
    let id = match ThreadId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => {
            return phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, "invalid thread id")
        }
    };
    let limit = query.limit.unwrap_or(50).clamp(1, 500);
    let mut windows = match state
        .context_windows()
        .list_context_windows(&id.to_string(), limit)
        .await
    {
        Ok(windows) => windows,
        Err(error) => {
            return phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &error.public_message(),
            );
        }
    };
    windows.reverse();
    Json(json!({
        "data": windows.iter().map(window_json).collect::<Vec<_>>(),
        "total": windows.len(),
    }))
    .into_response()
}

async fn get_context_window(
    State(state): State<AppState>,
    Path((raw_id, seq)): Path<(String, i64)>,
    Query(query): Query<ContextWindowQuery>,
) -> Response {
    let id = match ThreadId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => {
            return phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, "invalid thread id")
        }
    };
    let window = match state
        .context_windows()
        .get_context_window_at(&id.to_string(), seq)
        .await
    {
        Ok(Some(window)) => window,
        Ok(None) => {
            return phoenix_api_kernel::api_error(
                StatusCode::NOT_FOUND,
                &format!("this thread has no archived context window {seq}"),
            );
        }
        Err(error) => {
            return phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &error.public_message(),
            );
        }
    };
    let offset = query.offset.unwrap_or(0);
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    let messages = match state
        .context_windows()
        .list_context_window_messages(&window.id, offset, limit)
        .await
    {
        Ok(messages) => messages,
        Err(error) => {
            return phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &error.public_message(),
            );
        }
    };
    let total = state
        .context_windows()
        .count_context_window_messages(&window.id)
        .await
        .unwrap_or(window.message_count);
    Json(json!({
        "window": window_json(&window),
        "data": messages
            .iter()
            .map(|message| json!({
                "position": message.position,
                "message_id": message.message_id,
                "role": message.role,
                "name": message.name,
                "content": message.content,
                "bytes": message.bytes,
                "created_at": message.created_at,
            }))
            .collect::<Vec<_>>(),
        "total": total,
        "offset": offset,
        "limit": limit,
    }))
    .into_response()
}

async fn search_context_windows(
    State(state): State<AppState>,
    Path(raw_id): Path<String>,
    Query(query): Query<ContextWindowQuery>,
) -> Response {
    let id = match ThreadId::from_str(&raw_id) {
        Ok(id) => id,
        Err(_) => {
            return phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, "invalid thread id")
        }
    };
    let Some(term) = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|term| !term.is_empty())
    else {
        return phoenix_api_kernel::api_error(
            StatusCode::BAD_REQUEST,
            "the search needs a `q` term",
        );
    };
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let (hits, strategy) = match state
        .context_windows()
        .search_context_window_messages(Some(&id.to_string()), term, limit)
        .await
    {
        Ok(result) => result,
        Err(error) => {
            return phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &error.public_message(),
            );
        }
    };
    Json(json!({
        "data": hits
            .iter()
            .map(|hit| json!({
                "window_id": hit.window_id,
                "window_seq": hit.window_seq,
                "message_id": hit.message_id,
                "role": hit.role,
                "position": hit.position,
                "content": hit.content,
                "bytes": hit.bytes,
            }))
            .collect::<Vec<_>>(),
        "total": hits.len(),
        "strategy": strategy,
    }))
    .into_response()
}

fn window_json(window: &phoenix_storage_surrealdb::ContextWindowRow) -> serde_json::Value {
    json!({
        "id": window.id,
        "thread_id": window.thread_id,
        "run_id": window.run_id,
        "seq": window.seq,
        "reason": window.reason,
        "message_count": window.message_count,
        "truncated": window.truncated,
        "original_message_count": window.original_message_count,
        "thread_message_count": window.thread_message_count,
        "bytes": window.bytes,
        "tokens": window.tokens,
        "prompt": window.prompt,
        "summary": window.summary,
        "first_message_id": window.first_message_id,
        "last_message_id": window.last_message_id,
        "created_at": window.created_at,
    })
}
