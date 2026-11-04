//! Channel bindings, inbound/outbound messages, and durable outbox records.

use chrono::Utc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelBinding {
    pub channel: String,
    pub chat_id: String,
    pub thread_id: String,
    pub principal_id: Option<String>,
    pub owner_id: Option<String>,
    pub label: Option<String>,
    pub active: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelMessage {
    pub id: String,
    pub channel: String,
    pub chat_id: String,
    pub direction: String,
    pub thread_id: Option<String>,
    pub run_id: Option<String>,
    pub message_id: Option<String>,
    pub body: Option<String>,
    pub media_kind: Option<String>,
    pub media_ref: Option<String>,
    pub status: String,
    pub error: Option<String>,
    pub idempotency_key: Option<String>,
    pub created_at: String,
    pub sent_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxEntry {
    pub id: String,
    pub channel: String,
    pub chat_id: String,
    pub payload: String,
    pub attempts: i64,
    pub next_attempt_at: Option<String>,
    pub status: String,
    pub error: Option<String>,
    pub idempotency_key: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

pub fn queued_at() -> String {
    Utc::now().to_rfc3339()
}
