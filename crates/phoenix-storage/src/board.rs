//! Recovered backend-neutral contracts; no database implementation.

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
