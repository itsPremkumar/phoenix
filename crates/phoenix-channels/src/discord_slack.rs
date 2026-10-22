//! The Discord and Slack adapters.
//!
//! Both are **polling** adapters. A gateway (Discord) or a socket (Slack) would deliver
//! the events as they happen, and both would be more responsive; both are also a great
//! deal of protocol, and a protocol that is subtly wrong fails *quietly* — the bot simply
//! never answers. Polling is dull and it is honest: the messages that arrive are the
//! messages that are there.
//!
//! The cost of polling is latency and a rate limit, and both are handled: the poll
//! interval is bounded, and the responses carry the identifiers the next poll compares
//! against, so a message is delivered once.
//!
//! # The Discord adapter
//!
//! `GET /channels/{channel_id}/messages` returns the most recent messages, newest
//! first. The adapter remembers the highest message id it has seen and only reports the
//! ones above it.
//!
//! # The Slack adapter
//!
//! `GET /conversations.history` returns the most recent messages of a conversation. The
//! adapter remembers the timestamp of the newest one and only reports the ones after it.

use async_trait::async_trait;
use phoenix_core::Result;
use serde_json::{json, Value};

use crate::manager::{ChannelAdapter, ChannelError, ChannelHealth, ChannelTarget};
use crate::{DeliveryReceipt, InboundMessage, OutboundMessage};

/// The Discord adapter.
pub struct DiscordAdapter {
    client: reqwest::Client,
    token: String,
    /// The channels to watch.
    channels: Vec<String>,
    /// The newest message id seen per channel.
    last_seen: std::sync::Mutex<std::collections::HashMap<String, String>>,
}

impl DiscordAdapter {
    /// An adapter that watches the given channels.
    pub fn new(token: impl Into<String>, channels: Vec<String>) -> Self {
        Self {
            client: reqwest::Client::new(),
            token: token.into(),
            channels,
            last_seen: std::sync::Mutex::new(std::collections::HashMap::new()),
        }
    }

    /// The API URL of a path.
    fn api(&self, path: &str) -> String {
        format!("https://discord.com/api/v10{path}")
    }

    /// The messages of a channel that have not been seen.
    async fn channel_messages(&self, channel_id: &str) -> Result<Vec<Value>, ChannelError> {
        let url = self.api(&format!(
            "/channels/{channel_id}/messages?limit=20"
        ));
        let response = self
            .client
            .get(url)
            .header("authorization", format!("Bot {}", self.token))
            .send()
            .await
            .map_err(|error| ChannelError::Unreachable("discord".into(), error.to_string()))?;
        if !response.status().is_success() {
            return Err(ChannelError::Refused {
                channel: "discord".into(),
                reason: format!("the API answered {}", response.status()),
            });
        }
        let payload: Value = response
            .json()
            .await
            .map_err(|error| ChannelError::Other(format!("discord: {error}")))?;
        Ok(payload.as_array().cloned().unwrap_or_default())
    }
}

#[async_trait]
impl ChannelAdapter for DiscordAdapter {
    fn id(&self) -> &'static str {
        "discord"
    }

    fn display_name(&self) -> &'static str {
        "Discord"
    }

    async fn health(&self) -> ChannelHealth {
        if self.token.trim().is_empty() {
            return ChannelHealth::Unavailable {
                reason: "the channel has no bot token".into(),
            };
        }
        ChannelHealth::Ok
    }

    fn supports_polling(&self) -> bool {
        true
    }

    async fn poll(&self) -> Result<Vec<InboundMessage>, ChannelError> {
        let mut messages = Vec::new();
        for channel_id in &self.channels {
            let entries = self.channel_messages(channel_id).await?;
            // The API returns the newest first, so the oldest unseen message is the last
            // one above the watermark.
            let mut ordered = entries;
            ordered.reverse();
            for entry in ordered {
                let Some(id) = entry.get("id").and_then(Value::as_str) else {
                    continue;
                };
                let mut seen = self
                    .last_seen
                    .lock()
                    .map_err(|_| ChannelError::Other("the discord state lock was poisoned".into()))?;
                if let Some(watermark) = seen.get(channel_id) {
                    if id <= watermark.as_str() {
                        continue;
                    }
                }
                seen.insert(channel_id.clone(), id.to_string());
                drop(seen);

                let text = entry
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                if text.trim().is_empty() {
                    continue;
                }
                let author = entry
                    .get("author")
                    .and_then(|author| author.get("id"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let sender_name = entry
                    .get("author")
                    .and_then(|author| author.get("username"))
                    .and_then(Value::as_str)
                    .map(|value| value.to_string());
                messages.push(InboundMessage {
                    channel: "discord".into(),
                    chat_id: channel_id.clone(),
                    thread_id: entry
                        .get("thread")
                        .and_then(|thread| thread.get("id"))
                        .and_then(Value::as_str)
                        .map(|value| value.to_string()),
                    message_id: Some(id.to_string()),
                    sender_id: author,
                    sender_name,
                    text,
                    media_kind: None,
                    media_ref: None,
                    mentioned_bot: false,
                    is_direct: false,
                    idempotency_key: Some(format!("discord:{id}")),
                });
            }
        }
        Ok(messages)
    }

    async fn deliver(
        &self,
        target: &ChannelTarget,
        message: &OutboundMessage,
    ) -> Result<DeliveryReceipt, ChannelError> {
        let mut payload = json!({ "content": message.text() });
        if let OutboundMessage::Actions { buttons, .. } = message {
            payload["components"] = json!([{
                "type": 1,
                "components": buttons.iter().map(|button| json!({
                    "type": 2,
                    "label": button.label,
                    "custom_id": button.value,
                })).collect::<Vec<_>>(),
            }]);
        }
        let response = self
            .client
            .post(self.api(&format!("/channels/{}/messages", target.chat_id)))
            .header("authorization", format!("Bot {}", self.token))
            .json(&payload)
            .send()
            .await
            .map_err(|error| ChannelError::Unreachable("discord".into(), error.to_string()))?;
        if !response.status().is_success() {
            return Err(ChannelError::Refused {
                channel: "discord".into(),
                reason: format!("the API answered {}", response.status()),
            });
        }
        let body: Value = response
            .json()
            .await
            .map_err(|error| ChannelError::Other(format!("discord: {error}")))?;
        Ok(DeliveryReceipt {
            message_id: body
                .get("id")
                .and_then(Value::as_str)
                .map(|value| value.to_string()),
            timestamp: body
                .get("timestamp")
                .and_then(Value::as_str)
                .map(|value| value.to_string()),
        })
    }
}

/// The Slack adapter.
pub struct SlackAdapter {
    client: reqwest::Client,
    token: String,
    /// The conversations to watch.
    channels: Vec<String>,
    /// The timestamp of the newest message seen per conversation.
    last_seen: std::sync::Mutex<std::collections::HashMap<String, String>>,
}

impl SlackAdapter {
    /// An adapter that watches the given conversations.
    pub fn new(token: impl Into<String>, channels: Vec<String>) -> Self {
        Self {
            client: reqwest::Client::new(),
            token: token.into(),
            channels,
            last_seen: std::sync::Mutex::new(std::collections::HashMap::new()),
        }
    }

    /// The API URL of a method.
    fn api(&self, method: &str) -> String {
        format!("https://slack.com/api/{method}")
    }

    /// The messages of a conversation that have not been seen.
    async fn conversation_history(&self, channel_id: &str) -> Result<Vec<Value>, ChannelError> {
        let response = self
            .client
            .get(self.api("conversations.history"))
            .header("authorization", format!("Bearer {}", self.token))
            .query(&[("channel", channel_id), ("limit", "20")])
            .send()
            .await
            .map_err(|error| ChannelError::Unreachable("slack".into(), error.to_string()))?;
        if !response.status().is_success() {
            return Err(ChannelError::Refused {
                channel: "slack".into(),
                reason: format!("the API answered {}", response.status()),
            });
        }
        let body: Value = response
            .json()
            .await
            .map_err(|error| ChannelError::Other(format!("slack: {error}")))?;
        if body.get("ok").and_then(Value::as_bool) != Some(true) {
            return Err(ChannelError::Refused {
                channel: "slack".into(),
                reason: body
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("the API refused the request")
                    .to_string(),
            });
        }
        Ok(body
            .get("messages")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default())
    }
}

#[async_trait]
impl ChannelAdapter for SlackAdapter {
    fn id(&self) -> &'static str {
        "slack"
    }

    fn display_name(&self) -> &'static str {
        "Slack"
    }

    async fn health(&self) -> ChannelHealth {
        if self.token.trim().is_empty() {
            return ChannelHealth::Unavailable {
                reason: "the channel has no bot token".into(),
            };
        }
        ChannelHealth::Ok
    }

    fn supports_polling(&self) -> bool {
        true
    }

    async fn poll(&self) -> Result<Vec<InboundMessage>, ChannelError> {
        let mut messages = Vec::new();
        for channel_id in &self.channels {
            let entries = self.conversation_history(channel_id).await?;
            // The API returns the newest first.
            let mut ordered = entries;
            ordered.reverse();
            for entry in ordered {
                let Some(timestamp) = entry.get("ts").and_then(Value::as_str) else {
                    continue;
                };
                let mut seen = self
                    .last_seen
                    .lock()
                    .map_err(|_| ChannelError::Other("the slack state lock was poisoned".into()))?;
                if let Some(watermark) = seen.get(channel_id) {
                    if timestamp <= watermark.as_str() {
                        continue;
                    }
                }
                seen.insert(channel_id.clone(), timestamp.to_string());
                drop(seen);

                let text = entry
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                if text.trim().is_empty() {
                    continue;
                }
                // A bot's own message must not come back as an instruction.
                if entry
                    .get("bot_id")
                    .and_then(Value::as_str)
                    .is_some()
                {
                    continue;
                }
                messages.push(InboundMessage {
                    channel: "slack".into(),
                    chat_id: channel_id.clone(),
                    thread_id: entry
                        .get("thread_ts")
                        .and_then(Value::as_str)
                        .map(|value| value.to_string()),
                    message_id: Some(timestamp.to_string()),
                    sender_id: entry
                        .get("user")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    sender_name: entry
                        .get("username")
                        .and_then(Value::as_str)
                        .map(|value| value.to_string()),
                    text,
                    media_kind: None,
                    media_ref: None,
                    mentioned_bot: false,
                    is_direct: false,
                    idempotency_key: Some(format!("slack:{timestamp}")),
                });
            }
        }
        Ok(messages)
    }

    async fn deliver(
        &self,
        target: &ChannelTarget,
        message: &OutboundMessage,
    ) -> Result<DeliveryReceipt, ChannelError> {
        let mut payload = json!({ "channel": target.chat_id, "text": message.text() });
        if let Some(thread) = &target.thread_id {
            payload["thread_ts"] = json!(thread);
        }
        if let OutboundMessage::Actions { buttons, .. } = message {
            payload["blocks"] = json!([{
                "type": "actions",
                "elements": buttons.iter().map(|button| json!({
                    "type": "button",
                    "text": { "type": "plain_text", "text": button.label },
                    "value": button.value,
                    "action_id": button.value,
                })).collect::<Vec<_>>(),
            }]);
        }
        let response = self
            .client
            .post(self.api("chat.postMessage"))
            .header("authorization", format!("Bearer {}", self.token))
            .json(&payload)
            .send()
            .await
            .map_err(|error| ChannelError::Unreachable("slack".into(), error.to_string()))?;
        if !response.status().is_success() {
            return Err(ChannelError::Refused {
                channel: "slack".into(),
                reason: format!("the API answered {}", response.status()),
            });
        }
        let body: Value = response
            .json()
            .await
            .map_err(|error| ChannelError::Other(format!("slack: {error}")))?;
        if body.get("ok").and_then(Value::as_bool) != Some(true) {
            return Err(ChannelError::Refused {
                channel: "slack".into(),
                reason: body
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("the API refused the request")
                    .to_string(),
            });
        }
        Ok(DeliveryReceipt {
            message_id: body
                .get("ts")
                .and_then(Value::as_str)
                .map(|value| value.to_string()),
            timestamp: body
                .get("ts")
                .and_then(Value::as_str)
                .map(|value| value.to_string()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_discord_adapter_without_a_token_is_unavailable() {
        let adapter = DiscordAdapter::new("", vec!["1".into()]);
        let health = futures_block_on(adapter.health());
        assert!(matches!(health, ChannelHealth::Unavailable { .. }));
    }

    #[test]
    fn a_slack_adapter_without_a_token_is_unavailable() {
        let adapter = SlackAdapter::new("", vec!["C1".into()]);
        let health = futures_block_on(adapter.health());
        assert!(matches!(health, ChannelHealth::Unavailable { .. }));
    }

    /// A tiny blocking helper, so the test does not need an async runtime.
    fn futures_block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
            .block_on(future)
    }
}
