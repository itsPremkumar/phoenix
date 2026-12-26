use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ids::MessageId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

impl Role {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Tool => "tool",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentPart {
    Text {
        text: String,
    },
    Image {
        media_type: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        url: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        data_base64: Option<String>,
    },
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

    #[must_use]
    pub fn as_text(&self) -> Option<&str> {
        match self {
            ContentPart::Text { text } => Some(text),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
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

    #[must_use]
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

    /// The byte length of [`Message::text`] without building the string.
    ///
    /// [`Message::text`] joins text parts with a single `\n`, but only when
    /// something was already written: an empty leading part does not produce a
    /// separator. This mirrors that rule exactly while measuring, so callers
    /// that only need the size stop allocating a full copy per message.
    #[must_use]
    pub fn text_len(&self) -> usize {
        let mut len = 0usize;
        for part in &self.parts {
            if let ContentPart::Text { text } = part {
                if len > 0 {
                    len += 1;
                }
                len += text.len();
            }
        }
        len
    }

    #[must_use]
    pub fn has_images(&self) -> bool {
        self.parts
            .iter()
            .any(|p| matches!(p, ContentPart::Image { .. }))
    }

    #[must_use]
    pub fn estimated_tokens(&self) -> u64 {
        // Char-based with ceiling division, matching the workspace estimator
        // (phoenix-agent-types::usage::estimate_tokens_ceil): byte len()
        // over-counted CJK ~3x and floor division dropped remainders.
        let text_chars: usize = self
            .parts
            .iter()
            .map(|p| match p {
                ContentPart::Text { text } => text.chars().count(),
                ContentPart::Image { .. } => 4_000,
                ContentPart::File { .. } => 2_000,
            })
            .sum();
        let call_chars: usize = self
            .tool_calls
            .iter()
            .map(|c| c.name.chars().count() + c.arguments.to_string().chars().count())
            .sum();
        u64::try_from((text_chars + call_chars).div_ceil(4))
            .unwrap_or(u64::MAX)
            .max(1)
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
    fn text_len_equals_the_length_of_the_joined_text() {
        let image = ContentPart::Image {
            media_type: "image/png".into(),
            url: Some("https://example.com/a.png".into()),
            data_base64: None,
        };
        let file = ContentPart::File {
            media_type: "text/plain".into(),
            name: "notes.txt".into(),
            data_base64: None,
        };
        let cases: Vec<Vec<ContentPart>> = vec![
            vec![],
            vec![ContentPart::text("")],
            vec![ContentPart::text(""), ContentPart::text("a")],
            vec![ContentPart::text("a"), ContentPart::text("")],
            vec![ContentPart::text(""), ContentPart::text("")],
            vec![ContentPart::text("héllo"), ContentPart::text("wörld")],
            vec![ContentPart::text("🦀"), ContentPart::text("日本")],
            vec![
                ContentPart::text("one"),
                image,
                ContentPart::text("two"),
                file,
                ContentPart::text("three"),
            ],
        ];
        for parts in cases {
            let message = Message {
                parts,
                ..Message::user("")
            };
            assert_eq!(
                message.text().len(),
                message.text_len(),
                "text_len diverged for {message:?}"
            );
        }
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
