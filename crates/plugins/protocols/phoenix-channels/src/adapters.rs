use std::sync::Arc;

use async_trait::async_trait;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{json, Value};
use sha2::Sha256;

use crate::manager::{ChannelAdapter, ChannelError, ChannelHealth, ChannelTarget};
use crate::relay::transport_detail;
use crate::{DeliveryReceipt, InboundMessage, OutboundMessage};

pub const SIGNATURE_HEADER: &str = "x-phoenix-signature";

pub struct WebhookAdapter {
    id: String,
    secret: String,
    callback_url: Option<String>,
    client: reqwest::Client,
}

impl WebhookAdapter {
    pub fn new(
        id: impl Into<String>,
        secret: impl Into<String>,
        callback_url: Option<String>,
    ) -> Self {
        Self {
            id: id.into(),
            secret: secret.into(),
            callback_url,
            client: reqwest::Client::new(),
        }
    }

    pub fn sign(&self, body: &[u8]) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(self.secret.as_bytes())
            .expect("an HMAC key accepts any length");
        mac.update(body);
        format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
    }

    pub fn verify(&self, body: &[u8], signature: &str) -> bool {
        let expected = self.sign(body);
        let provided = signature.trim();
        if expected.len() != provided.len() {
            return false;
        }
        let mut difference = 0u8;
        for (left, right) in expected.bytes().zip(provided.bytes()) {
            difference |= left ^ right;
        }
        difference == 0
    }
}

#[async_trait]
impl ChannelAdapter for WebhookAdapter {
    fn id(&self) -> &'static str {
        "webhook"
    }

    fn display_name(&self) -> &'static str {
        "Webhook"
    }

    async fn health(&self) -> ChannelHealth {
        if self.secret.trim().is_empty() {
            return ChannelHealth::Unavailable {
                reason: "the channel has no signing secret".into(),
            };
        }
        ChannelHealth::Ok
    }

    async fn deliver(
        &self,
        target: &ChannelTarget,
        message: &OutboundMessage,
    ) -> Result<DeliveryReceipt, ChannelError> {
        let Some(callback) = self.callback_url.as_deref() else {
            return Err(ChannelError::Refused {
                channel: self.id.clone(),
                reason: "the channel has no callback URL".into(),
            });
        };
        let payload = json!({
            "channel": target.channel,
            "chat_id": target.chat_id,
            "thread_id": target.thread_id,
            "kind": match message {
                OutboundMessage::Text { .. } => "text",
                OutboundMessage::Markdown { .. } => "markdown",
                OutboundMessage::File { .. } => "file",
                OutboundMessage::Image { .. } => "image",
                OutboundMessage::Voice { .. } => "voice",
                OutboundMessage::Actions { .. } => "actions",
            },
            "text": message.text(),
            "media_kind": message.media_kind(),
        });
        let body = serde_json::to_vec(&payload).map_err(|error| {
            ChannelError::Other(format!("the webhook payload is unreadable: {error}"))
        })?;
        let response = self
            .client
            .post(callback)
            .header("content-type", "application/json")
            .header(SIGNATURE_HEADER, self.sign(&body))
            .body(body)
            .send()
            .await
            .map_err(|error| {
                if error.is_timeout() {
                    ChannelError::Timeout(self.id.clone())
                } else {
                    ChannelError::Unreachable(self.id.clone(), transport_detail(error))
                }
            })?;
        if !response.status().is_success() {
            return Err(ChannelError::Refused {
                channel: self.id.clone(),
                reason: format!("the callback answered {}", response.status()),
            });
        }
        Ok(DeliveryReceipt {
            message_id: None,
            timestamp: None,
        })
    }
}

pub fn parse_body(channel: &str, body: &Value) -> Option<InboundMessage> {
    let chat_id = body
        .get("chat_id")
        .map(|value| match value {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        })
        .unwrap_or_default();
    if chat_id.is_empty() {
        return None;
    }
    let text = body
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let sender_id = body
        .get("sender_id")
        .and_then(Value::as_str)
        .unwrap_or("webhook")
        .to_string();
    let message_id = body
        .get("message_id")
        .and_then(Value::as_str)
        .map(|value| value.to_string());
    Some(InboundMessage {
        channel: channel.to_string(),
        chat_id,
        thread_id: body
            .get("thread_id")
            .and_then(Value::as_str)
            .map(|value| value.to_string()),
        message_id: message_id.clone(),
        sender_id,
        sender_name: body
            .get("sender_name")
            .and_then(Value::as_str)
            .map(|value| value.to_string()),
        text,
        media_kind: body
            .get("media_kind")
            .and_then(Value::as_str)
            .map(|value| value.to_string()),
        media_ref: body
            .get("media_ref")
            .and_then(Value::as_str)
            .map(|value| value.to_string()),
        mentioned_bot: true,
        is_direct: true,
        idempotency_key: message_id.map(|value| format!("{channel}:{value}")),
    })
}

pub fn adapter(
    id: impl Into<String>,
    secret: impl Into<String>,
    callback_url: Option<String>,
) -> Arc<dyn ChannelAdapter> {
    Arc::new(WebhookAdapter::new(id, secret, callback_url))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::futures_block_on;

    #[test]
    fn a_signature_round_trips() {
        let adapter = WebhookAdapter::new("hook", "secret", None);
        let body = b"{\"text\":\"hello\"}";
        let signature = adapter.sign(body);
        assert!(adapter.verify(body, &signature));
        assert!(!adapter.verify(b"{\"text\":\"other\"}", &signature));
    }

    #[test]
    fn a_wrong_signature_is_refused() {
        let adapter = WebhookAdapter::new("hook", "secret", None);
        assert!(!adapter.verify(b"body", "sha256=0000"));
        assert!(!adapter.verify(b"body", ""));
    }

    #[test]
    fn a_body_becomes_an_inbound_message() {
        let body = json!({"chat_id": "c1", "text": "hello", "sender_id": "u1"});
        let message = parse_body("hook", &body).expect("parsed");
        assert_eq!(message.channel, "hook");
        assert_eq!(message.chat_id, "c1");
        assert_eq!(message.text, "hello");
        assert!(message.is_direct);
    }

    #[test]
    fn a_body_without_a_chat_is_refused() {
        assert!(parse_body("hook", &json!({"text": "hello"})).is_none());
    }

    #[test]
    fn a_channel_without_a_secret_is_unavailable() {
        let adapter = WebhookAdapter::new("hook", "  ", None);
        let health = futures_block_on(adapter.health());
        assert!(matches!(health, ChannelHealth::Unavailable { .. }));
    }

    #[test]
    fn a_callback_transport_error_keeps_the_host_but_not_the_url_credential() {
        let adapter = WebhookAdapter::new(
            "hook",
            "secret",
            Some("http://127.0.0.1:9/hook/sk-test-123?token=sk-test-123".to_string()),
        );
        let error = futures_block_on(adapter.deliver(
            &ChannelTarget::new("hook", "chat-1"),
            &OutboundMessage::Text {
                text: "hi".to_string(),
            },
        ))
        .expect_err("a closed port must fail");
        let message = error.to_string();
        assert!(!message.contains("sk-test-123"), "{message}");
        assert!(
            message.contains("127.0.0.1"),
            "the host stays diagnosable: {message}"
        );
    }
}
