//! HTTP API handlers for the Messages plugin.

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

use crate::services::{MessagesService, PostMessageParams};

#[derive(Clone)]
pub struct MessagesApiState {
    pub service: Arc<MessagesService>,
}

#[derive(Debug, Deserialize)]
pub struct CreateRoomRequest {
    pub name: String,
    #[serde(default)]
    pub members: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct PostMessageRequest {
    pub sender: String,
    pub content: String,
    pub intent: Option<String>,
    pub reply_to: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct EditMessageRequest {
    pub content: String,
}

#[derive(Debug, Deserialize)]
pub struct ReactionRequest {
    pub actor: String,
    pub emoji: String,
}

#[derive(Debug, Deserialize)]
pub struct ForwardRequest {
    pub sender: String,
    pub target_room: String,
    pub content: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PostDmRequest {
    pub sender: String,
    pub recipient: String,
    pub content: String,
}

#[derive(Debug, Deserialize)]
pub struct DmQuery {
    pub participant: Option<String>,
}

pub async fn get_plugin_info() -> Response {
    Json(json!({
        "plugin": "phoenix.messages.core",
        "version": "0.1.0",
        "status": "active",
        "capabilities": [
            "messages.groups",
            "messages.direct",
            "messages.reactions",
            "messages.pinning",
            "messages.presence",
            "messages.typing",
            "messages.activity"
        ]
    }))
    .into_response()
}

pub async fn list_groups(State(state): State<MessagesApiState>) -> Response {
    match state.service.list_rooms().await {
        Ok(rooms) => Json(json!({
            "rooms": rooms,
            "groups": rooms,
            "count": rooms.len()
        }))
        .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn create_group(
    State(state): State<MessagesApiState>,
    Json(body): Json<CreateRoomRequest>,
) -> Response {
    match state.service.create_room(&body.name, body.members).await {
        Ok(room) => (StatusCode::CREATED, Json(room)).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn get_group(
    State(state): State<MessagesApiState>,
    Path(name): Path<String>,
) -> Response {
    match state.service.get_room(&name).await {
        Ok(room) => {
            let messages = state
                .service
                .list_messages(&name, 100)
                .await
                .unwrap_or_default();
            Json(json!({
                "name": room.name,
                "members": room.members,
                "status": room.status,
                "messages": messages,
                "recent_messages": messages
            }))
            .into_response()
        }
        Err(_) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": format!("Room '{name}' not found")})),
        )
            .into_response(),
    }
}

pub async fn delete_group(
    State(state): State<MessagesApiState>,
    Path(name): Path<String>,
) -> Response {
    match state.service.delete_room(&name).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        _ => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": format!("Room '{name}' not found")})),
        )
            .into_response(),
    }
}

pub async fn list_messages(
    State(state): State<MessagesApiState>,
    Path(name): Path<String>,
) -> Response {
    match state.service.list_messages(&name, 100).await {
        Ok(messages) => Json(json!({
            "messages": messages,
            "count": messages.len()
        }))
        .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn post_message(
    State(state): State<MessagesApiState>,
    Path(name): Path<String>,
    Json(body): Json<PostMessageRequest>,
) -> Response {
    let params = PostMessageParams {
        sender: body.sender,
        content: body.content,
        intent: body.intent,
        reply_to: body.reply_to,
    };
    match state.service.post_message(&name, params).await {
        Ok(msg) => (StatusCode::CREATED, Json(msg)).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn edit_message(
    State(state): State<MessagesApiState>,
    Path((name, message_id)): Path<(String, String)>,
    Json(body): Json<EditMessageRequest>,
) -> Response {
    match state
        .service
        .edit_message(&name, &message_id, &body.content)
        .await
    {
        Ok(msg) => Json(msg).into_response(),
        Err(_) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "Message not found"})),
        )
            .into_response(),
    }
}

pub async fn delete_message(
    State(state): State<MessagesApiState>,
    Path((name, message_id)): Path<(String, String)>,
) -> Response {
    match state.service.delete_message(&name, &message_id).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        _ => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "Message not found"})),
        )
            .into_response(),
    }
}

pub async fn react_to_message(
    State(state): State<MessagesApiState>,
    Path((name, message_id)): Path<(String, String)>,
    Json(body): Json<ReactionRequest>,
) -> Response {
    match state
        .service
        .react_to_message(&name, &message_id, &body.actor, &body.emoji)
        .await
    {
        Ok(msg) => Json(json!({"reactions": msg.reactions})).into_response(),
        Err(_) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "Message not found"})),
        )
            .into_response(),
    }
}

pub async fn forward_message(
    State(state): State<MessagesApiState>,
    Path((name, message_id)): Path<(String, String)>,
    Json(body): Json<ForwardRequest>,
) -> Response {
    match state
        .service
        .forward_message(
            &name,
            &message_id,
            &body.target_room,
            &body.sender,
            body.content,
        )
        .await
    {
        Ok(msg) => (StatusCode::CREATED, Json(msg)).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn pin_message(
    State(state): State<MessagesApiState>,
    Path((name, message_id)): Path<(String, String)>,
) -> Response {
    match state.service.pin_message(&name, &message_id, true).await {
        Ok(msg) => Json(msg).into_response(),
        Err(_) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "Message not found"})),
        )
            .into_response(),
    }
}

pub async fn unpin_message(
    State(state): State<MessagesApiState>,
    Path((name, message_id)): Path<(String, String)>,
) -> Response {
    match state.service.pin_message(&name, &message_id, false).await {
        Ok(msg) => Json(msg).into_response(),
        Err(_) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "Message not found"})),
        )
            .into_response(),
    }
}

pub async fn list_dm_threads(
    State(state): State<MessagesApiState>,
    Query(query): Query<DmQuery>,
) -> Response {
    let participant = query.participant.as_deref().unwrap_or("operator");
    match state.service.list_dm_threads(participant).await {
        Ok(threads) => Json(json!({
            "threads": threads,
            "count": threads.len()
        }))
        .into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn post_dm(
    State(state): State<MessagesApiState>,
    Json(body): Json<PostDmRequest>,
) -> Response {
    match state
        .service
        .post_dm(&body.sender, &body.recipient, &body.content)
        .await
    {
        Ok(msg) => (StatusCode::CREATED, Json(msg)).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn list_presence(
    State(state): State<MessagesApiState>,
    Path(name): Path<String>,
) -> Response {
    match state.service.list_presence(&name).await {
        Ok(presence) => {
            Json(json!({"presence": presence, "count": presence.len()})).into_response()
        }
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn list_activity(
    State(state): State<MessagesApiState>,
    Path(name): Path<String>,
) -> Response {
    match state.service.list_activity(&name, 100).await {
        Ok(activity) => {
            Json(json!({"activity": activity, "count": activity.len()})).into_response()
        }
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}
