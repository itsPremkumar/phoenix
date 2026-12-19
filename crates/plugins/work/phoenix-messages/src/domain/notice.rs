//! Compact system notices in a room transcript.
//!
//! ACKs, pause notices and bot-turn failures are rows in the same store as
//! chat messages, but they are not messages a member wrote. A transcript read
//! separates them so a notice never shows up as a chat turn (and never looks
//! like a bot reply).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::message::ChatMessage;

/// One compact system notice rendered from a stored system row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemNotice {
    pub id: String,
    pub kind: String,
    pub content: String,
    pub at: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

impl SystemNotice {
    /// The compact notice for a system row; `None` for a chat message.
    pub fn from_message(message: &ChatMessage) -> Option<Self> {
        message.is_system_notice().then(|| Self {
            id: message.id.clone(),
            kind: message.kind.clone(),
            content: message.content.clone(),
            at: message.at,
            reply_to: message.reply_to.clone(),
            to: message.to.clone(),
        })
    }
}

/// A room read split into the chat transcript and its system notices.
#[derive(Debug, Clone, Default)]
pub struct RoomTranscript {
    pub messages: Vec<ChatMessage>,
    pub notices: Vec<SystemNotice>,
}

impl RoomTranscript {
    /// Split stored rows, preserving the order of each side.
    pub fn partition(rows: Vec<ChatMessage>) -> Self {
        let mut transcript = Self::default();
        for row in rows {
            match SystemNotice::from_message(&row) {
                Some(notice) => transcript.notices.push(notice),
                None => transcript.messages.push(row),
            }
        }
        transcript
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notice_is_split_out_of_the_transcript_and_kept() {
        let rows = vec![
            ChatMessage::new("m1", "operator", "hello", "note"),
            ChatMessage::new("ack", "system", "Acknowledged by @alice", "system_ack")
                .with_reply_to("m1"),
            ChatMessage::new("m2", "alice", "hi", "bot_reply"),
        ];
        let transcript = RoomTranscript::partition(rows);
        assert_eq!(
            transcript
                .messages
                .iter()
                .map(|message| message.id.as_str())
                .collect::<Vec<_>>(),
            vec!["m1", "m2"]
        );
        assert_eq!(transcript.notices.len(), 1);
        assert_eq!(transcript.notices[0].id, "ack");
        assert_eq!(transcript.notices[0].kind, "system_ack");
        assert_eq!(transcript.notices[0].reply_to.as_deref(), Some("m1"));
    }

    #[test]
    fn a_chat_only_room_has_no_notices() {
        let transcript = RoomTranscript::partition(vec![ChatMessage::new(
            "m1", "operator", "hello", "note",
        )]);
        assert_eq!(transcript.messages.len(), 1);
        assert!(transcript.notices.is_empty());
    }
}
