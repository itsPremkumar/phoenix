pub const STATUS_OPEN: &str = "open";
pub const STATUS_READ: &str = "read";

pub const TOPIC_MAX_BYTES: usize = 256;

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
