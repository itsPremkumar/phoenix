//! Conversation message model shared by providers, storage and the API.
//!
//! Content is modelled as a list of parts rather than a bare string so that multimodal input
//! and tool results share one representation. Providers translate parts to their own wire
//! format; the domain never depends on a provider's JSON shape.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ids::MessageId;

/// Who produced a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

impl Role {
    pub fn as_str(&self) -> &'static str {
        match self {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Tool => "tool",
        }
    }
}

/// One piece of message content.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentPart {
    /// Plain text.
    Text { text: String },
    /// An image supplied by URL (fetched by the provider) or by inline base64 data.
    Image {
        media_type: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        url: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        data_base64: Option<String>,
    },
    /// A document/file reference. Providers that cannot ingest files receive a text stand-in.
    File {
        media_type: String,
        name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        data_base64: Option<String>,
    },
}

impl ContentPart {
    pub fn text(text: impl Into<String>) -> Self {
        ContentPart::Text { text: text.into() }
    }

    /// Approximate textual projection, used for token estimation and text-only providers.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            ContentPart::Text { text } => Some(text),
            _ => None,
        }
    }
}

/// A tool invocation requested by the model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// Raw JSON arguments exactly as produced by the model. Never trusted before validation.
    pub arguments: Value,
}

impl ToolCall {
    pub fn new(name: impl Into<String>, arguments: Value) -> Self {
        Self {
            id: format!("call_{}", uuid::Uuid::now_v7().simple()),
            name: name.into(),
            arguments,
        }
    }
}

/// A single conversation message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub id: MessageId,
    pub role: Role,
    pub parts: Vec<ContentPart>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub created_at: DateTime<Utc>,
}

impl Message {
    pub fn new(role: Role, text: impl Into<String>) -> Self {
        Self {
            id: MessageId::new(),
            role,
            parts: vec![ContentPart::text(text)],
            tool_calls: Vec::new(),
            tool_call_id: None,
            name: None,
            created_at: Utc::now(),
        }
    }

    pub fn system(text: impl Into<String>) -> Self {
        Self::new(Role::System, text)
    }

    pub fn user(text: impl Into<String>) -> Self {
        Self::new(Role::User, text)
    }

    pub fn assistant(text: impl Into<String>) -> Self {
        Self::new(Role::Assistant, text)
    }

    /// Assistant message that requests tools.
    pub fn assistant_tool_calls(calls: Vec<ToolCall>, preface: impl Into<String>) -> Self {
        let text = preface.into();
        Self {
            id: MessageId::new(),
            role: Role::Assistant,
            parts: if text.is_empty() {
                Vec::new()
            } else {
                vec![ContentPart::text(text)]
            },
            tool_calls: calls,
            tool_call_id: None,
            name: None,
            created_at: Utc::now(),
        }
    }

    /// Tool result message correlated to a call.
    pub fn tool_result(
        call_id: impl Into<String>,
        name: impl Into<String>,
        text: impl Into<String>,
    ) -> Self {
        Self {
            id: MessageId::new(),
            role: Role::Tool,
            parts: vec![ContentPart::text(text)],
            tool_calls: Vec::new(),
            tool_call_id: Some(call_id.into()),
            name: Some(name.into()),
            created_at: Utc::now(),
        }
    }

    /// Concatenated text of all text parts.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for part in &self.parts {
            if let ContentPart::Text { text } = part {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(text);
            }
        }
        out
    }

    pub fn has_images(&self) -> bool {
        self.parts
            .iter()
            .any(|p| matches!(p, ContentPart::Image { .. }))
    }

    /// Rough token estimate. Deliberately conservative (4 chars/token) and documented as an
    /// estimate — real counts come from provider usage reports when available.
    pub fn estimated_tokens(&self) -> u64 {
        let text_chars: usize = self
            .parts
            .iter()
            .map(|p| match p {
                ContentPart::Text { text } => text.len(),
                ContentPart::Image { .. } => 4_000,
                ContentPart::File { .. } => 2_000,
            })
            .sum();
        let call_chars: usize = self
            .tool_calls
            .iter()
            .map(|c| c.name.len() + c.arguments.to_string().len())
            .sum();
        ((text_chars + call_chars) as u64 / 4).max(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_joins_text_parts_only() {
        let mut msg = Message::user("hello");
        msg.parts.push(ContentPart::Image {
            media_type: "image/png".into(),
            url: Some("https://example.com/a.png".into()),
            data_base64: None,
        });
        msg.parts.push(ContentPart::text("world"));
        assert_eq!(msg.text(), "hello\nworld");
        assert!(msg.has_images());
    }

    #[test]
    fn tool_call_ids_are_unique_and_prefixed() {
        let a = ToolCall::new("fs_read", serde_json::json!({}));
        let b = ToolCall::new("fs_read", serde_json::json!({}));
        assert_ne!(a.id, b.id);
        assert!(a.id.starts_with("call_"));
    }

    #[test]
    fn token_estimate_scales_with_content() {
        let small = Message::user("hi").estimated_tokens();
        let large = Message::user("x".repeat(4_000)).estimated_tokens();
        assert!(large > small);
        assert!(large >= 1_000);
    }

    #[test]
    fn message_round_trips_through_json() {
        let msg = Message::assistant_tool_calls(
            vec![ToolCall::new(
                "shell_exec",
                serde_json::json!({"argv": ["echo", "hi"]}),
            )],
            "",
        );
        let json = serde_json::to_string(&msg).unwrap();
        let back: Message = serde_json::from_str(&json).unwrap();
        assert_eq!(msg, back);
    }
}
