//! Backend-neutral persistence contract for conversation threads and transcripts.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, ThreadId};
use std::sync::Arc;

use crate::{
    LEGACY_OWNER, MessageRow, OwnedResource, QueuedMessage, Store, ThreadBranchRow,
    ThreadHistoryRow, ThreadRow, ThreadStateRow,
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
    async fn list_threads(&self, limit: usize) -> Result<Vec<ThreadRow>>;
    async fn update_thread(
        &self,
        id: ThreadId,
        title: Option<&str>,
        workspace: Option<&str>,
    ) -> Result<bool>;
    async fn delete_thread(&self, id: ThreadId) -> Result<bool>;
    async fn insert_message(&self, message: &MessageRow) -> Result<()>;
    async fn list_messages(&self, id: ThreadId, limit: usize) -> Result<Vec<MessageRow>>;

    async fn list_thread_state(&self, id: ThreadId) -> Result<Vec<ThreadStateRow>>;
    async fn set_thread_state(&self, id: ThreadId, key: &str, value: &str) -> Result<()>;
    async fn list_thread_history(&self, id: ThreadId, limit: usize) -> Result<Vec<ThreadHistoryRow>>;
    async fn append_thread_history(&self, row: &ThreadHistoryRow) -> Result<i64>;
    async fn insert_thread_branch(&self, row: &ThreadBranchRow) -> Result<()>;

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

    async fn list_threads(&self, limit: usize) -> Result<Vec<ThreadRow>> {
        Store::list_threads(self, limit).await
    }

    async fn update_thread(
        &self,
        id: ThreadId,
        title: Option<&str>,
        workspace: Option<&str>,
    ) -> Result<bool> {
        Store::update_thread(self, id, title, workspace).await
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

    async fn list_thread_state(&self, id: ThreadId) -> Result<Vec<ThreadStateRow>> {
        Store::list_thread_state(self, &id.to_string()).await
    }

    async fn set_thread_state(&self, id: ThreadId, key: &str, value: &str) -> Result<()> {
        Store::set_thread_state(self, &id.to_string(), key, value).await
    }

    async fn list_thread_history(&self, id: ThreadId, limit: usize) -> Result<Vec<ThreadHistoryRow>> {
        Store::list_thread_history(self, &id.to_string(), limit).await
    }

    async fn append_thread_history(&self, row: &ThreadHistoryRow) -> Result<i64> {
        Store::append_thread_history(self, row).await
    }

    async fn insert_thread_branch(&self, row: &ThreadBranchRow) -> Result<()> {
        Store::insert_thread_branch(self, row).await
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

    async fn insert_message(&self, message: &MessageRow) -> Result<()> {
        self.ensure_owned(&message.thread_id).await?;
        self.store.insert_message(message).await
    }

    async fn list_messages(&self, id: ThreadId, limit: usize) -> Result<Vec<MessageRow>> {
        self.ensure_owned(&id.to_string()).await?;
        self.store.list_messages(id, limit).await
    }

    async fn list_thread_state(&self, id: ThreadId) -> Result<Vec<ThreadStateRow>> {
        self.ensure_owned(&id.to_string()).await?;
        self.store.list_thread_state(&id.to_string()).await
    }

    async fn set_thread_state(&self, id: ThreadId, key: &str, value: &str) -> Result<()> {
        self.ensure_owned(&id.to_string()).await?;
        self.store.set_thread_state(&id.to_string(), key, value).await
    }

    async fn list_thread_history(&self, id: ThreadId, limit: usize) -> Result<Vec<ThreadHistoryRow>> {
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

    async fn queue_message(&self, id: ThreadId, content: &str) -> Result<QueuedMessage> {
        self.ensure_owned(&id.to_string()).await?;
        self.store.queue_message(id, content).await
    }

    async fn take_queued_messages(&self, id: ThreadId) -> Result<Vec<QueuedMessage>> {
        self.ensure_owned(&id.to_string()).await?;
        self.store.take_queued_messages(id).await
    }
}
