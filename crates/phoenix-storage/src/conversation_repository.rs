//! Backend-neutral persistence contract for conversation threads and transcripts.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, ThreadId};
use std::sync::Arc;

use crate::{
    LEGACY_OWNER, MessageRow, OwnedResource, QueuedMessage, Store, ThreadAgentMessageRow,
    ThreadAgentRosterRow, ThreadArtifactRow, ThreadBranchRow, ThreadFeedbackRow, ThreadHistoryRow,
    ThreadRow, ThreadScheduledTaskRow, ThreadStateRow, ThreadSuggestionRow, ThreadUploadRow,
};

#[async_trait]
pub trait ConversationRepository: Send + Sync {
    /// Return a view whose reads and writes are restricted to one owner.
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ConversationRepository>;

    async fn create_thread(
        &self,
        id: ThreadId,
        title: Option<&str>,
        workspace: Option<&str>,
    ) -> Result<()>;

    async fn get_thread(&self, id: ThreadId) -> Result<Option<ThreadRow>>;
    /// Attach a thread to a bot profile in specialist chat mode.
    async fn set_thread_bot(&self, id: ThreadId, bot_id: &str) -> Result<bool>;
    async fn list_threads(&self, limit: usize) -> Result<Vec<ThreadRow>>;
    /// Return an owner-scoped page, ordered the same way as `list_threads`.
    ///
    /// The default preserves compatibility with adapters that only implement a
    /// bounded list. Backends with native offset support should override it.
    async fn list_threads_page(&self, offset: usize, limit: usize) -> Result<Vec<ThreadRow>> {
        let limit = limit.clamp(1, 500);
        let fetch = offset.saturating_add(limit).max(1);
        let rows = self.list_threads(fetch).await?;
        Ok(rows.into_iter().skip(offset).take(limit).collect())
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
    /// Fork an owned thread, copying its transcript through the optional message id.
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
    /// Return the newest bounded message window in chronological order.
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

    /// Thread attachments and operator feedback; implementations must enforce owner scope.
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

    /// Queue an instruction for the next turn of an owned thread.
    async fn queue_message(&self, id: ThreadId, content: &str) -> Result<QueuedMessage>;

    /// Atomically take queued instructions for an owned thread, oldest first.
    async fn take_queued_messages(&self, id: ThreadId) -> Result<Vec<QueuedMessage>>;
}

#[async_trait]
impl ConversationRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ConversationRepository> {
        Arc::new(ScopedSqliteConversationRepository {
            store: self.clone(),
            owner_id: owner_id.to_string(),
        })
    }

    async fn create_thread(
        &self,
        id: ThreadId,
        title: Option<&str>,
        workspace: Option<&str>,
    ) -> Result<()> {
        Store::create_thread(self, id, title, workspace).await
    }

    async fn get_thread(&self, id: ThreadId) -> Result<Option<ThreadRow>> {
        Store::get_thread(self, id).await
    }

    async fn set_thread_bot(&self, id: ThreadId, bot_id: &str) -> Result<bool> {
        Store::set_thread_bot(self, &id.to_string(), bot_id).await
    }

    async fn list_threads(&self, limit: usize) -> Result<Vec<ThreadRow>> {
        Store::list_threads(self, limit).await
    }

    async fn thread_mode(&self, id: ThreadId) -> Result<String> {
        Store::thread_mode(self, &id.to_string()).await
    }

    async fn set_thread_mode(&self, id: ThreadId, mode: &str) -> Result<bool> {
        Store::set_thread_mode(self, &id.to_string(), mode).await
    }

    async fn thread_session_name(&self, id: ThreadId) -> Result<Option<String>> {
        Store::thread_session_name(self, &id.to_string()).await
    }

    async fn set_thread_session_name(&self, id: ThreadId, name: &str) -> Result<bool> {
        Store::set_thread_session_name(self, &id.to_string(), name).await
    }

    async fn update_thread(
        &self,
        id: ThreadId,
        title: Option<&str>,
        workspace: Option<&str>,
    ) -> Result<bool> {
        Store::update_thread(self, id, title, workspace).await
    }

    async fn fork_thread(
        &self,
        source: ThreadId,
        new_id: ThreadId,
        name: Option<&str>,
        at_message_id: Option<&str>,
    ) -> Result<bool> {
        Store::fork_thread(
            self,
            &source.to_string(),
            &new_id.to_string(),
            name,
            at_message_id,
        )
        .await
    }

    async fn delete_thread(&self, id: ThreadId) -> Result<bool> {
        Store::delete_thread(self, id).await
    }

    async fn insert_message(&self, message: &MessageRow) -> Result<()> {
        Store::insert_message(self, message).await
    }

    async fn list_messages(&self, id: ThreadId, limit: usize) -> Result<Vec<MessageRow>> {
        Store::list_messages(self, id, limit).await
    }

    async fn list_recent_messages(&self, id: ThreadId, limit: usize) -> Result<Vec<MessageRow>> {
        Store::list_messages(self, id, limit).await
    }

    async fn list_run_messages(&self, run_id: &str, limit: usize) -> Result<Vec<MessageRow>> {
        Store::list_messages_for_run(self, run_id, limit).await
    }

    async fn list_thread_state(&self, id: ThreadId) -> Result<Vec<ThreadStateRow>> {
        Store::list_thread_state(self, &id.to_string()).await
    }

    async fn set_thread_state(&self, id: ThreadId, key: &str, value: &str) -> Result<()> {
        Store::set_thread_state(self, &id.to_string(), key, value).await
    }

    async fn list_thread_history(
        &self,
        id: ThreadId,
        limit: usize,
    ) -> Result<Vec<ThreadHistoryRow>> {
        Store::list_thread_history(self, &id.to_string(), limit).await
    }

    async fn append_thread_history(&self, row: &ThreadHistoryRow) -> Result<i64> {
        Store::append_thread_history(self, row).await
    }

    async fn insert_thread_branch(&self, row: &ThreadBranchRow) -> Result<()> {
        Store::insert_thread_branch(self, row).await
    }

    async fn insert_thread_artifact(&self, row: &ThreadArtifactRow) -> Result<()> {
        Store::insert_thread_artifact(self, row).await
    }
    async fn list_thread_artifacts(
        &self,
        thread_id: &str,
        run_id: Option<&str>,
    ) -> Result<Vec<ThreadArtifactRow>> {
        Store::list_thread_artifacts(self, thread_id, run_id).await
    }
    async fn insert_thread_feedback(&self, row: &ThreadFeedbackRow) -> Result<()> {
        Store::insert_thread_feedback(self, row).await
    }
    async fn list_thread_feedback(
        &self,
        thread_id: &str,
        run_id: Option<&str>,
    ) -> Result<Vec<ThreadFeedbackRow>> {
        Store::list_thread_feedback(self, thread_id, run_id).await
    }
    async fn delete_thread_feedback(&self, thread_id: &str, feedback_id: &str) -> Result<bool> {
        Store::delete_thread_feedback_for_thread(self, thread_id, feedback_id).await
    }
    async fn insert_thread_upload(&self, row: &ThreadUploadRow) -> Result<()> {
        Store::insert_thread_upload(self, row).await
    }
    async fn list_thread_uploads(&self, thread_id: &str) -> Result<Vec<ThreadUploadRow>> {
        Store::list_thread_uploads(self, thread_id).await
    }
    async fn delete_thread_upload(&self, thread_id: &str, filename: &str) -> Result<bool> {
        Store::delete_thread_upload(self, thread_id, filename).await
    }
    async fn insert_thread_agent_message(&self, row: &ThreadAgentMessageRow) -> Result<()> {
        Store::insert_thread_agent_message(self, row).await
    }
    async fn list_thread_agent_messages(
        &self,
        thread_id: &str,
        agent: Option<&str>,
    ) -> Result<Vec<ThreadAgentMessageRow>> {
        Store::list_thread_agent_messages(self, thread_id, agent).await
    }
    async fn list_thread_suggestions(&self, thread_id: &str) -> Result<Vec<ThreadSuggestionRow>> {
        Store::list_thread_suggestions(self, thread_id).await
    }
    async fn insert_thread_scheduled_task(&self, row: &ThreadScheduledTaskRow) -> Result<()> {
        Store::insert_thread_scheduled_task(self, row).await
    }
    async fn list_thread_scheduled_tasks(
        &self,
        thread_id: &str,
    ) -> Result<Vec<ThreadScheduledTaskRow>> {
        Store::list_thread_scheduled_tasks(self, thread_id).await
    }
    async fn upsert_thread_agent_roster(
        &self,
        thread_id: &str,
        agent_name: &str,
        role: Option<&str>,
        status: &str,
    ) -> Result<()> {
        Store::upsert_thread_agent_roster(self, thread_id, agent_name, role, status).await
    }
    async fn list_thread_agent_roster(&self, thread_id: &str) -> Result<Vec<ThreadAgentRosterRow>> {
        Store::list_thread_agent_roster(self, thread_id).await
    }

    async fn queue_message(&self, id: ThreadId, content: &str) -> Result<QueuedMessage> {
        Store::queue_message(self, id, content).await
    }

    async fn take_queued_messages(&self, id: ThreadId) -> Result<Vec<QueuedMessage>> {
        Store::take_queued_messages(self, id).await
    }
}

struct ScopedSqliteConversationRepository {
    store: Store,
    owner_id: String,
}

impl ScopedSqliteConversationRepository {
    async fn ensure_owned(&self, id: &str) -> Result<()> {
        match self
            .store
            .resource_owner(OwnedResource::Threads, id)
            .await?
        {
            Some(owner) if owner == LEGACY_OWNER || owner == self.owner_id => Ok(()),
            Some(_) | None => Err(PhoenixError::NotFound {
                entity: "thread",
                id: id.to_string(),
            }),
        }
    }
}

#[async_trait]
impl ConversationRepository for ScopedSqliteConversationRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ConversationRepository> {
        Arc::new(Self {
            store: self.store.clone(),
            owner_id: owner_id.to_string(),
        })
    }

    async fn create_thread(
        &self,
        id: ThreadId,
        title: Option<&str>,
        workspace: Option<&str>,
    ) -> Result<()> {
        self.store.create_thread(id, title, workspace).await?;
        if !self
            .store
            .set_resource_owner(OwnedResource::Threads, &id.to_string(), &self.owner_id)
            .await?
        {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: id.to_string(),
            });
        }
        Ok(())
    }

    async fn get_thread(&self, id: ThreadId) -> Result<Option<ThreadRow>> {
        let id_string = id.to_string();
        match self
            .store
            .resource_owner(OwnedResource::Threads, &id_string)
            .await?
        {
            Some(owner) if owner == LEGACY_OWNER || owner == self.owner_id => {
                self.store.get_thread(id).await
            }
            Some(_) | None => Ok(None),
        }
    }

    async fn set_thread_bot(&self, id: ThreadId, bot_id: &str) -> Result<bool> {
        if self.get_thread(id).await?.is_none() {
            return Ok(false);
        }
        self.store.set_thread_bot(&id.to_string(), bot_id).await
    }

    async fn list_threads(&self, limit: usize) -> Result<Vec<ThreadRow>> {
        let ids = self
            .store
            .list_owned_ids(OwnedResource::Threads, &self.owner_id, limit)
            .await?;
        let allowed = ids.into_iter().collect::<std::collections::HashSet<_>>();
        Ok(self
            .store
            .list_threads(limit)
            .await?
            .into_iter()
            .filter(|row| allowed.contains(&row.id))
            .collect())
    }

    async fn thread_mode(&self, id: ThreadId) -> Result<String> {
        self.ensure_owned(&id.to_string()).await?;
        self.store.thread_mode(&id.to_string()).await
    }

    async fn set_thread_mode(&self, id: ThreadId, mode: &str) -> Result<bool> {
        self.ensure_owned(&id.to_string()).await?;
        self.store.set_thread_mode(&id.to_string(), mode).await
    }

    async fn thread_session_name(&self, id: ThreadId) -> Result<Option<String>> {
        self.ensure_owned(&id.to_string()).await?;
        self.store.thread_session_name(&id.to_string()).await
    }

    async fn set_thread_session_name(&self, id: ThreadId, name: &str) -> Result<bool> {
        self.ensure_owned(&id.to_string()).await?;
        self.store
            .set_thread_session_name(&id.to_string(), name)
            .await
    }

    async fn delete_thread(&self, id: ThreadId) -> Result<bool> {
        if self.get_thread(id).await?.is_none() {
            return Ok(false);
        }
        self.store.delete_thread(id).await
    }

    async fn update_thread(
        &self,
        id: ThreadId,
        title: Option<&str>,
        workspace: Option<&str>,
    ) -> Result<bool> {
        self.ensure_owned(&id.to_string()).await?;
        self.store.update_thread(id, title, workspace).await
    }

    async fn fork_thread(
        &self,
        source: ThreadId,
        new_id: ThreadId,
        name: Option<&str>,
        at_message_id: Option<&str>,
    ) -> Result<bool> {
        if self.get_thread(source).await?.is_none() {
            return Ok(false);
        }
        if !self
            .store
            .fork_thread(
                &source.to_string(),
                &new_id.to_string(),
                name,
                at_message_id,
            )
            .await?
        {
            return Ok(false);
        }
        if !self
            .store
            .set_resource_owner(OwnedResource::Threads, &new_id.to_string(), &self.owner_id)
            .await?
        {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: new_id.to_string(),
            });
        }
        Ok(true)
    }

    async fn insert_message(&self, message: &MessageRow) -> Result<()> {
        self.ensure_owned(&message.thread_id).await?;
        self.store.insert_message(message).await
    }

    async fn list_messages(&self, id: ThreadId, limit: usize) -> Result<Vec<MessageRow>> {
        self.ensure_owned(&id.to_string()).await?;
        self.store.list_messages(id, limit).await
    }

    async fn list_recent_messages(&self, id: ThreadId, limit: usize) -> Result<Vec<MessageRow>> {
        self.ensure_owned(&id.to_string()).await?;
        self.store.list_messages(id, limit).await
    }

    async fn list_run_messages(&self, run_id: &str, limit: usize) -> Result<Vec<MessageRow>> {
        let run_id = run_id
            .parse()
            .map_err(|error: phoenix_core::ids::IdParseError| {
                PhoenixError::Invalid(format!("invalid run id: {error}"))
            })?;
        let Some(run) = self.store.get_run(run_id).await? else {
            return Err(PhoenixError::NotFound {
                entity: "run",
                id: run_id.to_string(),
            });
        };
        self.ensure_owned(&run.thread_id).await?;
        self.store
            .list_messages_for_run(&run_id.to_string(), limit)
            .await
    }

    async fn list_thread_state(&self, id: ThreadId) -> Result<Vec<ThreadStateRow>> {
        self.ensure_owned(&id.to_string()).await?;
        self.store.list_thread_state(&id.to_string()).await
    }

    async fn set_thread_state(&self, id: ThreadId, key: &str, value: &str) -> Result<()> {
        self.ensure_owned(&id.to_string()).await?;
        self.store
            .set_thread_state(&id.to_string(), key, value)
            .await
    }

    async fn list_thread_history(
        &self,
        id: ThreadId,
        limit: usize,
    ) -> Result<Vec<ThreadHistoryRow>> {
        self.ensure_owned(&id.to_string()).await?;
        self.store.list_thread_history(&id.to_string(), limit).await
    }

    async fn append_thread_history(&self, row: &ThreadHistoryRow) -> Result<i64> {
        self.ensure_owned(&row.thread_id).await?;
        self.store.append_thread_history(row).await
    }

    async fn insert_thread_branch(&self, row: &ThreadBranchRow) -> Result<()> {
        self.ensure_owned(&row.thread_id).await?;
        self.store.insert_thread_branch(row).await
    }

    async fn insert_thread_artifact(&self, row: &ThreadArtifactRow) -> Result<()> {
        self.ensure_owned(&row.thread_id).await?;
        self.store.insert_thread_artifact(row).await
    }
    async fn list_thread_artifacts(
        &self,
        thread_id: &str,
        run_id: Option<&str>,
    ) -> Result<Vec<ThreadArtifactRow>> {
        self.ensure_owned(thread_id).await?;
        self.store.list_thread_artifacts(thread_id, run_id).await
    }
    async fn insert_thread_feedback(&self, row: &ThreadFeedbackRow) -> Result<()> {
        self.ensure_owned(&row.thread_id).await?;
        self.store.insert_thread_feedback(row).await
    }
    async fn list_thread_feedback(
        &self,
        thread_id: &str,
        run_id: Option<&str>,
    ) -> Result<Vec<ThreadFeedbackRow>> {
        self.ensure_owned(thread_id).await?;
        self.store.list_thread_feedback(thread_id, run_id).await
    }
    async fn delete_thread_feedback(&self, thread_id: &str, feedback_id: &str) -> Result<bool> {
        self.ensure_owned(thread_id).await?;
        self.store
            .delete_thread_feedback_for_thread(thread_id, feedback_id)
            .await
    }
    async fn insert_thread_upload(&self, row: &ThreadUploadRow) -> Result<()> {
        self.ensure_owned(&row.thread_id).await?;
        self.store.insert_thread_upload(row).await
    }
    async fn list_thread_uploads(&self, thread_id: &str) -> Result<Vec<ThreadUploadRow>> {
        self.ensure_owned(thread_id).await?;
        self.store.list_thread_uploads(thread_id).await
    }
    async fn delete_thread_upload(&self, thread_id: &str, filename: &str) -> Result<bool> {
        self.ensure_owned(thread_id).await?;
        self.store.delete_thread_upload(thread_id, filename).await
    }
    async fn insert_thread_agent_message(&self, row: &ThreadAgentMessageRow) -> Result<()> {
        self.ensure_owned(&row.thread_id).await?;
        self.store.insert_thread_agent_message(row).await
    }
    async fn list_thread_agent_messages(
        &self,
        thread_id: &str,
        agent: Option<&str>,
    ) -> Result<Vec<ThreadAgentMessageRow>> {
        self.ensure_owned(thread_id).await?;
        self.store
            .list_thread_agent_messages(thread_id, agent)
            .await
    }
    async fn list_thread_suggestions(&self, thread_id: &str) -> Result<Vec<ThreadSuggestionRow>> {
        self.ensure_owned(thread_id).await?;
        self.store.list_thread_suggestions(thread_id).await
    }
    async fn insert_thread_scheduled_task(&self, row: &ThreadScheduledTaskRow) -> Result<()> {
        self.ensure_owned(&row.thread_id).await?;
        self.store.insert_thread_scheduled_task(row).await
    }
    async fn list_thread_scheduled_tasks(
        &self,
        thread_id: &str,
    ) -> Result<Vec<ThreadScheduledTaskRow>> {
        self.ensure_owned(thread_id).await?;
        self.store.list_thread_scheduled_tasks(thread_id).await
    }
    async fn upsert_thread_agent_roster(
        &self,
        thread_id: &str,
        agent_name: &str,
        role: Option<&str>,
        status: &str,
    ) -> Result<()> {
        self.ensure_owned(thread_id).await?;
        self.store
            .upsert_thread_agent_roster(thread_id, agent_name, role, status)
            .await
    }
    async fn list_thread_agent_roster(&self, thread_id: &str) -> Result<Vec<ThreadAgentRosterRow>> {
        self.ensure_owned(thread_id).await?;
        self.store.list_thread_agent_roster(thread_id).await
    }

    async fn queue_message(&self, id: ThreadId, content: &str) -> Result<QueuedMessage> {
        self.ensure_owned(&id.to_string()).await?;
        self.store.queue_message(id, content).await
    }

    async fn take_queued_messages(&self, id: ThreadId) -> Result<Vec<QueuedMessage>> {
        self.ensure_owned(&id.to_string()).await?;
        self.store.take_queued_messages(id).await
    }
}
