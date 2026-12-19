use axum::{
    extract::{FromRequestParts, Path, Query, State},
    http::{request::Parts as RequestParts, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use phoenix_core::PhoenixError;
use phoenix_security::identity::Principal;
use serde::Deserialize;
use serde_json::json;
use std::convert::Infallible;
use std::sync::Arc;

use crate::services::{MessagesService, PostMessageParams};

#[derive(Clone)]
pub struct MessagesApiState {
    pub service: Arc<MessagesService>,
}

/// The authenticated caller, read from the request extensions the host auth
/// middleware populates.
///
/// This mirrors `phoenix_api_kernel`'s `Principal` extractor: a missing
/// principal is anonymous, never a 500. The handlers still resolve the owner
/// themselves, so an anonymous caller only reaches the install scope.
pub struct Caller(pub Principal);

impl FromRequestParts<MessagesApiState> for Caller {
    type Rejection = Infallible;

    async fn from_request_parts(
        parts: &mut RequestParts,
        _state: &MessagesApiState,
    ) -> Result<Self, Self::Rejection> {
        Ok(Self(
            parts
                .extensions
                .get::<Principal>()
                .cloned()
                .unwrap_or_else(Principal::anonymous),
        ))
    }
}

/// Resolve the request's tenant and return the service bound to it.
///
/// Owning principals (sessions, personal access tokens) are scoped to their own
/// id; every other principal gets the install's local owner scope, the same
/// mapping the host middleware applies (`memory_owner_for_principal`). Without
/// this, every caller shares the one store the server was started with.
fn scoped_service(state: &MessagesApiState, principal: &Principal) -> Arc<MessagesService> {
    let owner = if principal.can_own_resources() {
        principal.id.to_string()
    } else {
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE.to_string()
    };
    state.service.scoped_to(&owner)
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
    /// Client retry key: a retried request must not start a second bot run.
    #[serde(default)]
    pub idempotency_key: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct MentionPreviewRequest {
    pub sender: String,
    pub content: String,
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
        "version": env!("CARGO_PKG_VERSION"),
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

pub async fn list_groups(
    State(state): State<MessagesApiState>,
    caller: Caller,
) -> Response {
    let service = scoped_service(&state, &caller.0);
    match service.list_rooms().await {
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
    caller: Caller,
    Json(body): Json<CreateRoomRequest>,
) -> Response {
    let service = scoped_service(&state, &caller.0);
    match service.create_room(&body.name, body.members).await {
        Ok(room) => (StatusCode::CREATED, Json(room)).into_response(),
        Err(err @ PhoenixError::Conflict(_)) => (
            StatusCode::CONFLICT,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn get_group(
    State(state): State<MessagesApiState>,
    caller: Caller,
    Path(name): Path<String>,
) -> Response {
    let service = scoped_service(&state, &caller.0);
    match service.get_room(&name).await {
        Ok(room) => match service.room_transcript(&name, 100).await {
            Ok(transcript) => Json(json!({
                "name": room.name,
                "members": room.members,
                "roles": room.roles,
                "status": room.status,
                "messages": &transcript.messages,
                "recent_messages": &transcript.messages,
                "notices": &transcript.notices
            }))
            .into_response(),
            // A failed read is reported, never shown as an empty room.
            Err(err) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": err.to_string()})),
            )
                .into_response(),
        },
        Err(_) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": format!("Room '{name}' not found")})),
        )
            .into_response(),
    }
}

/// Resolution preview for a message's mentions: who would answer, which roles
/// resolve (and to whom), and what named nobody.
pub async fn preview_mentions(
    State(state): State<MessagesApiState>,
    caller: Caller,
    Path(name): Path<String>,
    Json(body): Json<MentionPreviewRequest>,
) -> Response {
    let service = scoped_service(&state, &caller.0);
    match service
        .preview_mentions(&name, &body.sender, &body.content)
        .await
    {
        Ok(plan) => Json(plan).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": err.to_string()})),
        )
            .into_response(),
    }
}

pub async fn delete_group(
    State(state): State<MessagesApiState>,
    caller: Caller,
    Path(name): Path<String>,
) -> Response {
    let service = scoped_service(&state, &caller.0);
    match service.delete_room(&name).await {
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
    caller: Caller,
    Path(name): Path<String>,
) -> Response {
    let service = scoped_service(&state, &caller.0);
    match service.list_messages(&name, 100).await {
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
    caller: Caller,
    Path(name): Path<String>,
    Json(body): Json<PostMessageRequest>,
) -> Response {
    let service = scoped_service(&state, &caller.0);
    let params = PostMessageParams {
        sender: body.sender,
        content: body.content,
        intent: body.intent,
        reply_to: body.reply_to,
        idempotency_key: body.idempotency_key,
    };
    match service.post_message(&name, params).await {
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
    caller: Caller,
    Path((name, message_id)): Path<(String, String)>,
    Json(body): Json<EditMessageRequest>,
) -> Response {
    let service = scoped_service(&state, &caller.0);
    match service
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
    caller: Caller,
    Path((name, message_id)): Path<(String, String)>,
) -> Response {
    let service = scoped_service(&state, &caller.0);
    match service.delete_message(&name, &message_id).await {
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
    caller: Caller,
    Path((name, message_id)): Path<(String, String)>,
    Json(body): Json<ReactionRequest>,
) -> Response {
    let service = scoped_service(&state, &caller.0);
    match service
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
    caller: Caller,
    Path((name, message_id)): Path<(String, String)>,
    Json(body): Json<ForwardRequest>,
) -> Response {
    let service = scoped_service(&state, &caller.0);
    match service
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
    caller: Caller,
    Path((name, message_id)): Path<(String, String)>,
) -> Response {
    let service = scoped_service(&state, &caller.0);
    match service.pin_message(&name, &message_id, true).await {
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
    caller: Caller,
    Path((name, message_id)): Path<(String, String)>,
) -> Response {
    let service = scoped_service(&state, &caller.0);
    match service.pin_message(&name, &message_id, false).await {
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
    caller: Caller,
    Query(query): Query<DmQuery>,
) -> Response {
    let service = scoped_service(&state, &caller.0);
    let participant = query.participant.as_deref().unwrap_or("operator");
    match service.list_dm_threads(participant).await {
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
    caller: Caller,
    Json(body): Json<PostDmRequest>,
) -> Response {
    let service = scoped_service(&state, &caller.0);
    match service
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
    caller: Caller,
    Path(name): Path<String>,
) -> Response {
    let service = scoped_service(&state, &caller.0);
    match service.list_presence(&name).await {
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
    caller: Caller,
    Path(name): Path<String>,
) -> Response {
    let service = scoped_service(&state, &caller.0);
    match service.list_activity(&name, 100).await {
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
