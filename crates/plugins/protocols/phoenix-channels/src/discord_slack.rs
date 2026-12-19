use async_trait::async_trait;
use phoenix_core::Result;
use serde_json::{json, Value};

use crate::manager::{ChannelAdapter, ChannelError, ChannelHealth, ChannelTarget};
use crate::relay::transport_detail;
use crate::{DeliveryReceipt, InboundMessage, OutboundMessage};

fn transport_error(channel: &str, error: reqwest::Error) -> ChannelError {
    ChannelError::Unreachable(channel.to_string(), transport_detail(error))
}

fn body_error(channel: &str, error: reqwest::Error) -> ChannelError {
    ChannelError::Other(format!("{channel}: {}", transport_detail(error)))
}

pub struct DiscordAdapter {
    client: reqwest::Client,
    token: String,
    channels: Vec<String>,
    last_seen: std::sync::Mutex<std::collections::HashMap<String, String>>,
}

impl DiscordAdapter {
    pub fn new(token: impl Into<String>, channels: Vec<String>) -> Self {
        Self {
            client: reqwest::Client::new(),
            token: token.into(),
            channels,
            last_seen: std::sync::Mutex::new(std::collections::HashMap::new()),
        }
    }

    fn api(&self, path: &str) -> String {
        format!("https://discord.com/api/v10{path}")
    }

    async fn channel_messages(&self, channel_id: &str) -> Result<Vec<Value>, ChannelError> {
        let url = self.api(&format!("/channels/{channel_id}/messages?limit=20"));
        let response = self
            .client
            .get(url)
            .header("authorization", format!("Bot {}", self.token))
            .send()
            .await
            .map_err(|error| transport_error("discord", error))?;
        if !response.status().is_success() {
            return Err(ChannelError::Refused {
                channel: "discord".into(),
                reason: format!("the API answered {}", response.status()),
            });
        }
        let payload: Value = response
            .json()
            .await
            .map_err(|error| body_error("discord", error))?;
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
            let mut ordered = entries;
            ordered.reverse();
            for entry in ordered {
                let Some(id) = entry.get("id").and_then(Value::as_str) else {
                    continue;
                };
                let mut seen = self.last_seen.lock().map_err(|_| {
                    ChannelError::Other("the discord state lock was poisoned".into())
                })?;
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
            .map_err(|error| transport_error("discord", error))?;
        if !response.status().is_success() {
            return Err(ChannelError::Refused {
                channel: "discord".into(),
                reason: format!("the API answered {}", response.status()),
            });
        }
        let body: Value = response
            .json()
            .await
            .map_err(|error| body_error("discord", error))?;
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

pub struct SlackAdapter {
    client: reqwest::Client,
    token: String,
    channels: Vec<String>,
    last_seen: std::sync::Mutex<std::collections::HashMap<String, String>>,
}

impl SlackAdapter {
    pub fn new(token: impl Into<String>, channels: Vec<String>) -> Self {
        Self {
            client: reqwest::Client::new(),
            token: token.into(),
            channels,
            last_seen: std::sync::Mutex::new(std::collections::HashMap::new()),
        }
    }

    fn api(&self, method: &str) -> String {
        format!("https://slack.com/api/{method}")
    }

    async fn conversation_history(&self, channel_id: &str) -> Result<Vec<Value>, ChannelError> {
        let response = self
            .client
            .get(self.api("conversations.history"))
            .header("authorization", format!("Bearer {}", self.token))
            .query(&[("channel", channel_id), ("limit", "20")])
            .send()
            .await
            .map_err(|error| transport_error("slack", error))?;
        if !response.status().is_success() {
            return Err(ChannelError::Refused {
                channel: "slack".into(),
                reason: format!("the API answered {}", response.status()),
            });
        }
        let body: Value = response
            .json()
            .await
            .map_err(|error| body_error("slack", error))?;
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
                if entry.get("bot_id").and_then(Value::as_str).is_some() {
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
            .map_err(|error| transport_error("slack", error))?;
        if !response.status().is_success() {
            return Err(ChannelError::Refused {
                channel: "slack".into(),
                reason: format!("the API answered {}", response.status()),
            });
        }
        let body: Value = response
            .json()
            .await
            .map_err(|error| body_error("slack", error))?;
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
    use crate::futures_block_on;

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

    #[test]
    fn a_transport_error_keeps_the_host_but_not_the_url_credential() {
        let error = futures_block_on(
            reqwest::Client::new()
                .get("http://127.0.0.1:9/hook/sk-test-123?token=sk-test-123")
                .send(),
        )
        .expect_err("a closed port must fail");
        let message = transport_error("discord", error).to_string();
        assert!(!message.contains("sk-test-123"), "{message}");
        assert!(
            message.contains("127.0.0.1"),
            "the host stays diagnosable: {message}"
        );
    }

    #[test]
    fn a_body_error_keeps_the_host_but_not_the_url_credential() {
        let error = futures_block_on(
            reqwest::Client::new()
                .get("http://127.0.0.1:9/hook/sk-test-123?token=sk-test-123")
                .send(),
        )
        .expect_err("a closed port must fail");
        let message = body_error("slack", error).to_string();
        assert!(!message.contains("sk-test-123"), "{message}");
        assert!(
            message.contains("127.0.0.1"),
            "the host stays diagnosable: {message}"
        );
    }
}
