//! Agent-to-agent direct messaging, inbox queues, and threads.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InboxMessage {
    pub id: String,
    pub from_bot: String,
    pub to_bot: Option<String>,
    pub swarm_id: Option<String>,
    pub content: String,
    pub status: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotInbox {
    pub messages: Vec<InboxMessage>,
    pub unread_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotChatSummary {
    pub bot_name: String,
    pub canonical_thread_id: String,
    pub unread_count: u64,
    pub soul: String,
    pub role: String,
}
