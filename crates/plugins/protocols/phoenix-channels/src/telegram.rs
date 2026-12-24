use std::sync::Arc;

use async_trait::async_trait;
use chrono::Utc;
use serde_json::{json, Value};

use crate::manager::{ChannelAdapter, ChannelError, ChannelHealth, ChannelTarget};
use crate::relay::transport_detail;
use crate::{DeliveryReceipt, InboundMessage, OutboundMessage};

pub const TELEGRAM_API: &str = "https://api.telegram.org";

pub const MAX_MESSAGE_CHARS: usize = 4096;

pub struct TelegramAdapter {
    client: reqwest::Client,
    token: String,
    /// The bot's own `@username`, learned from `getMe`.
    ///
    /// The adapter is shared behind `Arc<dyn ChannelAdapter>`, so the identity
    /// is stored behind a lock: mention detection reads it while the identity
    /// call writes it.
    username: std::sync::Mutex<Option<String>>,
    last_sent: std::sync::Mutex<std::collections::HashMap<String, i64>>,
}

impl TelegramAdapter {
    pub fn new(token: impl Into<String>) -> Self {
        Self {
            client: reqwest::Client::new(),
            token: token.into(),
            username: std::sync::Mutex::new(None),
            last_sent: std::sync::Mutex::new(std::collections::HashMap::new()),
        }
    }

    pub fn username(&self) -> Option<String> {
        match self.username.lock() {
            Ok(stored) => stored.clone(),
            // A poisoned lock still protects a complete value: `Option<String>`
            // cannot be half-written, so the identity is recovered instead of
            // silently dropping every later mention.
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    fn api(&self, method: &str) -> String {
        format!("{TELEGRAM_API}/bot{}/{}", self.token, method)
    }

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
                    ChannelError::Unreachable("telegram".into(), transport_detail(error))
                }
            })?;
        let status = response.status();
        let body: Value = response.json().await.map_err(|error| {
            ChannelError::Other(format!("telegram: {}", transport_detail(error)))
        })?;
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

    /// Fetch the bot's own identity from `getMe` and remember its username.
    ///
    /// The username is what mention detection compares against, so a failed
    /// call returns `None` and leaves any previously stored identity alone.
    pub async fn refresh_identity(&self) -> Option<String> {
        let body = self.call("getMe", &json!({})).await.ok()?;
        self.remember_identity(&body)
    }

    /// Store the bot username carried by a `getMe` response, if any.
    fn remember_identity(&self, body: &Value) -> Option<String> {
        let username = body
            .get("result")
            .and_then(|result| result.get("username"))
            .and_then(Value::as_str)?
            .to_string();
        match self.username.lock() {
            Ok(mut stored) => *stored = Some(username.clone()),
            Err(poisoned) => *poisoned.into_inner() = Some(username.clone()),
        }
        Some(username)
    }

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
        let mentioned_bot = self.is_mentioned(&text, message);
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

    /// Whether an update addresses this bot by name.
    ///
    /// The text is matched as an `@username` token (see `mentions_username`),
    /// and an entity that carries the bot's user object counts as well.
    fn is_mentioned(&self, text: &str, message: &Value) -> bool {
        let Some(username) = self.username() else {
            return false;
        };
        if mentions_username(text, &username) {
            return true;
        }
        message
            .get("entities")
            .and_then(Value::as_array)
            .is_some_and(|entities| {
                entities.iter().any(|entity| {
                    matches!(
                        entity.get("type").and_then(Value::as_str),
                        Some("mention" | "text_mention")
                    ) && entity
                        .get("user")
                        .and_then(|user| user.get("username"))
                        .and_then(Value::as_str)
                        .is_some_and(|name| name.eq_ignore_ascii_case(&username))
                })
            })
    }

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

/// Whether `text` mentions `@username` as a standalone token.
///
/// Telegram usernames contain only ASCII letters, digits and underscores, so
/// `@phoenixbot2` or `team@phoenixbot` name a different target, while
/// punctuation (`@phoenixbot,`) or the end of the text still terminates the
/// mention. Matching is case-insensitive because Telegram usernames are.
fn mentions_username(text: &str, username: &str) -> bool {
    if username.is_empty() {
        return false;
    }
    let needle = format!("@{}", username.to_lowercase());
    let haystack = text.to_lowercase();
    let mut from = 0;
    while let Some(offset) = haystack[from..].find(&needle) {
        let start = from + offset;
        let end = start + needle.len();
        let starts_token = haystack[..start]
            .chars()
            .next_back()
            .is_none_or(|before| !is_username_char(before));
        let ends_token = haystack[end..]
            .chars()
            .next()
            .is_none_or(|after| !is_username_char(after));
        if starts_token && ends_token {
            return true;
        }
        from = start + 1;
    }
    false
}

fn is_username_char(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_'
}

fn media_of(message: &Value) -> (Option<String>, Option<String>) {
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

fn render_line(line: &str) -> String {
    let mut out = escape_html(line);
    for level in 1..=3usize {
        let prefix = "#".repeat(level);
        if out.trim_start().starts_with(&prefix) {
            let trimmed = out.trim_start().trim_start_matches('#').trim();
            return format!("<b>{trimmed}</b>");
        }
    }
    out = replace_pairs(&out, "`", "<code>", "</code>");
    out = replace_pairs(&out, "**", "<b>", "</b>");
    out = replace_pairs(&out, "*", "<i>", "</i>");
    out
}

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
            Ok(body) => {
                // The same identity call that proves the token works also
                // teaches the adapter its username for mention detection.
                self.remember_identity(&body);
                ChannelHealth::Ok
            }
            Err(error) => ChannelHealth::Unavailable {
                reason: error.to_string(),
            },
        }
    }

    fn supports_polling(&self) -> bool {
        true
    }

    async fn poll(&self) -> Result<Vec<InboundMessage>, ChannelError> {
        // Mention detection needs the bot's own username. A failed identity
        // call must not fail the poll: the updates are still delivered, they
        // just cannot be recognised as mentions until the next attempt.
        if self.username().is_none() {
            self.refresh_identity().await;
        }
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

fn truncate(text: &str) -> String {
    if text.chars().count() <= MAX_MESSAGE_CHARS {
        return text.to_string();
    }
    let mut out: String = text.chars().take(MAX_MESSAGE_CHARS - 20).collect();
    out.push_str("\n… (truncated)");
    out
}

pub fn adapter(token: impl Into<String>) -> Arc<dyn ChannelAdapter> {
    Arc::new(TelegramAdapter::new(token))
}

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
        let adapter = TelegramAdapter::new("token");
        adapter.remember_identity(&json!({"result": {"username": "phoenixbot"}}));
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

    #[test]
    fn telegram_mention_matches_the_stored_bot_username() {
        let adapter = TelegramAdapter::new("token");
        adapter.remember_identity(&json!({
            "ok": true,
            "result": {"id": 1, "is_bot": true, "username": "PhoenixBot"}
        }));
        assert_eq!(adapter.username().as_deref(), Some("PhoenixBot"));

        let mentioned = |text: &str| {
            let update = json!({
                "message": {
                    "message_id": 1,
                    "from": {"id": 7},
                    "chat": {"id": -100, "type": "group"},
                    "text": text
                }
            });
            adapter
                .parse_update(&update)
                .is_some_and(|message| message.mentioned_bot)
        };

        assert!(mentioned("hey @phoenixbot what now"));
        assert!(mentioned("@PHOENIXBOT, please look"));
        assert!(!mentioned("@phoenixbot2 is a different bot"));
        assert!(!mentioned("write to team@phoenixbot.example"));
        assert!(!mentioned("phoenixbot without the sign"));
    }

    #[tokio::test]
    async fn the_unreachable_error_never_carries_the_bot_token() {
        let error = reqwest::Client::new()
            .post("http://127.0.0.1:9/bot123456:sk-test-123/getMe")
            .send()
            .await
            .expect_err("a closed port must fail");
        let message =
            ChannelError::Unreachable("telegram".into(), transport_detail(error)).to_string();
        assert!(!message.contains("sk-test-123"), "{message}");
        assert!(message.contains("127.0.0.1"), "{message}");
    }
}
