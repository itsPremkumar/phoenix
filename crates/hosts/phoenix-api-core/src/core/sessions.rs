use std::str::FromStr;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use phoenix_core::ThreadId;
use phoenix_storage_surrealdb::cross_session::MessageStatus;

use phoenix_api_kernel::{api_error, memory_owner_for_principal, AppState, Principal};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/sessions/peers", get(list_peers))
        .route("/api/sessions/peers", post(register_peer))
        .route("/api/sessions/peers/{name}", delete(unregister_peer))
        .route("/api/sessions/messages", get(list_messages))
        .route(
            "/api/sessions/messages/{message_id}/decision",
            post(decide_message),
        )
        .route("/api/sessions/modes", get(list_modes))
}

#[derive(Debug, Deserialize)]
pub struct ListMessages {
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct MessageDecision {
    pub decision: String,
}

#[derive(Debug, Deserialize)]
pub struct RegisterPeer {
    pub name: String,
    pub session_id: String,
    #[serde(default)]
    pub working_directory: Option<String>,
    #[serde(default)]
    pub machine_id: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub inbox_bound: Option<bool>,
}

async fn list_peers(State(state): State<AppState>) -> Response {
    match state.cross_sessions().list_session_peers(false).await {
        Ok(peers) => Json(json!({
            "peers": peers
                .iter()
                .map(|peer| json!({
                    "name": peer.name,
                    "session_id": peer.session_id,
                    "working_directory": peer.working_directory,
                    "machine": peer.machine_id,
                    "mode": peer.mode,
                    "status": peer.status,
                    "inbox_bound": peer.inbox_bound,
                    "last_seen_at": peer.last_seen_at,
                }))
                .collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn register_peer(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<RegisterPeer>,
) -> Response {
    let name = body.name.trim().to_string();
    if name.is_empty() {
        return api_error(
            StatusCode::BAD_REQUEST,
            "the session name must not be empty",
        );
    }
    let mode = body
        .mode
        .as_deref()
        .and_then(phoenix_security::trust::SessionMode::parse)
        .unwrap_or(phoenix_security::trust::SessionMode::Default);
    let peer = phoenix_storage_surrealdb::SessionPeerRow {
        id: format!("peer-{name}"),
        session_id: body.session_id.clone(),
        name: name.clone(),
        working_directory: body.working_directory.clone(),
        machine_id: body.machine_id.clone().unwrap_or_default(),
        mode: mode.as_str().to_string(),
        status: "idle".to_string(),
        inbox_bound: body.inbox_bound.unwrap_or(true),
        last_seen_at: String::new(),
        created_at: String::new(),
    };
    if let Err(error) = state.cross_sessions().register_session_peer(&peer).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    if let Ok(thread_id) = ThreadId::from_str(&body.session_id) {
        let conversations = state
            .conversation_repository
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
            .scoped_to(&memory_owner_for_principal(&principal));
        let _ = conversations
            .set_thread_session_name(thread_id, &name)
            .await;
    }
    Json(json!({"name": name, "registered": true})).into_response()
}

async fn unregister_peer(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    match state.cross_sessions().unregister_session_peer(&name).await {
        Ok(true) => (StatusCode::NO_CONTENT).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "no such session"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn list_messages(
    State(state): State<AppState>,
    Query(query): Query<ListMessages>,
) -> Response {
    let limit = query.limit.unwrap_or(50).clamp(1, 500);
    let messages = match query.session_id.as_deref() {
        Some(session_id) => {
            state
                .cross_sessions()
                .list_session_messages(session_id, limit)
                .await
        }
        None => {
            // A failed read must surface as an error, never as a 200 with an
            // empty list that looks like "no messages".
            let repository = state.cross_sessions();
            let mut all = Vec::new();
            let mut failure: Option<phoenix_core::PhoenixError> = None;
            for peer in match repository.list_session_peers(false).await {
                Ok(peers) => peers,
                Err(error) => {
                    failure = Some(error);
                    Vec::new()
                }
            } {
                match repository
                    .list_session_messages(&peer.session_id, limit)
                    .await
                {
                    Ok(messages) => all.extend(messages),
                    Err(error) => {
                        failure = Some(error);
                        break;
                    }
                }
            }
            if let Some(error) = failure {
                Err(error)
            } else {
                all.sort_by(|left, right| right.created_at.cmp(&left.created_at));
                all.truncate(limit);
                Ok(all)
            }
        }
    };
    match messages {
        Ok(messages) => Json(json!({
            "messages": messages
                .iter()
                .map(|message| json!({
                    "id": message.id,
                    "from": message.from_name,
                    "from_session_id": message.from_session_id,
                    "to": message.to_name,
                    "to_session_id": message.to_session_id,
                    "body": message.body,
                    "status": message.status,
                    "reason": message.reason,
                    "created_at": message.created_at,
                    "expires_at": message.expires_at,
                    "read_at": message.read_at,
                }))
                .collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

fn parse_decision(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "accept" | "approve" | "deliver" => Some(true),
        "refuse" | "reject" | "deny" => Some(false),
        _ => None,
    }
}

async fn decide_message(
    State(state): State<AppState>,
    Path(message_id): Path<String>,
    Json(body): Json<MessageDecision>,
) -> Response {
    let accept = match parse_decision(&body.decision) {
        Some(accept) => accept,
        None => {
            return api_error(
                StatusCode::BAD_REQUEST,
                &format!(
                    "`{}` is not a decision; use `accept` or `refuse`",
                    body.decision.trim()
                ),
            );
        }
    };
    let status = if accept {
        MessageStatus::Delivered
    } else {
        MessageStatus::Refused
    };
    match state
        .cross_sessions()
        .set_session_message_status(&message_id, status, None)
        .await
    {
        Ok(true) => Json(json!({"id": message_id, "status": status.as_str()})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "no such message"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn list_modes(State(state): State<AppState>) -> Response {
    let configured = state.config.permissions_default_mode_request();
    let settable = state.config.permissions_default_mode();
    Json(json!({
        "modes": phoenix_security::trust::SessionMode::all()
            .iter()
            .map(|mode| json!({
                "id": mode.as_str(),
                "label": mode.label(),
                "settable_from_settings": mode.settable_from_settings(),
            }))
            .collect::<Vec<_>>(),
        "configured_default": configured.map(|mode| mode.as_str()),
        "configured_default_honoured": settable.is_some(),
        "configured_default_reason": match (&configured, &settable) {
            (Some(mode), None) => Some(format!(
                "`{}` cannot be set from a settings file; it widens what the operator's rules \
                 allow, so it needs an explicit flag",
                mode.as_str()
            )),
            _ => None,
        },
    }))
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decisions_are_parsed_and_everything_else_is_refused() {
        for accepted in ["accept", "approve", "deliver", "  ACCEPT  "] {
            assert_eq!(parse_decision(accepted), Some(true), "{accepted} accepts");
        }
        for refused in ["refuse", "reject", "deny", "Deny"] {
            assert_eq!(parse_decision(refused), Some(false), "{refused} refuses");
        }
        for unknown in ["maybe", "", "acceptt", "delivered"] {
            assert_eq!(parse_decision(unknown), None, "{unknown} is not a decision");
        }
    }
}
