//! The channel routes.
//!
//! A channel is a way for a person to reach the agent when they are not in the browser.
//! The routes manage the channels, report their health, and — for the generic webhook
//! channel — accept an incoming message.
//!
//! The webhook route is the one that does work: it takes a signed request, resolves the
//! chat's thread, and starts a turn. Everything else is inspection.

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_channels::adapters::WebhookAdapter;
use phoenix_channels::manager::{ChannelConfig, ChannelPrincipal};
use phoenix_channels::ChannelTarget;

use crate::AppState;

/// The channel routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/channels", get(list_channels))
        .route("/api/channels/", get(list_channels))
        .route("/api/channels/bindings", get(list_bindings))
        .route("/api/channels/messages", get(list_messages))
        .route("/api/channels/{channel_id}/health", get(channel_health))
        .route("/api/channels/{channel_id}/send", post(send_message))
        .route("/api/channels/webhook/{channel_id}", post(webhook_inbound))
}

/// The configured channels and their health.
async fn list_channels(State(state): State<AppState>) -> Response {
    let manager = state.channels.read().await;
    let health = manager.health().await;
    let mut rows = Vec::new();
    for (id, status) in health {
        let config = manager.config(&id);
        rows.push(json!({
            "id": id,
            "state": status.as_str(),
            "enabled": config.map(|config| config.enabled).unwrap_or(false),
            "respond_to": config.and_then(|config| config.respond_to.clone()),
            "allowed_users": config.map(|config| config.allowed_users.len()).unwrap_or(0),
        }));
    }
    Json(json!({"channels": rows, "count": rows.len()})).into_response()
}

/// The health of one channel.
async fn channel_health(State(state): State<AppState>, Path(channel_id): Path<String>) -> Response {
    let manager = state.channels.read().await;
    match manager.adapter(&channel_id) {
        Some(adapter) => {
            let health = adapter.health().await;
            Json(json!({"id": channel_id, "state": health.as_str()})).into_response()
        }
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "no such channel"})),
        )
            .into_response(),
    }
}

/// The chat-to-thread bindings.
async fn list_bindings(State(state): State<AppState>) -> Response {
    match state.store.list_channel_bindings().await {
        Ok(bindings) => Json(json!({
            "bindings": bindings.iter().map(|binding| json!({
                "channel": binding.channel,
                "chat_id": binding.chat_id,
                "thread_id": binding.thread_id,
                "principal_id": binding.principal_id,
                "label": binding.label,
                "active": binding.active,
                "created_at": binding.created_at,
            })).collect::<Vec<_>>(),
            "count": bindings.len(),
        }))
        .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

/// The messages of a chat.
async fn list_messages(
    State(state): State<AppState>,
    axum::extract::Query(query): axum::extract::Query<MessageQuery>,
) -> Response {
    if query.channel.trim().is_empty() || query.chat_id.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "`channel` and `chat_id` are required"})),
        )
            .into_response();
    }
    match state
        .store
        .list_channel_messages(&query.channel, &query.chat_id, query.limit.unwrap_or(200))
        .await
    {
        Ok(messages) => Json(json!({
            "messages": messages.iter().map(|message| json!({
                "id": message.id,
                "direction": message.direction,
                "thread_id": message.thread_id,
                "body": message.body,
                "media_kind": message.media_kind,
                "status": message.status,
                "error": message.error,
                "created_at": message.created_at,
                "sent_at": message.sent_at,
            })).collect::<Vec<_>>(),
            "count": messages.len(),
        }))
        .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

/// The query of `GET /api/channels/messages`.
#[derive(Debug, serde::Deserialize)]
pub struct MessageQuery {
    pub channel: String,
    pub chat_id: String,
    #[serde(default)]
    pub limit: Option<usize>,
}

/// The text of a message row.
///
/// The parts are stored as a JSON array of content parts, so the text is the
/// concatenation of the text parts.
fn text_of(row: &phoenix_storage_surrealdb::MessageRow) -> String {
    let Ok(parts) = serde_json::from_str::<Value>(&row.parts) else {
        return String::new();
    };
    let Some(parts) = parts.as_array() else {
        return String::new();
    };
    parts
        .iter()
        .filter_map(|part| part.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The body of `POST /api/channels/{channel_id}/send`.
#[derive(Debug, serde::Deserialize)]
pub struct SendMessage {
    pub chat_id: String,
    #[serde(default)]
    pub thread_id: Option<String>,
    pub text: String,
    #[serde(default)]
    pub markdown: bool,
}

/// Send a message to a chat.
async fn send_message(
    State(state): State<AppState>,
    Path(channel_id): Path<String>,
    Json(body): Json<SendMessage>,
) -> Response {
    let manager = state.channels.read().await;
    let target = ChannelTarget {
        channel: channel_id.clone(),
        chat_id: body.chat_id.clone(),
        thread_id: body.thread_id.clone(),
    };
    let message = if body.markdown {
        phoenix_channels::OutboundMessage::Markdown { text: body.text }
    } else {
        phoenix_channels::OutboundMessage::Text { text: body.text }
    };
    match manager.deliver(&target, &message).await {
        Ok(receipt) => {
            Json(json!({"delivered": true, "message_id": receipt.message_id})).into_response()
        }
        Err(error) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

/// Accept an inbound webhook message and run it as a turn.
async fn webhook_inbound(
    State(state): State<AppState>,
    Path(channel_id): Path<String>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    // The webhook secret is operator-provided per channel through the environment:
    // `PHOENIX_WEBHOOK_SECRET_<CHANNEL>` when set, otherwise the shared
    // `PHOENIX_WEBHOOK_SECRET`.
    let channel_key = format!(
        "PHOENIX_WEBHOOK_SECRET_{}",
        channel_id.to_uppercase().replace('-', "_")
    );
    let secret = std::env::var(&channel_key)
        .ok()
        .or_else(|| std::env::var("PHOENIX_WEBHOOK_SECRET").ok())
        .filter(|secret| !secret.is_empty());
    let Some(secret) = secret else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "no such webhook channel"})),
        )
            .into_response();
    };
    let adapter = WebhookAdapter::new(channel_id.clone(), secret, None);
    let signature = headers
        .get(phoenix_channels::adapters::SIGNATURE_HEADER)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if !adapter.verify(&body, signature) {
        // The signature is checked before the body is read, so a stranger cannot make
        // the agent do work.
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "the signature is missing or wrong"})),
        )
            .into_response();
    }
    let payload: Value = match serde_json::from_slice(&body) {
        Ok(payload) => payload,
        Err(error) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": format!("the body is not JSON: {error}")})),
            )
                .into_response();
        }
    };
    let Some(message) = phoenix_channels::adapters::parse_body(&channel_id, &payload) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "the body needs a `chat_id`"})),
        )
            .into_response();
    };

    let allowed = {
        let manager = state.channels.read().await;
        manager.is_allowed(
            &channel_id,
            &ChannelPrincipal {
                channel: channel_id.clone(),
                sender_id: message.sender_id.clone(),
                display_name: message.sender_name.clone(),
                principal_id: None,
                is_bot: false,
            },
        )
    };
    if !allowed {
        // A rejection notice is an oracle: it tells a stranger the bot is there.
        return (StatusCode::NO_CONTENT, Json(json!({}))).into_response();
    }

    let thread_id = {
        let manager = state.channels.read().await;
        match manager
            .resolve_thread(&channel_id, &message.chat_id, "Channel conversation")
            .await
        {
            Ok(thread_id) => thread_id,
            Err(error) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({"error": error.to_string()})),
                )
                    .into_response();
            }
        }
    };
    {
        let manager = state.channels.read().await;
        let _ = manager.record_inbound(&message, thread_id).await;
    }
    let agent = state.agent.clone();
    let run = agent.execute_turn(thread_id, &message.text).await;
    let reply = match &run {
        Ok(row) => text_of(row),
        Err(error) => format!("The turn failed: {error}"),
    };
    let target = ChannelTarget::new(channel_id.clone(), message.chat_id.clone());
    {
        let manager = state.channels.read().await;
        let _ = manager
            .enqueue(
                &target,
                &phoenix_channels::OutboundMessage::Text {
                    text: reply.clone(),
                },
                Some(&format!(
                    "reply:{}:{}",
                    thread_id,
                    message.idempotency_key.unwrap_or_default()
                )),
            )
            .await;
        // The reply is queued, so it must also be delivered here: nothing else in
        // the process flushes the outbox, and a queued reply that is never sent is
        // indistinguishable from a dropped one. A failure stays in the outbox with
        // its error for the retry path, and is logged rather than hidden.
        if let Err(error) = manager.flush_outbox().await {
            tracing::warn!(%error, %channel_id, "channel reply was queued but could not be delivered");
        }
    }
    Json(json!({"thread_id": thread_id.to_string(), "reply": reply})).into_response()
}
