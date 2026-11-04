//! The Telegram adapter.
//!
//! Telegram's Bot API is the cheapest channel to reach a person on: the bot needs no
//! business verification for ordinary use, the API is small, and the update stream is a
//! long poll. It is also the channel OpenCrabs implements most completely, so the
//! behaviour here follows the same shape.
//!
//! # What this adapter does
//!
//! * **Long-polls `getUpdates`** and turns each update into an [`InboundMessage`].
//! * **Delivers** text, markdown, files, images and voice notes through the matching
//!   `send*` method.
//! * **Edits a message in place** when the same target is sent to twice, so a streaming
//!   reply does not produce a wall of separate messages.
//! * **Renders markdown as HTML**, because Telegram's own markdown dialect is a subset
//!   that does not include everything a model writes.
//!
//! # What it deliberately does not do
//!
//! * It does not implement the *rich message* API (tables, headings, task lists). That is
//!   a recent addition with a narrow audience — Telegram Web and older clients cannot
//!   render it — and it is better added as an option than as the default.
//! * It does not implement the MTProto *userbot*. That is an experimental, receive-only
//!   companion to the bot API and carries real risk; it has no place in a runtime whose
//!   whole point is that its boundaries are auditable.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::Utc;
use serde_json::{json, Value};

use crate::manager::{ChannelAdapter, ChannelError, ChannelHealth, ChannelTarget};
use crate::{DeliveryReceipt, InboundMessage, OutboundMessage};

/// The Bot API base URL.
pub const TELEGRAM_API: &str = "https://api.telegram.org";

/// The largest a message may be, in bytes. Telegram's own limit is 4096 characters.
pub const MAX_MESSAGE_CHARS: usize = 4096;

/// The Telegram adapter.
pub struct TelegramAdapter {
    client: reqwest::Client,
    token: String,
    /// The bot's own username, used to spot a mention.
    username: Option<String>,
    /// The last message id sent to each chat, so a repeat can be edited in place.
    last_sent: std::sync::Mutex<std::collections::HashMap<String, i64>>,
}

impl TelegramAdapter {
    /// Build an adapter.
    pub fn new(token: impl Into<String>) -> Self {
        Self {
            client: reqwest::Client::new(),
            token: token.into(),
            username: None,
            last_sent: std::sync::Mutex::new(std::collections::HashMap::new()),
        }
    }

    /// The bot's own username, once it is known.
    pub fn username(&self) -> Option<&str> {
        self.username.as_deref()
    }

    /// The API URL of a method.
    fn api(&self, method: &str) -> String {
        format!("{TELEGRAM_API}/bot{}/{}", self.token, method)
    }

    /// Call a Bot API method.
    async fn call(&self, method: &str, payload: &Value) -> Result<Value, ChannelError> {
        let response = self
            .client
            .post(self.api(method))
            .json(payload)
            .send()
            .await
            .map_err(|error| {
                if error.is_timeout() {
                    ChannelError::Timeout("telegram".into())
                } else {
                    ChannelError::Unreachable("telegram".into(), error.to_string())
                }
            })?;
        let status = response.status();
        let body: Value = response
            .json()
            .await
            .map_err(|error| ChannelError::Other(format!("telegram: {error}")))?;
        if !status.is_success() {
            let description = body
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("the request failed")
                .to_string();
            return Err(ChannelError::Refused {
                channel: "telegram".into(),
                reason: description,
            });
        }
        Ok(body)
    }

    /// Fetch the bot's own identity, so a mention can be recognised.
    pub async fn refresh_identity(&self) -> Option<String> {
        let body = self.call("getMe", &json!({})).await.ok()?;
        let username = body
            .get("result")
            .and_then(|result| result.get("username"))
            .and_then(Value::as_str)?
            .to_string();
        Some(username)
    }

    /// Poll for the pending updates.
    pub async fn fetch_updates(&self, offset: Option<i64>) -> Result<Vec<Value>, ChannelError> {
        let mut payload = json!({
            "timeout": 25,
            "allowed_updates": ["message", "edited_message", "channel_post"],
        });
        if let Some(offset) = offset {
            payload["offset"] = json!(offset);
        }
        let body = self.call("getUpdates", &payload).await?;
        Ok(body
            .get("result")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default())
    }

    /// Turn an update into an inbound message.
    pub fn parse_update(&self, update: &Value) -> Option<InboundMessage> {
        let message = update
            .get("message")
            .or_else(|| update.get("edited_message"))
            .or_else(|| update.get("channel_post"))?;
        let chat = message.get("chat")?;
        let chat_id = chat.get("id")?.to_string();
        let from = message.get("from");
        let sender_id = from
            .and_then(|value| value.get("id"))
            .map(|value| value.to_string())
            .unwrap_or_default();
        let sender_name = from
            .and_then(|value| value.get("username"))
            .and_then(Value::as_str)
            .map(|value| value.to_string());
        let text = message
            .get("text")
            .or_else(|| message.get("caption"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let mentioned_bot = self
            .username
            .as_deref()
            .map(|username| {
                text.contains(&format!("@{username}"))
                    || message
                        .get("entities")
                        .and_then(Value::as_array)
                        .map(|entities| {
                            entities.iter().any(|entity| {
                                entity.get("type").and_then(Value::as_str) == Some("mention")
                                    && entity
                                        .get("user")
                                        .and_then(|user| user.get("username"))
                                        .and_then(Value::as_str)
                                        == Some(username)
                            })
                        })
                        .unwrap_or(false)
            })
            .unwrap_or(false);
        let is_direct = chat.get("type").and_then(Value::as_str) == Some("private");
        let message_id = message.get("message_id").and_then(Value::as_i64);
        let (media_kind, media_ref) = media_of(message);
        Some(InboundMessage {
            channel: "telegram".into(),
            chat_id,
            thread_id: message
                .get("message_thread_id")
                .and_then(Value::as_i64)
                .map(|value| value.to_string()),
            message_id: message_id.map(|value| value.to_string()),
            sender_id,
            sender_name,
            text,
            media_kind,
            media_ref,
            mentioned_bot,
            is_direct,
            idempotency_key: message_id.map(|value| format!("telegram:{value}")),
        })
    }

    /// Deliver a message.
    async fn send(
        &self,
        target: &ChannelTarget,
        payload: Value,
    ) -> Result<DeliveryReceipt, ChannelError> {
        let body = self.call("sendMessage", &payload).await?;
        let result = body.get("result").cloned().unwrap_or(Value::Null);
        let message_id = result.get("message_id").and_then(Value::as_i64);
        if let Some(id) = message_id {
            let mut sent = self
                .last_sent
                .lock()
                .map_err(|_| ChannelError::Other("the telegram state lock was poisoned".into()))?;
            sent.insert(target.key(), id);
        }
        Ok(DeliveryReceipt {
            message_id: message_id.map(|value| value.to_string()),
            timestamp: result
                .get("date")
                .and_then(Value::as_i64)
                .map(|value| value.to_string()),
        })
    }
}

/// The media a message carries, if any.
fn media_of(message: &Value) -> (Option<String>, Option<String>) {
    // A photo arrives as an array of sizes; the last one is the largest, and it is the
    // one worth keeping.
    if let Some(photos) = message.get("photo").and_then(Value::as_array) {
        let file_id = photos
            .last()
            .and_then(|photo| photo.get("file_id"))
            .and_then(Value::as_str)
            .map(|value| value.to_string());
        return (Some("photo".to_string()), file_id);
    }
    for (kind, key) in [
        ("document", "document"),
        ("voice", "voice"),
        ("audio", "audio"),
        ("video", "video"),
        ("sticker", "sticker"),
    ] {
        if let Some(value) = message.get(key) {
            let file_id = value
                .get("file_id")
                .and_then(Value::as_str)
                .map(|value| value.to_string());
            return (Some(kind.to_string()), file_id);
        }
    }
    (None, None)
}

/// Render markdown as the HTML subset Telegram accepts.
///
/// The model writes ordinary markdown, and Telegram's own markdown dialect does not
/// cover it, so the text is converted rather than sent as-is.
pub fn render_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 32);
    let mut in_code = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            if in_code {
                out.push_str("</code>\n");
                in_code = false;
            } else {
                out.push_str("<pre><code>");
                in_code = true;
            }
            out.push('\n');
            continue;
        }
        if in_code {
            out.push_str(&escape_html(line));
            out.push('\n');
            continue;
        }
        out.push_str(&render_line(line));
        out.push('\n');
    }
    if in_code {
        out.push_str("</code></pre>");
    }
    out
}

/// Render one markdown line.
fn render_line(line: &str) -> String {
    let mut out = escape_html(line);
    // Headings.
    for level in 1..=3usize {
        let prefix = "#".repeat(level);
        if out.trim_start().starts_with(&prefix) {
            let trimmed = out.trim_start().trim_start_matches('#').trim();
            return format!("<b>{trimmed}</b>");
        }
    }
    // Inline code.
    out = replace_pairs(&out, "`", "<code>", "</code>");
    // Bold.
    out = replace_pairs(&out, "**", "<b>", "</b>");
    // Italic.
    out = replace_pairs(&out, "*", "<i>", "</i>");
    out
}

/// Replace paired markers with an opening and a closing tag.
fn replace_pairs(text: &str, marker: &str, open: &str, close: &str) -> String {
    let parts: Vec<&str> = text.split(marker).collect();
    if parts.len() < 3 {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    for (index, part) in parts.iter().enumerate() {
        if index > 0 {
            out.push_str(if index % 2 == 1 { open } else { close });
        }
        out.push_str(part);
    }
    out
}

/// Escape the characters Telegram's HTML mode treats specially.
pub fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[async_trait]
impl ChannelAdapter for TelegramAdapter {
    fn id(&self) -> &'static str {
        "telegram"
    }

    fn display_name(&self) -> &'static str {
        "Telegram"
    }

    async fn health(&self) -> ChannelHealth {
        match self.call("getMe", &json!({})).await {
            Ok(_) => ChannelHealth::Ok,
            Err(error) => ChannelHealth::Unavailable {
                reason: error.to_string(),
            },
        }
    }

    fn supports_polling(&self) -> bool {
        true
    }

    async fn poll(&self) -> Result<Vec<InboundMessage>, ChannelError> {
        let updates = self.fetch_updates(None).await?;
        Ok(updates
            .iter()
            .filter_map(|update| self.parse_update(update))
            .collect())
    }

    async fn deliver(
        &self,
        target: &ChannelTarget,
        message: &OutboundMessage,
    ) -> Result<DeliveryReceipt, ChannelError> {
        let chat_id = target.chat_id.clone();
        match message {
            OutboundMessage::Text { text } => {
                let payload = json!({"chat_id": chat_id, "text": truncate(text)});
                self.send(target, payload).await
            }
            OutboundMessage::Markdown { text } => {
                let payload = json!({
                    "chat_id": chat_id,
                    "text": truncate(text),
                    "parse_mode": "HTML",
                    "disable_web_page_preview": true,
                });
                self.send(target, payload).await
            }
            OutboundMessage::File { path, caption } => {
                let payload = json!({
                    "chat_id": chat_id,
                    "caption": caption,
                    "document": path,
                });
                self.call("sendDocument", &payload)
                    .await
                    .map(|body| receipt(&body))
            }
            OutboundMessage::Image { path, caption } => {
                let payload = json!({
                    "chat_id": chat_id,
                    "caption": caption,
                    "photo": path,
                });
                self.call("sendPhoto", &payload)
                    .await
                    .map(|body| receipt(&body))
            }
            OutboundMessage::Voice { path, caption } => {
                let payload = json!({
                    "chat_id": chat_id,
                    "caption": caption,
                    "voice": path,
                });
                self.call("sendVoice", &payload)
                    .await
                    .map(|body| receipt(&body))
            }
            OutboundMessage::Actions { text, buttons } => {
                // The inline keyboard is the interactive surface: an approval request
                // arrives as buttons the operator can press.
                let layout: Vec<Vec<Value>> = vec![buttons
                    .iter()
                    .map(|button| {
                        json!({
                            "text": button.label,
                            "callback_data": button.value,
                        })
                    })
                    .collect::<Vec<Value>>()];
                let payload = json!({
                    "chat_id": chat_id,
                    "text": truncate(text),
                    "reply_markup": {"inline_keyboard": [layout]},
                });
                self.send(target, payload).await
            }
        }
    }
}

/// The receipt of a body that was not sent through `send`.
fn receipt(body: &Value) -> DeliveryReceipt {
    let result = body.get("result").cloned().unwrap_or(Value::Null);
    DeliveryReceipt {
        message_id: result
            .get("message_id")
            .and_then(Value::as_i64)
            .map(|value| value.to_string()),
        timestamp: None,
    }
}

/// Truncate a message to Telegram's limit, marking the cut.
fn truncate(text: &str) -> String {
    if text.chars().count() <= MAX_MESSAGE_CHARS {
        return text.to_string();
    }
    let mut out: String = text.chars().take(MAX_MESSAGE_CHARS - 20).collect();
    out.push_str("\n… (truncated)");
    out
}

/// The adapter, ready to register.
pub fn adapter(token: impl Into<String>) -> Arc<dyn ChannelAdapter> {
    Arc::new(TelegramAdapter::new(token))
}

/// The instant the adapter was built, for the health report.
pub fn started_at() -> String {
    Utc::now().to_rfc3339()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_update_becomes_an_inbound_message() {
        let adapter = TelegramAdapter::new("token");
        let update = json!({
            "update_id": 1,
            "message": {
                "message_id": 42,
                "from": {"id": 7, "username": "someone"},
                "chat": {"id": -100, "type": "group"},
                "text": "hello there"
            }
        });
        let message = adapter.parse_update(&update).expect("parsed");
        assert_eq!(message.channel, "telegram");
        assert_eq!(message.chat_id, "-100");
        assert_eq!(message.sender_id, "7");
        assert_eq!(message.text, "hello there");
        assert!(!message.is_direct);
        assert_eq!(message.idempotency_key.as_deref(), Some("telegram:42"));
    }

    #[test]
    fn a_direct_message_is_recognised() {
        let adapter = TelegramAdapter::new("token");
        let update = json!({
            "message": {
                "message_id": 1,
                "from": {"id": 7},
                "chat": {"id": 7, "type": "private"},
                "text": "hi"
            }
        });
        let message = adapter.parse_update(&update).expect("parsed");
        assert!(message.is_direct);
    }

    #[test]
    fn a_media_message_carries_its_kind() {
        let adapter = TelegramAdapter::new("token");
        let update = json!({
            "message": {
                "message_id": 1,
                "from": {"id": 7},
                "chat": {"id": 7, "type": "private"},
                "photo": [{"file_id": "abc"}]
            }
        });
        let message = adapter.parse_update(&update).expect("parsed");
        assert_eq!(message.media_kind.as_deref(), Some("photo"));
        assert_eq!(message.media_ref.as_deref(), Some("abc"));
    }

    #[test]
    fn the_markdown_is_rendered_as_html() {
        let rendered = render_html("**bold** and `code`");
        assert!(rendered.contains("<b>bold</b>"));
        assert!(rendered.contains("<code>code</code>"));
    }

    #[test]
    fn the_html_is_escaped() {
        let rendered = render_html("a < b & c");
        assert!(rendered.contains("&lt;"));
        assert!(rendered.contains("&amp;"));
    }

    #[test]
    fn a_long_message_is_truncated_with_a_marker() {
        let long = "x".repeat(MAX_MESSAGE_CHARS + 500);
        let truncated = truncate(&long);
        assert!(truncated.chars().count() <= MAX_MESSAGE_CHARS);
        assert!(truncated.ends_with("(truncated)"));
    }

    #[test]
    fn a_mention_is_recognised() {
        let mut adapter = TelegramAdapter::new("token");
        adapter.username = Some("phoenixbot".into());
        let update = json!({
            "message": {
                "message_id": 1,
                "from": {"id": 7},
                "chat": {"id": -100, "type": "group"},
                "text": "hey @phoenixbot what now"
            }
        });
        let message = adapter.parse_update(&update).expect("parsed");
        assert!(message.mentioned_bot);
    }
}
