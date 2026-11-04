//! Chat Message domain model.

use std::collections::BTreeMap;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageIntent {
    Discussion,
    Decision,
    Action,
    Update,
    Question,
    Answer,
    Alert,
    Review,
    Handover,
    Summary,
    System,
}

impl MessageIntent {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Discussion => "discussion",
            Self::Decision => "decision",
            Self::Action => "action",
            Self::Update => "update",
            Self::Question => "question",
            Self::Answer => "answer",
            Self::Alert => "alert",
            Self::Review => "review",
            Self::Handover => "handover",
            Self::Summary => "summary",
            Self::System => "system",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "decision" => Self::Decision,
            "action" => Self::Action,
            "update" => Self::Update,
            "question" => Self::Question,
            "answer" => Self::Answer,
            "alert" => Self::Alert,
            "review" => Self::Review,
            "handover" => Self::Handover,
            "summary" => Self::Summary,
            "system" => Self::System,
            _ => Self::Discussion,
        }
    }
}

impl Default for MessageIntent {
    fn default() -> Self {
        Self::Discussion
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForwardedFrom {
    pub room: String,
    pub sender: String,
}

/// A chat message in a group room or direct message thread.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: String,
    pub room_name: Option<String>,
    pub sender: String,
    pub content: String,
    pub at: DateTime<Utc>,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forwarded_from: Option<ForwardedFrom>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edited_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub deleted: bool,
    #[serde(default)]
    pub reactions: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub pinned: bool,
}

impl ChatMessage {
    pub fn new(
        id: impl Into<String>,
        sender: impl Into<String>,
        content: impl Into<String>,
        kind: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            room_name: None,
            sender: sender.into(),
            content: content.into(),
            at: Utc::now(),
            kind: kind.into(),
            read: Some(false),
            to: None,
            reply_to: None,
            forwarded_from: None,
            edited_at: None,
            deleted: false,
            reactions: BTreeMap::new(),
            pinned: false,
        }
    }

    pub fn in_room(mut self, room: impl Into<String>) -> Self {
        self.room_name = Some(room.into());
        self
    }

    pub fn to_recipient(mut self, to: impl Into<String>) -> Self {
        self.to = Some(to.into());
        self
    }

    pub fn with_reply_to(mut self, reply_id: impl Into<String>) -> Self {
        self.reply_to = Some(reply_id.into());
        self
    }

    pub fn edit(&mut self, new_content: impl Into<String>) {
        self.content = new_content.into();
        self.edited_at = Some(Utc::now());
    }

    pub fn mark_deleted(&mut self) {
        self.deleted = true;
        self.content = "[Message deleted]".to_string();
        self.edited_at = Some(Utc::now());
    }

    pub fn toggle_reaction(&mut self, actor: &str, emoji: &str) {
        let actors = self.reactions.entry(emoji.to_string()).or_default();
        if let Some(pos) = actors.iter().position(|a| a == actor) {
            actors.remove(pos);
            if actors.is_empty() {
                self.reactions.remove(emoji);
            }
        } else {
            actors.push(actor.to_string());
        }
    }
}
