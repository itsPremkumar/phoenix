//! Thread and task coordination-board message records.

/// A message an agent posted for its peers, not yet read.
pub const STATUS_OPEN: &str = "open";
/// A message a reader acknowledged through the mark-read path.
pub const STATUS_READ: &str = "read";

/// The longest topic a board message may carry. A topic labels the thread of
/// conversation the message belongs to, not the message itself.
pub const TOPIC_MAX_BYTES: usize = 256;

/// The longest body a board message may carry. Board messages ride into peer
/// prompts as untrusted context, so an unbounded body would let one agent spend
/// another agent's whole context window.
pub const CONTENT_MAX_BYTES: usize = 16_384;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardMessage {
    pub id: String,
    pub thread_id: Option<String>,
    pub task_id: Option<String>,
    pub topic: String,
    pub from_agent: Option<String>,
    pub content: String,
    pub status: String,
    pub created_at: String,
}
