//! Phoenix conversation contract backed by SurrealDB's transactional core.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, ThreadId};
use phoenix_storage::{ConversationRepository, MessageRow, ThreadRow};
use std::{str::FromStr, sync::Arc};
use surrealdb::types::{Datetime, RecordId, RecordIdKey};

use crate::{MessageRecord, SurrealCoreStore, ThreadRecord};

#[derive(Clone)]
pub struct SurrealConversationRepository {
    core: SurrealCoreStore,
    owner_id: String,
}

impl SurrealConversationRepository {
    pub fn new(core: SurrealCoreStore, owner_id: impl Into<String>) -> Self {
        Self {
            core,
            owner_id: owner_id.into(),
        }
    }

    fn storage_error(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    fn parse_time(value: &str) -> Result<Datetime> {
        value
            .parse::<Datetime>()
            .map_err(|error| PhoenixError::Invalid(format!("invalid message timestamp: {error}")))
    }

    fn thread_row(row: ThreadRecord) -> Result<ThreadRow> {
        Ok(ThreadRow {
            id: row.record_id,
            title: row.title,
            workspace: row.workspace,
            created_at: row.created_at.to_string(),
            updated_at: row.updated_at.to_string(),
        })
    }

    fn message_row(row: MessageRecord) -> MessageRow {
        MessageRow {
            id: row.record_id,
            thread_id: Self::record_key(&row.thread_id.key),
            role: row.role,
            parts: row.parts,
            tool_calls: row.tool_calls,
            tool_call_id: row.tool_call_id,
            name: row.name,
            created_at: row.created_at.to_string(),
            run_id: row.run_id.map(|id| Self::record_key(&id.key)),
        }
    }

    fn record_key(key: &RecordIdKey) -> String {
        match key {
            RecordIdKey::String(value) => value.clone(),
            RecordIdKey::Uuid(value) => value.to_string(),
            RecordIdKey::Number(value) => value.to_string(),
            _ => serde_json::to_string(key).unwrap_or_default(),
        }
    }
}

#[async_trait]
impl ConversationRepository for SurrealConversationRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ConversationRepository> {
        Arc::new(Self::new(self.core.clone(), owner_id))
    }

    async fn create_thread(
        &self,
        id: ThreadId,
        title: Option<&str>,
        workspace: Option<&str>,
    ) -> Result<()> {
        let now = Datetime::now();
        self.core
            .create_thread(&ThreadRecord {
                id: RecordId::new("thread", id.to_string()),
                record_id: id.to_string(),
                owner_id: self.owner_id.clone(),
                title: title.map(str::to_string),
                workspace: workspace.map(str::to_string),
                created_at: now,
                updated_at: now,
            })
            .await
            .map_err(Self::storage_error)
    }

    async fn get_thread(&self, id: ThreadId) -> Result<Option<ThreadRow>> {
        self.core
            .get_thread_for_owner(&id.to_string(), &self.owner_id)
            .await
            .map_err(Self::storage_error)?
            .map(Self::thread_row)
            .transpose()
    }

    async fn list_threads(&self, limit: usize) -> Result<Vec<ThreadRow>> {
        self.core
            .list_threads(&self.owner_id, limit)
            .await
            .map_err(Self::storage_error)?
            .into_iter()
            .map(Self::thread_row)
            .collect()
    }

    async fn delete_thread(&self, id: ThreadId) -> Result<bool> {
        self.core
            .delete_thread_for_owner(&id.to_string(), &self.owner_id)
            .await
            .map_err(Self::storage_error)
    }

    async fn insert_message(&self, row: &MessageRow) -> Result<()> {
        let thread_id = ThreadId::from_str(&row.thread_id)
            .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
        let message = MessageRecord {
            id: RecordId::new("message", row.id.as_str()),
            record_id: row.id.clone(),
            owner_id: self.owner_id.clone(),
            thread_id: RecordId::new("thread", thread_id.to_string()),
            run_id: row.run_id.as_deref().map(|id| RecordId::new("run", id)),
            role: row.role.clone(),
            parts: row.parts.clone(),
            name: row.name.clone(),
            tool_call_id: row.tool_call_id.clone(),
            tool_calls: row.tool_calls.clone(),
            created_at: Self::parse_time(&row.created_at)?,
        };
        if self
            .core
            .append_message_for_owner(&message, &self.owner_id)
            .await
            .map_err(Self::storage_error)?
        {
            Ok(())
        } else {
            Err(PhoenixError::NotFound {
                entity: "thread",
                id: row.thread_id.clone(),
            })
        }
    }

    async fn list_messages(&self, id: ThreadId, limit: usize) -> Result<Vec<MessageRow>> {
        self.core
            .list_messages_for_owner(&id.to_string(), &self.owner_id, limit)
            .await
            .map_err(Self::storage_error)
            .map(|rows| rows.into_iter().map(Self::message_row).collect())
    }
}
