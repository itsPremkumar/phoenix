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
use phoenix_channels::manager::ChannelPrincipal;
use phoenix_channels::ChannelTarget;
use phoenix_security::identity::Principal;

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

fn to_channel_state(state: &AppState) -> phoenix_channels::routes::ChannelRouteState {
    phoenix_channels::routes::ChannelRouteState {
        manager: state.channels.clone(),
    }
}

/// The configured channels and their health, delegated to phoenix-channels.
async fn list_channels(State(state): State<AppState>) -> Response {
    phoenix_channels::routes::list_channels(State(to_channel_state(&state))).await
}

/// The health of one channel, delegated to phoenix-channels.
async fn channel_health(State(state): State<AppState>, path: Path<String>) -> Response {
    phoenix_channels::routes::channel_health(State(to_channel_state(&state)), path).await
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
    // `PHOENIX_WEBHOOK_SECRET`. The adapter that posts replies back reads the
    // same secret, so both sides of the conversation sign with one value.
    let Some(secret) = crate::routes::parity::channels_ext::channel_webhook_secret(&channel_id)
    else {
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

    let binding: Option<crate::routes::parity::channels_ext::ChannelBotBinding> = state
        .store
        .kv_get(&format!("channel.bot_binding.v1:{channel_id}"))
        .await
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok());

    let bound_thread = binding
        .as_ref()
        .and_then(|b| b.default_thread_id.as_deref())
        .and_then(|raw| raw.parse::<phoenix_core::ThreadId>().ok());

    let thread_id = if let Some(tid) = bound_thread {
        tid
    } else {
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

    let bound_bot = if let Some(bot_id) = binding.as_ref().and_then(|b| b.bot_id.as_deref()) {
        state.bots().get_bot(bot_id).await.ok().flatten()
    } else {
        None
    };

    if let Some(ref bot) = bound_bot {
        // The inbound text is recorded on the bot's own message row so the
        // message survives a restart and shows up in the bot's inbox, not just
        // in the channel transcript.
        let payload = json!({
            "channel": channel_id,
            "chat_id": message.chat_id,
            "thread_id": thread_id.to_string(),
        });
        let _ = state
            .store
            .send_agent_message(
                None,
                Some(&format!("channel:{channel_id}")),
                &message.sender_id,
                Some(&bot.name),
                Some("channel_inbound"),
                &message.text,
                Some(&payload),
                None,
            )
            .await;
    }

    let trimmed = message.text.trim();
    let reply = if let Some(cmd_line) = trimmed.strip_prefix('/') {
        let mut words = cmd_line.trim().splitn(2, char::is_whitespace);
        let raw_name = words.next().unwrap_or_default().to_ascii_lowercase();
        let raw_args = words.next().unwrap_or_default().trim();
        let canonical = crate::routes::command_handlers::canonical_name(&raw_name, raw_args);
        if !authorize_channel_command(&message.sender_id, &canonical, binding.as_ref()) {
            format!("Command '/{canonical}' is not permitted for your channel role.")
        } else {
            let catalog = phoenix_memory::brain::CommandCatalog::builtin()
                .merge(crate::routes::command_handlers::alpha_system_catalog());
            if let Some(cmd) = catalog.commands.iter().find(|c| {
                c.name.eq_ignore_ascii_case(&canonical)
                    || c.aliases.iter().any(|a| a.eq_ignore_ascii_case(&canonical))
            }) {
                if cmd.review_gate {
                    format!("/{canonical} requires human approval and cannot run from a channel.")
                } else if cmd.action == phoenix_memory::brain::CommandAction::System
                    && crate::routes::command_handlers::has_handler(cmd)
                {
                    let remapped = crate::routes::command_handlers::remapped_arguments(&raw_name, raw_args);
                    let ctx = json!({
                        "thread_id": thread_id.to_string(),
                        "channel": channel_id,
                        "bot_id": bound_bot.as_ref().map(|b| b.id.as_str()),
                        "bot_name": bound_bot.as_ref().map(|b| b.name.as_str()),
                    });
                    let resp = crate::routes::command_handlers::execute(
                        &state,
                        &Principal::anonymous(),
                        cmd,
                        &remapped,
                        Some(&ctx),
                    )
                    .await;
                    match axum::body::to_bytes(resp.into_body(), 256 * 1024).await {
                        Ok(bytes) => serde_json::from_slice::<Value>(&bytes)
                            .ok()
                            .and_then(|v| v.get("output").and_then(Value::as_str).map(str::to_string))
                            .unwrap_or_else(|| "Command executed.".to_string()),
                        Err(_) => "Command executed.".to_string(),
                    }
                } else {
                    let prompt = if raw_args.is_empty() {
                        cmd.prompt.clone()
                    } else {
                        format!("{}\n\nOperator-provided command input:\n{raw_args}", cmd.prompt)
                    };
                    match state.agent.clone().execute_turn(thread_id, &prompt).await {
                        Ok(row) => text_of(&row),
                        Err(error) => format!("The turn failed: {error}"),
                    }
                }
            } else {
                format!("Unknown command: /{raw_name}")
            }
        }
    } else {
        let prompt = if let Some(ref bot) = bound_bot {
            format!(
                "[Bot: {} ({})]\n{}",
                bot.name,
                bot.role,
                message.text
            )
        } else {
            message.text.clone()
        };
        let agent = state.agent.clone();
        let run = agent.execute_turn(thread_id, &prompt).await;
        match &run {
            Ok(row) => text_of(row),
            Err(error) => format!("The turn failed: {error}"),
        }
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
    Json(json!({
        "thread_id": thread_id.to_string(),
        "bot_id": bound_bot.as_ref().map(|b| b.id.as_str()),
        "reply": reply,
    }))
    .into_response()
}

/// Enforce the two-tier IM slash-command permission split (Admins vs. regular
/// users restricted to `user_allowed_commands`).
pub(crate) fn authorize_channel_command(
    sender_id: &str,
    canonical_command: &str,
    binding: Option<&crate::routes::parity::channels_ext::ChannelBotBinding>,
) -> bool {
    let Some(binding) = binding else {
        return crate::routes::parity::channels_ext::default_user_allowed_commands()
            .iter()
            .any(|c| c.eq_ignore_ascii_case(canonical_command));
    };
    if binding
        .admin_principals
        .iter()
        .any(|admin| admin == sender_id)
    {
        return true;
    }
    let allowed = if binding.user_allowed_commands.is_empty() {
        crate::routes::parity::channels_ext::default_user_allowed_commands()
    } else {
        binding.user_allowed_commands.clone()
    };
    crate::routes::parity::channels_ext::command_matches_allow_list(&allowed, canonical_command)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routes::parity::channels_ext::ChannelBotBinding;

    #[test]
    fn channel_command_auth_splits_admin_and_regular_users() {
        let binding = ChannelBotBinding {
            channel: "telegram".into(),
            bot_id: Some("bot-1".into()),
            default_thread_id: None,
            admin_principals: vec!["admin-42".into()],
            user_allowed_commands: vec!["help".into(), "bots".into()],
            allowed_users: vec![],
            allowed_chats: vec![],
            callback_url: None,
            updated_at: String::new(),
        };
        assert!(authorize_channel_command("user-1", "help", Some(&binding)));
        assert!(authorize_channel_command("user-1", "bots", Some(&binding)));
        assert!(!authorize_channel_command("user-1", "fleet:pause", Some(&binding)));
        assert!(!authorize_channel_command("user-1", "bot:delete", Some(&binding)));
        assert!(authorize_channel_command("admin-42", "fleet:pause", Some(&binding)));
        assert!(authorize_channel_command("admin-42", "bot:delete", Some(&binding)));
    }

    #[test]
    fn a_family_entry_covers_every_command_in_that_family() {
        let binding = ChannelBotBinding {
            channel: "telegram".into(),
            bot_id: Some("bot-1".into()),
            default_thread_id: None,
            admin_principals: vec![],
            user_allowed_commands: vec!["card".into()],
            allowed_users: vec![],
            allowed_chats: vec![],
            callback_url: None,
            updated_at: String::new(),
        };
        // The kanban family is what a kanban bot is for: "card" covers every
        // card command, and it does not open the rest of the catalogue.
        assert!(authorize_channel_command("user-1", "card:create", Some(&binding)));
        assert!(authorize_channel_command("user-1", "card:move", Some(&binding)));
        assert!(authorize_channel_command("user-1", "card:done", Some(&binding)));
        assert!(!authorize_channel_command("user-1", "fleet:pause", Some(&binding)));
        assert!(!authorize_channel_command("user-1", "bot:delete", Some(&binding)));
    }

    #[test]
    fn the_default_allow_list_covers_the_kanban_family() {
        let defaults = crate::routes::parity::channels_ext::default_user_allowed_commands();
        for command in ["card:create", "card:move", "card:list", "card:done"] {
            assert!(
                crate::routes::parity::channels_ext::command_matches_allow_list(
                    &defaults,
                    command
                ),
                "`{command}` must be allowed by default, or a kanban bot in a chat can do nothing"
            );
        }
    }
}
