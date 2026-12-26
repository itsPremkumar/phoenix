use crate::{
    MessageRow, QueuedMessage, ThreadAgentMessageRow, ThreadAgentRosterRow, ThreadArtifactRow,
    ThreadBranchRow, ThreadFeedbackRow, ThreadHistoryRow, ThreadRow, ThreadScheduledTaskRow,
    ThreadStateRow, ThreadSuggestionRow, ThreadUploadRow,
};
use async_trait::async_trait;
use phoenix_core::{Result, ThreadId};
use std::sync::Arc;

#[async_trait]
pub trait ConversationRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ConversationRepository>;
    async fn create_thread(
        &self,
        id: ThreadId,
        title: Option<&str>,
        workspace: Option<&str>,
    ) -> Result<()>;
    async fn get_thread(&self, id: ThreadId) -> Result<Option<ThreadRow>>;
    async fn set_thread_bot(&self, id: ThreadId, bot_id: &str) -> Result<bool>;
    async fn thread_bot(&self, id: ThreadId) -> Result<Option<String>>;
    async fn list_threads(&self, limit: usize) -> Result<Vec<ThreadRow>>;
    async fn list_threads_page(&self, offset: usize, limit: usize) -> Result<Vec<ThreadRow>> {
        let limit = limit.clamp(1, 500);
        let fetch = offset.saturating_add(limit).max(1);
        let rows = self.list_threads(fetch).await?;
        Ok(rows.into_iter().skip(offset).take(limit).collect())
    }
    /// How many threads this scope holds in total.
    ///
    /// The default reports the operation as unavailable instead of reading
    /// every row through [`Self::list_threads`]; a backend that can answer
    /// with a COUNT query overrides it.
    async fn count_threads(&self) -> Result<usize> {
        Err(phoenix_core::PhoenixError::Unavailable(
            "thread counting is not implemented by this backend".into(),
        ))
    }
    async fn thread_mode(&self, id: ThreadId) -> Result<String>;
    async fn set_thread_mode(&self, id: ThreadId, mode: &str) -> Result<bool>;
    async fn thread_session_name(&self, id: ThreadId) -> Result<Option<String>>;
    async fn set_thread_session_name(&self, id: ThreadId, name: &str) -> Result<bool>;
    async fn update_thread(
        &self,
        id: ThreadId,
        title: Option<&str>,
        workspace: Option<&str>,
    ) -> Result<bool>;
    async fn fork_thread(
        &self,
        source: ThreadId,
        new_id: ThreadId,
        name: Option<&str>,
        at_message_id: Option<&str>,
    ) -> Result<bool>;
    async fn delete_thread(&self, id: ThreadId) -> Result<bool>;
    async fn insert_message(&self, message: &MessageRow) -> Result<()>;
    async fn list_messages(&self, id: ThreadId, limit: usize) -> Result<Vec<MessageRow>>;
    async fn list_recent_messages(&self, id: ThreadId, limit: usize) -> Result<Vec<MessageRow>>;
    async fn list_run_messages(&self, run_id: &str, limit: usize) -> Result<Vec<MessageRow>>;
    async fn list_thread_state(&self, id: ThreadId) -> Result<Vec<ThreadStateRow>>;
    async fn set_thread_state(&self, id: ThreadId, key: &str, value: &str) -> Result<()>;
    async fn list_thread_history(
        &self,
        id: ThreadId,
        limit: usize,
    ) -> Result<Vec<ThreadHistoryRow>>;
    async fn append_thread_history(&self, row: &ThreadHistoryRow) -> Result<i64>;
    async fn insert_thread_branch(&self, row: &ThreadBranchRow) -> Result<()>;
    async fn list_thread_branches(&self, id: ThreadId) -> Result<Vec<ThreadBranchRow>>;
    async fn insert_thread_artifact(&self, row: &ThreadArtifactRow) -> Result<()>;
    async fn list_thread_artifacts(
        &self,
        thread_id: &str,
        run_id: Option<&str>,
    ) -> Result<Vec<ThreadArtifactRow>>;
    async fn insert_thread_feedback(&self, row: &ThreadFeedbackRow) -> Result<()>;
    async fn list_thread_feedback(
        &self,
        thread_id: &str,
        run_id: Option<&str>,
    ) -> Result<Vec<ThreadFeedbackRow>>;
    async fn delete_thread_feedback(&self, thread_id: &str, feedback_id: &str) -> Result<bool>;
    async fn insert_thread_upload(&self, row: &ThreadUploadRow) -> Result<()>;
    async fn list_thread_uploads(&self, thread_id: &str) -> Result<Vec<ThreadUploadRow>>;
    async fn delete_thread_upload(&self, thread_id: &str, filename: &str) -> Result<bool>;
    async fn insert_thread_agent_message(&self, row: &ThreadAgentMessageRow) -> Result<()>;
    async fn list_thread_agent_messages(
        &self,
        thread_id: &str,
        agent: Option<&str>,
    ) -> Result<Vec<ThreadAgentMessageRow>>;
    async fn list_thread_suggestions(&self, thread_id: &str) -> Result<Vec<ThreadSuggestionRow>>;
    async fn insert_thread_scheduled_task(&self, row: &ThreadScheduledTaskRow) -> Result<()>;
    async fn list_thread_scheduled_tasks(
        &self,
        thread_id: &str,
    ) -> Result<Vec<ThreadScheduledTaskRow>>;
    async fn upsert_thread_agent_roster(
        &self,
        thread_id: &str,
        agent_name: &str,
        role: Option<&str>,
        status: &str,
    ) -> Result<()>;
    async fn list_thread_agent_roster(&self, thread_id: &str) -> Result<Vec<ThreadAgentRosterRow>>;
    async fn queue_message(&self, id: ThreadId, content: &str) -> Result<QueuedMessage>;
    async fn list_queued_messages(&self, id: ThreadId, limit: usize) -> Result<Vec<QueuedMessage>>;
    async fn take_queued_messages(&self, id: ThreadId) -> Result<Vec<QueuedMessage>>;
}
