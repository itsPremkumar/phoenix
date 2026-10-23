//! Phoenix conversation contract backed by SurrealDB's transactional core.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, ThreadId};
use phoenix_storage::{
    ConversationRepository, MessageRow, QueuedMessage, ThreadBranchRow, ThreadHistoryRow,
    ThreadRow, ThreadStateRow,
};
use std::{str::FromStr, sync::Arc};
use surrealdb::types::{Datetime, RecordId, RecordIdKey, SurrealValue, Value};

use crate::{MessageRecord, SurrealCoreStore, ThreadRecord};

#[derive(Debug, Clone, serde::Deserialize, surrealdb::types::SurrealValue)]
struct QueuedMessageRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    thread_id: RecordId,
    content: String,
    created_at: Datetime,
}

#[derive(Debug, Clone, serde::Deserialize, surrealdb::types::SurrealValue)]
struct ThreadStateRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    thread_id: RecordId,
    key: String,
    value: String,
    updated_at: Datetime,
}

#[derive(Debug, Clone, serde::Deserialize, surrealdb::types::SurrealValue)]
struct ThreadHistoryRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    thread_id: RecordId,
    seq: i64,
    kind: String,
    payload: String,
    previous_message_id: Option<String>,
    created_at: Datetime,
}

#[derive(Debug, Clone, serde::Deserialize, surrealdb::types::SurrealValue)]
struct ThreadBranchRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    thread_id: RecordId,
    name: String,
    parent_id: Option<String>,
    state: String,
    created_at: Datetime,
}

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

    fn queued_row(row: QueuedMessageRecord) -> QueuedMessage {
        QueuedMessage {
            id: row.record_id,
            thread_id: Self::record_key(&row.thread_id.key),
            content: row.content,
            created_at: row.created_at.to_string(),
        }
    }

    fn thread_state_row(row: ThreadStateRecord) -> ThreadStateRow {
        ThreadStateRow {
            thread_id: Self::record_key(&row.thread_id.key),
            key: row.key,
            value: row.value,
            updated_at: row.updated_at.to_string(),
        }
    }

    fn thread_history_row(row: ThreadHistoryRecord) -> ThreadHistoryRow {
        ThreadHistoryRow {
            id: row.record_id,
            thread_id: Self::record_key(&row.thread_id.key),
            seq: row.seq,
            kind: row.kind,
            payload: row.payload,
            previous_message_id: row.previous_message_id,
            created_at: row.created_at.to_string(),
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
                history_seq: 0,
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

    async fn update_thread(
        &self,
        id: ThreadId,
        title: Option<&str>,
        workspace: Option<&str>,
    ) -> Result<bool> {
        let mut assignments = vec!["updated_at = time::now()"];
        let mut params = vec![
            ("id", Value::from_t(RecordId::new("thread", id.to_string()))),
            ("owner", Value::from_t(self.owner_id.clone())),
        ];
        if let Some(title) = title {
            assignments.push("title = $title");
            params.push(("title", Value::from_t(title.to_string())));
        }
        if let Some(workspace) = workspace {
            assignments.push("workspace = $workspace");
            params.push(("workspace", Value::from_t(workspace.to_string())));
        }
        let statement = format!(
            "UPDATE thread SET {} WHERE id = $id AND owner_id = $owner RETURN AFTER;",
            assignments.join(", ")
        );
        let updated: Vec<ThreadRecord> = self
            .core
            .engine()
            .query_with(&statement, params)
            .await
            .map_err(Self::storage_error)?;
        Ok(!updated.is_empty())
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

    async fn list_thread_state(&self, id: ThreadId) -> Result<Vec<ThreadStateRow>> {
        if self.get_thread(id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: id.to_string(),
            });
        }
        let rows: Vec<ThreadStateRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM thread_state WHERE thread_id = $thread AND owner_id = $owner ORDER BY key ASC;",
                vec![
                    ("thread", crate::engine::value(RecordId::new("thread", id.to_string()))),
                    ("owner", crate::engine::value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(rows.into_iter().map(Self::thread_state_row).collect())
    }

    async fn set_thread_state(&self, id: ThreadId, key: &str, value: &str) -> Result<()> {
        if self.get_thread(id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: id.to_string(),
            });
        }
        let record_id = format!("{}__{}", id, key);
        let record = ThreadStateRecord {
            id: RecordId::new("thread_state", record_id.as_str()),
            record_id,
            owner_id: self.owner_id.clone(),
            thread_id: RecordId::new("thread", id.to_string()),
            key: key.to_string(),
            value: value.to_string(),
            updated_at: Datetime::now(),
        };
        let _: Option<ThreadStateRecord> = self.core
            .engine()
            .db()
            .upsert(record.id.clone())
            .content(record)
            .await
            .map_err(Self::storage_error)?;
        Ok(())
    }

    async fn list_thread_history(&self, id: ThreadId, limit: usize) -> Result<Vec<ThreadHistoryRow>> {
        if self.get_thread(id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: id.to_string(),
            });
        }
        let rows: Vec<ThreadHistoryRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM thread_history WHERE thread_id = $thread AND owner_id = $owner ORDER BY seq ASC LIMIT $limit;",
                vec![
                    ("thread", crate::engine::value(RecordId::new("thread", id.to_string()))),
                    ("owner", crate::engine::value(self.owner_id.clone())),
                    ("limit", crate::engine::value(limit.clamp(1, 2000) as i64)),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(rows.into_iter().map(Self::thread_history_row).collect())
    }

    async fn append_thread_history(&self, row: &ThreadHistoryRow) -> Result<i64> {
        let thread_id = ThreadId::from_str(&row.thread_id)
            .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
        if self.get_thread(thread_id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: row.thread_id.clone(),
            });
        }
        let created_at = Self::parse_time(&row.created_at)?;
        let next_seq: Vec<i64> = self
            .core
            .engine()
            .query_with_at(
                "BEGIN TRANSACTION; \
                 LET $updated = (UPDATE thread SET history_seq = history_seq + 1, updated_at = time::now() \
                    WHERE id = $thread AND owner_id = $owner RETURN AFTER); \
                 LET $seq = $updated[0].history_seq; \
                 CREATE $history_id SET record_id = $entry_id, owner_id = $owner, thread_id = $thread, seq = $seq, \
                    kind = $kind, payload = $payload, previous_message_id = $previous_message_id, created_at = $created_at; \
                 RETURN $seq; \
                 COMMIT TRANSACTION;",
                vec![
                    ("thread", crate::engine::value(RecordId::new("thread", thread_id.to_string()))),
                    ("history_id", crate::engine::value(RecordId::new("thread_history", row.id.clone()))),
                    ("owner", crate::engine::value(self.owner_id.clone())),
                    ("entry_id", crate::engine::value(row.id.clone())),
                    ("kind", crate::engine::value(row.kind.clone())),
                    ("payload", crate::engine::value(row.payload.clone())),
                    ("previous_message_id", crate::engine::value(row.previous_message_id.clone())),
                    ("created_at", crate::engine::value(created_at)),
                ],
                4,
            )
            .await
            .map_err(Self::storage_error)?;
        next_seq.first().copied().ok_or_else(|| {
            PhoenixError::Storage("thread history append returned no sequence".into())
        })
    }

    async fn insert_thread_branch(&self, row: &ThreadBranchRow) -> Result<()> {
        let thread_id = ThreadId::from_str(&row.thread_id)
            .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
        if self.get_thread(thread_id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: row.thread_id.clone(),
            });
        }
        let record = ThreadBranchRecord {
            id: RecordId::new("thread_branch", row.id.as_str()),
            record_id: row.id.clone(),
            owner_id: self.owner_id.clone(),
            thread_id: RecordId::new("thread", thread_id.to_string()),
            name: row.name.clone(),
            parent_id: row.parent_id.clone(),
            state: row.state.clone(),
            created_at: Self::parse_time(&row.created_at)?,
        };
        let _: Option<ThreadBranchRecord> = self
            .core
            .engine()
            .db()
            .create(record.id.clone())
            .content(record)
            .await
            .map_err(Self::storage_error)?;
        Ok(())
    }

    async fn queue_message(&self, id: ThreadId, content: &str) -> Result<QueuedMessage> {
        let content = content.trim();
        if content.is_empty() {
            return Err(PhoenixError::Invalid(
                "a queued message must not be empty".into(),
            ));
        }
        if content.len() > 64 * 1024 {
            return Err(PhoenixError::Invalid(
                "a queued message must be at most 64 KiB".into(),
            ));
        }
        if self.get_thread(id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: id.to_string(),
            });
        }
        let id_string = phoenix_core::EventId::new().to_string();
        let created_at = Datetime::now();
        let record = QueuedMessageRecord {
            id: RecordId::new("queued_message", id_string.as_str()),
            record_id: id_string.clone(),
            owner_id: self.owner_id.clone(),
            thread_id: RecordId::new("thread", id.to_string()),
            content: content.to_string(),
            created_at: created_at.clone(),
        };
        let _: Option<QueuedMessageRecord> = self
            .core
            .engine()
            .db()
            .create(record.id.clone())
            .content(record)
            .await
            .map_err(Self::storage_error)?;
        Ok(QueuedMessage {
            id: id_string,
            thread_id: id.to_string(),
            content: content.to_string(),
            created_at: created_at.to_string(),
        })
    }

    async fn take_queued_messages(&self, id: ThreadId) -> Result<Vec<QueuedMessage>> {
        if self.get_thread(id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: id.to_string(),
            });
        }
        let rows: Vec<QueuedMessageRecord> = self
            .core
            .engine()
            .query_with_at(
                "BEGIN TRANSACTION; \
                 LET $queued = (SELECT * FROM queued_message WHERE thread_id = $thread \
                    AND owner_id = $owner ORDER BY created_at ASC, record_id ASC LIMIT 200); \
                 DELETE queued_message WHERE thread_id = $thread AND owner_id = $owner; \
                 RETURN $queued; \
                 COMMIT TRANSACTION;",
                vec![
                    (
                        "thread",
                        crate::engine::value(RecordId::new("thread", id.to_string())),
                    ),
                    ("owner", crate::engine::value(self.owner_id.clone())),
                ],
                3,
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(rows.into_iter().map(Self::queued_row).collect())
    }
}
