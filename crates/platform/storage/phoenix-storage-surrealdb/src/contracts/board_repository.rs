//! The coordination-board repository contract.
//!
//! The board is how cooperating agents leave durable notes for each other: a
//! worker finishing a task posts what it found, and the next worker on that task
//! reads it back. Messages belong to a thread, a task, or both, so a reader can
//! ask for exactly the conversation it is walking into.

use crate::board::BoardMessage;
use async_trait::async_trait;
use phoenix_core::Result;

#[async_trait]
pub trait BoardRepository: Send + Sync {
    /// Post a message for other agents. At least one of `thread_id` and `task_id`
    /// must be present: a message addressed to nothing is never readable.
    async fn post_board_message(
        &self,
        thread_id: Option<&str>,
        task_id: Option<&str>,
        topic: &str,
        from_agent: Option<&str>,
        content: &str,
    ) -> Result<BoardMessage>;

    /// Read board messages, newest first, filtered by thread and/or task.
    async fn list_board_messages(
        &self,
        thread_id: Option<&str>,
        task_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BoardMessage>>;

    /// Mark a message read. Returns whether an open message was found and marked;
    /// marking an unknown or already-read message is not an error.
    async fn mark_board_message_read(&self, id: &str) -> Result<bool>;
}
