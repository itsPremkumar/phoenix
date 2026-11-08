//! Cross-session presence, inbox delivery, expiration, and repository contract.

use async_trait::async_trait;
use phoenix_core::Result;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageStatus {
    Delivered,
    Held,
    Refused,
    Expired,
    Read,
}

impl MessageStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            MessageStatus::Delivered => "delivered",
            MessageStatus::Held => "held",
            MessageStatus::Refused => "refused",
            MessageStatus::Expired => "expired",
            MessageStatus::Read => "read",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "delivered" => MessageStatus::Delivered,
            "held" => MessageStatus::Held,
            "refused" => MessageStatus::Refused,
            "expired" => MessageStatus::Expired,
            "read" => MessageStatus::Read,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionPeerRow {
    pub id: String,
    pub session_id: String,
    pub name: String,
    pub working_directory: Option<String>,
    pub machine_id: String,
    pub mode: String,
    pub status: String,
    pub inbox_bound: bool,
    pub last_seen_at: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionMessageRow {
    pub id: String,
    pub from_session_id: String,
    pub to_session_id: String,
    pub from_name: String,
    pub to_name: String,
    pub body: String,
    pub status: String,
    pub reason: Option<String>,
    pub sender_machine: String,
    pub created_at: String,
    pub expires_at: Option<String>,
    pub read_at: Option<String>,
}

/// Durable proof that an inbox message entered the canonical transcript. A
/// transport-level `read` flag alone is not this receipt.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionInputReceipt {
    pub input_id: String,
    pub message_id: String,
    pub thread_id: String,
    pub run_id: String,
    pub taken_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeerResolution {
    Found(Box<SessionPeerRow>),
    NotFound,
    Ambiguous(Vec<String>),
}

#[async_trait]
pub trait CrossSessionRepository: Send + Sync {
    fn supports_transcript_receipts(&self) -> bool {
        false
    }

    /// Commit the transcript message and inbox-consumption receipt atomically.
    /// Older providers must refuse rather than acknowledge an unread message.
    async fn consume_session_message_into_history(
        &self,
        _input_id: &str,
        _message: &crate::MessageRow,
    ) -> Result<bool> {
        Err(phoenix_core::PhoenixError::Unavailable(
            "session provider does not support durable transcript receipts".into(),
        ))
    }

    async fn session_input_receipt(&self, _input_id: &str) -> Result<Option<SessionInputReceipt>> {
        Ok(None)
    }

    fn scoped_to(&self, _owner_id: &str) -> Arc<dyn CrossSessionRepository>;
    async fn register_session_peer(&self, peer: &SessionPeerRow) -> Result<()>;
    async fn list_session_peers(&self, only_bound: bool) -> Result<Vec<SessionPeerRow>>;
    async fn resolve_session_peer(&self, name: &str) -> Result<PeerResolution>;
    async fn touch_session_peer(&self, name: &str, status: &str) -> Result<bool>;
    async fn unregister_session_peer(&self, name: &str) -> Result<bool>;
    async fn reap_stale_session_peers(&self, older_than: &str) -> Result<usize>;
    async fn insert_session_message(&self, message: &SessionMessageRow) -> Result<()>;
    async fn list_session_messages(
        &self,
        to_session_id: &str,
        limit: usize,
    ) -> Result<Vec<SessionMessageRow>>;
    async fn list_unread_session_messages(
        &self,
        to_session_id: &str,
    ) -> Result<Vec<SessionMessageRow>>;
    async fn set_session_message_status(
        &self,
        id: &str,
        status: MessageStatus,
        reason: Option<&str>,
    ) -> Result<bool>;
    async fn mark_session_message_read(&self, id: &str) -> Result<bool>;
    async fn expire_held_session_messages(&self, now: &str) -> Result<usize>;
    async fn count_held_session_messages(&self, to_session_id: &str) -> Result<i64>;
}
