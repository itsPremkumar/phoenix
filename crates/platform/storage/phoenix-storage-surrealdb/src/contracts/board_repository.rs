use crate::board::BoardMessage;
use async_trait::async_trait;
use phoenix_core::Result;

#[async_trait]
pub trait BoardRepository: Send + Sync {
    async fn post_board_message(
        &self,
        thread_id: Option<&str>,
        task_id: Option<&str>,
        topic: &str,
        from_agent: Option<&str>,
        content: &str,
    ) -> Result<BoardMessage>;

    async fn list_board_messages(
        &self,
        thread_id: Option<&str>,
        task_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BoardMessage>>;

    async fn mark_board_message_read(&self, id: &str) -> Result<bool>;
}
