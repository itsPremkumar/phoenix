//! Queued conversation message record types.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedMessage {
    pub id: String,
    pub thread_id: String,
    pub content: String,
    pub created_at: String,
}
