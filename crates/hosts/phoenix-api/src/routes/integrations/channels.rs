use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_agent::{AgentLoop, AgentTurnRequest, RunnerProfile};
use phoenix_channels::adapters::WebhookAdapter;
use phoenix_channels::manager::ChannelPrincipal;
use phoenix_channels::ChannelTarget;
use phoenix_security::identity::Principal;
use phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE;

use crate::AppState;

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

async fn list_channels(State(state): State<AppState>) -> Response {
    phoenix_channels::routes::list_channels(State(to_channel_state(&state))).await
}

async fn channel_health(State(state): State<AppState>, path: Path<String>) -> Response {
    phoenix_channels::routes::channel_health(State(to_channel_state(&state)), path).await
}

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

#[derive(Debug, serde::Deserialize)]
pub struct MessageQuery {
    pub channel: String,
    pub chat_id: String,
    #[serde(default)]
    pub limit: Option<usize>,
}

fn text_of_parts(raw: &str) -> Result<String, String> {
    let parts = serde_json::from_str::<Value>(raw)
        .map_err(|error| format!("stored channel response is invalid JSON: {error}"))?;
    let parts = parts
        .as_array()
        .ok_or_else(|| "stored channel response parts are not an array".to_string())?;
    Ok(parts
        .iter()
        .filter_map(|part| part.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n"))
}

fn channel_reply_idempotency_key(
    thread_id: phoenix_core::ThreadId,
    inbound_key: Option<&str>,
) -> Option<String> {
    inbound_key.map(|key| format!("reply:{thread_id}:{key}"))
}

fn channel_turn_request(
    thread_id: phoenix_core::ThreadId,
    content: &str,
    bot_id: Option<&str>,
) -> AgentTurnRequest {
    AgentTurnRequest {
        thread_id,
        content: content.to_string(),
        owner_id: Some(LOCAL_OWNER_SCOPE.to_string()),
        bot: bot_id.map(str::to_string),
        profile: RunnerProfile::Channel,
        ..AgentTurnRequest::default()
    }
}

#[derive(Debug, serde::Deserialize)]
pub struct SendMessage {
    pub chat_id: String,
    #[serde(default)]
    pub thread_id: Option<String>,
    pub text: String,
    #[serde(default)]
    pub markdown: bool,
}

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

/// The admission principal for a webhook message: the sender plus the chat it
/// arrived in, so a chat allowlist can be enforced.
fn webhook_principal(
    channel_id: &str,
    message: &phoenix_channels::InboundMessage,
) -> ChannelPrincipal {
    ChannelPrincipal {
        channel: channel_id.to_string(),
        sender_id: message.sender_id.clone(),
        display_name: message.sender_name.clone(),
        principal_id: None,
        is_bot: false,
        chat_id: Some(message.chat_id.clone()),
    }
}

async fn webhook_inbound(
    State(state): State<AppState>,
    Path(channel_id): Path<String>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let Some(secret) = crate::routes::parity::channels_ext::channel_webhook_secret(&channel_id)
    else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "no such webhook channel"})),
        )
            .into_response();
    };
    let adapter = WebhookAdapter::new(channel_id.clone(), secret, None);
    let signature = match headers.get(phoenix_channels::adapters::SIGNATURE_HEADER) {
        Some(value) => match value.to_str() {
            Ok(signature) => signature,
            Err(_) => {
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(json!({"error": "the signature is missing or invalid"})),
                )
                    .into_response();
            }
        },
        None => {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({"error": "the signature is missing or invalid"})),
            )
                .into_response();
        }
    };
    if !adapter.verify(&body, signature) {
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
        manager.is_allowed(&channel_id, &webhook_principal(&channel_id, &message))
    };
    if !allowed {
        return (StatusCode::NO_CONTENT, Json(json!({}))).into_response();
    }

    let raw_binding = match state
        .store
        .kv_get(&format!("channel.bot_binding.v1:{channel_id}"))
        .await
    {
        Ok(raw_binding) => raw_binding,
        Err(error) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": format!("could not load channel binding: {error}")})),
            )
                .into_response();
        }
    };
    let binding: Option<crate::routes::parity::channels_ext::ChannelBotBinding> = match raw_binding
    {
        Some(raw) => match serde_json::from_str(&raw) {
            Ok(binding) => Some(binding),
            Err(error) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({"error": format!("stored channel binding is invalid: {error}")})),
                )
                    .into_response();
            }
        },
        None => None,
    };

    let bound_thread = match binding
        .as_ref()
        .and_then(|binding| binding.default_thread_id.as_deref())
    {
        Some(raw) => match raw.parse::<phoenix_core::ThreadId>() {
            Ok(thread_id) => Some(thread_id),
            Err(error) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({"error": format!("stored channel thread id is invalid: {error}")})),
                )
                    .into_response();
            }
        },
        None => None,
    };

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
        if let Err(error) = manager.record_inbound(&message, thread_id).await {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(
                    json!({"error": format!("could not persist inbound channel message: {error}")}),
                ),
            )
                .into_response();
        }
    }

    let bound_bot = match binding
        .as_ref()
        .and_then(|binding| binding.bot_id.as_deref())
    {
        Some(bot_id) => match state.bots().get_bot(bot_id).await {
            Ok(Some(bot)) => Some(bot),
            Ok(None) => {
                return (
                    StatusCode::CONFLICT,
                    Json(json!({"error": "the configured channel bot no longer exists"})),
                )
                    .into_response();
            }
            Err(error) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({"error": format!("could not load the configured channel bot: {error}")})),
                )
                    .into_response();
            }
        },
        None => None,
    };

    if let Some(ref bot) = bound_bot {
        let payload = json!({
            "channel": channel_id,
            "chat_id": message.chat_id,
            "thread_id": thread_id.to_string(),
        });
        let topic = format!("channel:{channel_id}");
        if let Err(error) = state
            .store
            .send_agent_message(phoenix_storage_surrealdb::AgentMessageDraft {
                swarm_id: None,
                topic: Some(topic.as_str()),
                from_bot: &message.sender_id,
                to_bot: Some(bot.name.as_str()),
                kind: Some("channel_inbound"),
                content: &message.text,
                payload: Some(&payload),
                correlation_id: None,
            })
            .await
        {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": format!("could not record channel agent message: {error}")})),
            )
                .into_response();
        }
    }

    let trimmed = message.text.trim();
    let reply = if let Some(cmd_line) = trimmed.strip_prefix('/') {
        let command_text = cmd_line.trim();
        let (raw_name, raw_args) = match command_text.find(char::is_whitespace) {
            Some(separator) => (&command_text[..separator], command_text[separator..].trim()),
            None => (command_text, ""),
        };
        let raw_name = raw_name.to_ascii_lowercase();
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
                    let remapped =
                        crate::routes::command_handlers::remapped_arguments(&raw_name, raw_args);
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
                    let status = resp.status();
                    match axum::body::to_bytes(resp.into_body(), 256 * 1024).await {
                        Ok(bytes) => match serde_json::from_slice::<Value>(&bytes) {
                            Ok(value) => value
                                .get("output")
                                .and_then(Value::as_str)
                                .map(str::to_string)
                                .unwrap_or_else(|| {
                                    format!("Command returned no output (HTTP {status}).")
                                }),
                            Err(error) => {
                                format!("Command returned an invalid response body: {error}")
                            }
                        },
                        Err(error) => format!("Could not read the command response: {error}"),
                    }
                } else {
                    let prompt = if raw_args.is_empty() {
                        cmd.prompt.clone()
                    } else {
                        format!(
                            "{}\n\nOperator-provided command input:\n{raw_args}",
                            cmd.prompt
                        )
                    };
                    let request = channel_turn_request(
                        thread_id,
                        &prompt,
                        bound_bot.as_ref().map(|bot| bot.id.as_str()),
                    );
                    match AgentLoop::execute_turn(&state.agent, request).await {
                        Ok(output) => match text_of_parts(&output.parts) {
                            Ok(text) => text,
                            Err(error) => format!("The turn response could not be read: {error}"),
                        },
                        Err(error) => format!("The turn failed: {error}"),
                    }
                }
            } else {
                format!("Unknown command: /{raw_name}")
            }
        }
    } else {
        let prompt = if let Some(ref bot) = bound_bot {
            format!("[Bot: {} ({})]\n{}", bot.name, bot.role, message.text)
        } else {
            message.text.clone()
        };
        let request = channel_turn_request(
            thread_id,
            &prompt,
            bound_bot.as_ref().map(|bot| bot.id.as_str()),
        );
        let run = AgentLoop::execute_turn(&state.agent, request).await;
        match &run {
            Ok(output) => match text_of_parts(&output.parts) {
                Ok(text) => text,
                Err(error) => format!("The turn response could not be read: {error}"),
            },
            Err(error) => format!("The turn failed: {error}"),
        }
    };
    let target = ChannelTarget::new(channel_id.clone(), message.chat_id.clone());
    let reply_idempotency_key =
        channel_reply_idempotency_key(thread_id, message.idempotency_key.as_deref());
    {
        let manager = state.channels.read().await;
        if let Err(error) = manager
            .enqueue(
                &target,
                &phoenix_channels::OutboundMessage::Text {
                    text: reply.clone(),
                },
                reply_idempotency_key.as_deref(),
            )
            .await
        {
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({"error": format!("could not queue channel reply: {error}")})),
            )
                .into_response();
        }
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
    use phoenix_channels::{ChannelConfig, ChannelManager};

    #[test]
    fn channel_turn_envelope_keeps_local_owner_bot_and_channel_profile() {
        let thread_id = phoenix_core::ThreadId::new();
        let request = channel_turn_request(thread_id, "hello", Some("bot-7"));

        assert_eq!(request.thread_id, thread_id);
        assert_eq!(request.content, "hello");
        assert_eq!(request.owner_id.as_deref(), Some(LOCAL_OWNER_SCOPE));
        assert_eq!(request.bot.as_deref(), Some("bot-7"));
        assert_eq!(request.profile, RunnerProfile::Channel);
    }

    #[test]
    fn channel_replies_only_deduplicate_when_the_inbound_message_has_an_id() {
        let thread_id = phoenix_core::ThreadId::new();

        assert_eq!(channel_reply_idempotency_key(thread_id, None), None);
        assert_eq!(
            channel_reply_idempotency_key(thread_id, Some("telegram:42")),
            Some(format!("reply:{thread_id}:telegram:42"))
        );
    }

    #[test]
    fn channel_command_auth_splits_admin_and_regular_users() {
        let binding = ChannelBotBinding {
            channel: "telegram".into(),
            bot_id: Some("bot-1".into()),
            default_thread_id: None,
            admin_principals: vec!["admin-42".into()],
            user_allowed_commands: vec!["help".into(), "bots".into()],
            allowed_users: None,
            allowed_chats: None,
            callback_url: None,
            updated_at: String::new(),
        };
        assert!(authorize_channel_command("user-1", "help", Some(&binding)));
        assert!(authorize_channel_command("user-1", "bots", Some(&binding)));
        assert!(!authorize_channel_command(
            "user-1",
            "fleet:pause",
            Some(&binding)
        ));
        assert!(!authorize_channel_command(
            "user-1",
            "bot:delete",
            Some(&binding)
        ));
        assert!(authorize_channel_command(
            "admin-42",
            "fleet:pause",
            Some(&binding)
        ));
        assert!(authorize_channel_command(
            "admin-42",
            "bot:delete",
            Some(&binding)
        ));
    }

    #[test]
    fn a_family_entry_covers_every_command_in_that_family() {
        let binding = ChannelBotBinding {
            channel: "telegram".into(),
            bot_id: Some("bot-1".into()),
            default_thread_id: None,
            admin_principals: vec![],
            user_allowed_commands: vec!["card".into()],
            allowed_users: None,
            allowed_chats: None,
            callback_url: None,
            updated_at: String::new(),
        };
        assert!(authorize_channel_command(
            "user-1",
            "card:create",
            Some(&binding)
        ));
        assert!(authorize_channel_command(
            "user-1",
            "card:move",
            Some(&binding)
        ));
        assert!(authorize_channel_command(
            "user-1",
            "card:done",
            Some(&binding)
        ));
        assert!(!authorize_channel_command(
            "user-1",
            "fleet:pause",
            Some(&binding)
        ));
        assert!(!authorize_channel_command(
            "user-1",
            "bot:delete",
            Some(&binding)
        ));
    }

    #[test]
    fn the_default_allow_list_covers_the_kanban_family() {
        let defaults = crate::routes::parity::channels_ext::default_user_allowed_commands();
        for command in ["card:create", "card:move", "card:list", "card:done"] {
            assert!(
                crate::routes::parity::channels_ext::command_matches_allow_list(&defaults, command),
                "`{command}` must be allowed by default, or a kanban bot in a chat can do nothing"
            );
        }
    }

    fn inbound_from(chat_id: &str) -> phoenix_channels::InboundMessage {
        phoenix_channels::InboundMessage {
            channel: "webhook".into(),
            chat_id: chat_id.into(),
            thread_id: None,
            message_id: None,
            sender_id: "sender-1".into(),
            sender_name: None,
            text: "hello".into(),
            media_kind: None,
            media_ref: None,
            mentioned_bot: false,
            is_direct: true,
            idempotency_key: None,
        }
    }

    #[test]
    fn the_webhook_principal_carries_the_message_chat_id() {
        let principal = webhook_principal("webhook", &inbound_from("chat-42"));
        assert_eq!(principal.chat_id.as_deref(), Some("chat-42"));
    }

    #[test]
    fn a_chat_only_allowlist_refuses_a_webhook_from_an_unlisted_chat() {
        let mut manager = ChannelManager::new(
            phoenix_storage_surrealdb::Store::new(std::path::Path::new(":memory:"))
                .expect("an isolated store"),
        );
        manager.set_config(
            "webhook",
            ChannelConfig {
                enabled: true,
                allowed_users: Vec::new(),
                allowed_chats: vec!["chat-42".into()],
                ..ChannelConfig::default()
            },
        );
        assert!(manager.is_allowed(
            "webhook",
            &webhook_principal("webhook", &inbound_from("chat-42"))
        ));
        assert!(!manager.is_allowed(
            "webhook",
            &webhook_principal("webhook", &inbound_from("another-chat"))
        ));
    }
}
