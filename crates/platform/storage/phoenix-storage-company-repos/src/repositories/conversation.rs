use crate::{
    ConversationRepository, MessageRow, QueuedMessage, ThreadAgentMessageRow, ThreadAgentRosterRow,
    ThreadArtifactRow, ThreadBranchRow, ThreadFeedbackRow, ThreadHistoryRow, ThreadRow,
    ThreadScheduledTaskRow, ThreadStateRow, ThreadSuggestionRow, ThreadUploadRow,
};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, ThreadId};
use std::{str::FromStr, sync::Arc};
use surrealdb::types::{Datetime, RecordId, RecordIdKey, Value};

use super::common::storage_error;
use crate::{MessageRecord, SurrealCoreStore, ThreadRecord, MESSAGE_LIST_FIELDS};

#[derive(Debug, Clone, serde::Deserialize, surrealdb::types::SurrealValue)]
struct ThreadBotRecord {
    bot_id: Option<String>,
}

#[derive(Debug, Clone, serde::Deserialize, surrealdb::types::SurrealValue)]
struct ThreadCountRecord {
    total: i64,
}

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

#[derive(Debug, Clone, serde::Deserialize, surrealdb::types::SurrealValue)]
struct ThreadArtifactRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    thread_id: RecordId,
    run_id: Option<String>,
    path: String,
    kind: Option<String>,
    bytes: i64,
    created_at: Datetime,
}

#[derive(Debug, Clone, serde::Deserialize, surrealdb::types::SurrealValue)]
struct ThreadFeedbackRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    thread_id: RecordId,
    run_id: Option<String>,
    category: String,
    rating: i64,
    comment: Option<String>,
    created_at: Datetime,
}

#[derive(Debug, Clone, serde::Deserialize, surrealdb::types::SurrealValue)]
struct ThreadUploadRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    thread_id: RecordId,
    filename: String,
    path: String,
    bytes: i64,
    content_type: Option<String>,
    created_at: Datetime,
}

#[derive(Debug, Clone, serde::Deserialize, surrealdb::types::SurrealValue)]
struct ThreadAgentMessageRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    thread_id: RecordId,
    from_agent: String,
    to_agent: Option<String>,
    kind: String,
    content: String,
    status: String,
    read_at: Option<Datetime>,
    acked_at: Option<Datetime>,
    created_at: Datetime,
}

#[derive(Debug, Clone, serde::Deserialize, surrealdb::types::SurrealValue)]
struct ThreadSuggestionRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    thread_id: RecordId,
    kind: String,
    text: String,
    used: bool,
    created_at: Datetime,
}

#[derive(Debug, Clone, serde::Deserialize, surrealdb::types::SurrealValue)]
struct ThreadScheduledTaskRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    thread_id: RecordId,
    kind: String,
    spec: String,
    state: String,
    due_at: Option<String>,
    last_run_at: Option<String>,
    created_at: Datetime,
}

#[derive(Debug, Clone, serde::Deserialize, surrealdb::types::SurrealValue)]
struct ThreadAgentRosterRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    thread_id: RecordId,
    agent_name: String,
    role: Option<String>,
    status: String,
    updated_at: Datetime,
}

#[derive(Clone)]
pub struct SurrealConversationRepository {
    core: SurrealCoreStore,
    owner_id: String,
}

impl SurrealConversationRepository {
    phoenix_storage_contracts::storage_repo_new!(core, SurrealCoreStore);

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
        super::common::record_key_from_key_ref(key)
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

    fn thread_branch_row(row: ThreadBranchRecord) -> ThreadBranchRow {
        ThreadBranchRow {
            id: row.record_id,
            thread_id: Self::record_key(&row.thread_id.key),
            name: row.name,
            parent_id: row.parent_id,
            state: row.state,
            created_at: row.created_at.to_string(),
        }
    }

    fn thread_artifact_row(row: ThreadArtifactRecord) -> ThreadArtifactRow {
        ThreadArtifactRow {
            id: row.record_id,
            thread_id: Self::record_key(&row.thread_id.key),
            run_id: row.run_id,
            path: row.path,
            kind: row.kind,
            bytes: row.bytes,
            created_at: row.created_at.to_string(),
        }
    }

    fn thread_feedback_row(row: ThreadFeedbackRecord) -> ThreadFeedbackRow {
        ThreadFeedbackRow {
            id: row.record_id,
            thread_id: Self::record_key(&row.thread_id.key),
            run_id: row.run_id,
            category: row.category,
            rating: row.rating,
            comment: row.comment,
            created_at: row.created_at.to_string(),
        }
    }

    fn thread_upload_row(row: ThreadUploadRecord) -> ThreadUploadRow {
        ThreadUploadRow {
            id: row.record_id,
            thread_id: Self::record_key(&row.thread_id.key),
            filename: row.filename,
            path: row.path,
            bytes: row.bytes,
            content_type: row.content_type,
            created_at: row.created_at.to_string(),
        }
    }

    fn thread_agent_message_row(row: ThreadAgentMessageRecord) -> ThreadAgentMessageRow {
        ThreadAgentMessageRow {
            id: row.record_id,
            thread_id: Self::record_key(&row.thread_id.key),
            from_agent: row.from_agent,
            to_agent: row.to_agent,
            kind: row.kind,
            content: row.content,
            status: row.status,
            read_at: row.read_at.map(|time| time.to_string()),
            acked_at: row.acked_at.map(|time| time.to_string()),
            created_at: row.created_at.to_string(),
        }
    }

    fn thread_suggestion_row(row: ThreadSuggestionRecord) -> ThreadSuggestionRow {
        ThreadSuggestionRow {
            id: row.record_id,
            thread_id: Self::record_key(&row.thread_id.key),
            kind: row.kind,
            text: row.text,
            used: row.used,
            created_at: row.created_at.to_string(),
        }
    }

    fn thread_scheduled_task_row(row: ThreadScheduledTaskRecord) -> ThreadScheduledTaskRow {
        ThreadScheduledTaskRow {
            id: row.record_id,
            thread_id: Self::record_key(&row.thread_id.key),
            kind: row.kind,
            spec: row.spec,
            state: row.state,
            due_at: row.due_at,
            last_run_at: row.last_run_at,
            created_at: row.created_at.to_string(),
        }
    }

    fn thread_agent_roster_row(row: ThreadAgentRosterRecord) -> ThreadAgentRosterRow {
        ThreadAgentRosterRow {
            thread_id: Self::record_key(&row.thread_id.key),
            agent_name: row.agent_name,
            role: row.role,
            status: row.status,
            updated_at: row.updated_at.to_string(),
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
                mode: "default".to_string(),
                session_name: None,
                forked_from: None,
                forked_at_message_id: None,
                created_at: now,
                updated_at: now,
                history_seq: 0,
            })
            .await
            .map_err(storage_error)
    }

    async fn get_thread(&self, id: ThreadId) -> Result<Option<ThreadRow>> {
        self.core
            .get_thread_for_owner(&id.to_string(), &self.owner_id)
            .await
            .map_err(storage_error)?
            .map(Self::thread_row)
            .transpose()
    }

    async fn set_thread_bot(&self, id: ThreadId, bot_id: &str) -> Result<bool> {
        let updated: Vec<ThreadRecord> = self.core.engine().query_with(
            "UPDATE thread SET bot_id = $bot, chat_scope = 'specialist', updated_at = time::now() WHERE record_id = $thread AND owner_id = $owner RETURN AFTER;",
            vec![
                ("bot", crate::engine::value(bot_id.trim().to_string())),
                ("thread", crate::engine::value(id.to_string())),
                ("owner", crate::engine::value(self.owner_id.clone())),
            ],
        ).await.map_err(storage_error)?;
        Ok(!updated.is_empty())
    }

    async fn thread_bot(&self, id: ThreadId) -> Result<Option<String>> {
        let rows: Vec<ThreadBotRecord> = self.core.engine().query_with(
            "SELECT bot_id FROM thread WHERE record_id = $thread AND owner_id = $owner LIMIT 1;",
            vec![
                ("thread", crate::engine::value(id.to_string())),
                ("owner", crate::engine::value(self.owner_id.clone())),
            ],
        ).await.map_err(storage_error)?;
        Ok(rows
            .into_iter()
            .next()
            .and_then(|row| row.bot_id)
            .filter(|bot| !bot.trim().is_empty()))
    }

    async fn list_threads(&self, limit: usize) -> Result<Vec<ThreadRow>> {
        self.core
            .list_threads(&self.owner_id, limit)
            .await
            .map_err(storage_error)?
            .into_iter()
            .map(Self::thread_row)
            .collect()
    }

    async fn list_threads_page(&self, offset: usize, limit: usize) -> Result<Vec<ThreadRow>> {
        self.core
            .list_threads_page(&self.owner_id, offset, limit)
            .await
            .map_err(storage_error)?
            .into_iter()
            .map(Self::thread_row)
            .collect()
    }

    async fn count_threads(&self) -> Result<usize> {
        let rows: Vec<ThreadCountRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT count() AS total FROM thread WHERE owner_id = $owner GROUP ALL;",
                vec![("owner", crate::engine::value(self.owner_id.clone()))],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.first().map_or(0, |row| row.total.max(0) as usize))
    }

    async fn thread_mode(&self, id: ThreadId) -> Result<String> {
        Ok(self
            .core
            .get_thread_for_owner(&id.to_string(), &self.owner_id)
            .await
            .map_err(storage_error)?
            .map(|thread| thread.mode)
            .unwrap_or_else(|| "default".to_string()))
    }

    async fn set_thread_mode(&self, id: ThreadId, mode: &str) -> Result<bool> {
        let updated: Vec<ThreadRecord> = self
            .core
            .engine()
            .query_with(
                "UPDATE thread SET mode = $mode, updated_at = time::now() \
                 WHERE id = $id AND owner_id = $owner RETURN AFTER;",
                vec![
                    ("mode", crate::engine::value(mode.to_string())),
                    (
                        "id",
                        crate::engine::value(RecordId::new("thread", id.to_string())),
                    ),
                    ("owner", crate::engine::value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(!updated.is_empty())
    }

    async fn thread_session_name(&self, id: ThreadId) -> Result<Option<String>> {
        Ok(self
            .core
            .get_thread_for_owner(&id.to_string(), &self.owner_id)
            .await
            .map_err(storage_error)?
            .and_then(|thread| thread.session_name))
    }

    async fn set_thread_session_name(&self, id: ThreadId, name: &str) -> Result<bool> {
        let name = name.trim();
        if name.is_empty() {
            return Err(PhoenixError::Invalid(
                "the session name must not be empty".to_string(),
            ));
        }
        let result: std::result::Result<Vec<ThreadRecord>, _> = self
            .core
            .engine()
            .query_with(
                "UPDATE thread SET session_name = $name, updated_at = time::now() \
                 WHERE id = $id AND owner_id = $owner RETURN AFTER;",
                vec![
                    ("name", crate::engine::value(name.to_string())),
                    (
                        "id",
                        crate::engine::value(RecordId::new("thread", id.to_string())),
                    ),
                    ("owner", crate::engine::value(self.owner_id.clone())),
                ],
            )
            .await;
        match result {
            Ok(updated) => Ok(!updated.is_empty()),
            Err(error) => {
                let message = error.to_string();
                if message.contains("already contains") || message.contains("unique") {
                    Err(PhoenixError::Invalid(format!(
                        "the session name `{name}` is already taken"
                    )))
                } else {
                    Err(PhoenixError::Storage(message))
                }
            }
        }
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
            .map_err(storage_error)?;
        Ok(!updated.is_empty())
    }

    async fn fork_thread(
        &self,
        source: ThreadId,
        new_id: ThreadId,
        name: Option<&str>,
        at_message_id: Option<&str>,
    ) -> Result<bool> {
        let Some(origin) = self
            .core
            .get_thread_for_owner(&source.to_string(), &self.owner_id)
            .await
            .map_err(storage_error)?
        else {
            return Ok(false);
        };

        let statement = format!(
            "SELECT {MESSAGE_LIST_FIELDS} FROM message WHERE thread_id = $thread AND owner_id = $owner ORDER BY created_at ASC, id ASC;"
        );
        let mut messages: Vec<MessageRecord> = self
            .core
            .engine()
            .query_with(
                &statement,
                vec![
                    (
                        "thread",
                        crate::engine::value(RecordId::new("thread", source.to_string())),
                    ),
                    ("owner", crate::engine::value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(storage_error)?;

        if let Some(cutoff) = at_message_id {
            match messages
                .iter()
                .position(|message| message.record_id == cutoff)
            {
                Some(index) => messages.truncate(index + 1),
                None => messages.clear(),
            }
        }

        let fork_title = Some(match origin.title.as_deref() {
            Some(title) => format!("{title} (fork)"),
            None => "(fork)".to_string(),
        });
        let now = Datetime::now();
        let fork = ThreadRecord {
            id: RecordId::new("thread", new_id.to_string()),
            record_id: new_id.to_string(),
            owner_id: self.owner_id.clone(),
            title: fork_title,
            workspace: origin.workspace,
            mode: origin.mode,
            session_name: name.map(str::to_string),
            forked_from: Some(source.to_string()),
            forked_at_message_id: at_message_id.map(str::to_string),
            created_at: now,
            updated_at: now,
            history_seq: 0,
        };
        let copied: Vec<MessageRecord> = messages
            .into_iter()
            .enumerate()
            .map(|(index, message)| MessageRecord {
                id: RecordId::new("message", format!("{}-m{index}", new_id)),
                record_id: format!("{}-m{index}", new_id),
                owner_id: self.owner_id.clone(),
                thread_id: RecordId::new("thread", new_id.to_string()),
                run_id: message.run_id,
                role: message.role,
                parts: message.parts,
                name: message.name,
                tool_call_id: message.tool_call_id,
                tool_calls: message.tool_calls,
                created_at: message.created_at,
            })
            .collect();
        // One transaction: origin ownership is verified once, every message is
        // copied by one statement, and a failure leaves no partial fork.
        if !self
            .core
            .fork_thread_with_messages(&fork, &copied, &self.owner_id)
            .await
            .map_err(storage_error)?
        {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: new_id.to_string(),
            });
        }
        Ok(true)
    }

    async fn delete_thread(&self, id: ThreadId) -> Result<bool> {
        self.core
            .delete_thread_for_owner(&id.to_string(), &self.owner_id)
            .await
            .map_err(storage_error)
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
            .map_err(storage_error)?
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
            .map_err(storage_error)
            .map(|rows| rows.into_iter().map(Self::message_row).collect())
    }

    async fn list_recent_messages(&self, id: ThreadId, limit: usize) -> Result<Vec<MessageRow>> {
        self.core
            .list_recent_messages_for_owner(&id.to_string(), &self.owner_id, limit)
            .await
            .map_err(storage_error)
            .map(|rows| rows.into_iter().map(Self::message_row).collect())
    }

    async fn list_run_messages(&self, run_id: &str, limit: usize) -> Result<Vec<MessageRow>> {
        self.core
            .list_run_messages_for_owner(run_id, &self.owner_id, limit)
            .await
            .map_err(storage_error)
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
            .map_err(storage_error)?;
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
        let _: Option<ThreadStateRecord> = self
            .core
            .engine()
            .db()
            .upsert(record.id.clone())
            .content(record)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }

    async fn list_thread_history(
        &self,
        id: ThreadId,
        limit: usize,
    ) -> Result<Vec<ThreadHistoryRow>> {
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
            .map_err(storage_error)?;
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
            .map_err(storage_error)?;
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
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }

    async fn list_thread_branches(&self, id: ThreadId) -> Result<Vec<ThreadBranchRow>> {
        if self.get_thread(id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: id.to_string(),
            });
        }
        let rows: Vec<ThreadBranchRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM thread_branch WHERE owner_id = $owner AND thread_id = $thread ORDER BY created_at ASC;",
                vec![
                    ("owner", crate::engine::value(self.owner_id.clone())),
                    (
                        "thread",
                        crate::engine::value(RecordId::new("thread", id.to_string())),
                    ),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::thread_branch_row).collect())
    }

    async fn insert_thread_artifact(&self, row: &ThreadArtifactRow) -> Result<()> {
        let thread_id = ThreadId::from_str(&row.thread_id)
            .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
        if self.get_thread(thread_id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: row.thread_id.clone(),
            });
        }
        let record = ThreadArtifactRecord {
            id: RecordId::new("thread_artifact", row.id.as_str()),
            record_id: row.id.clone(),
            owner_id: self.owner_id.clone(),
            thread_id: RecordId::new("thread", thread_id.to_string()),
            run_id: row.run_id.clone(),
            path: row.path.clone(),
            kind: row.kind.clone(),
            bytes: row.bytes,
            created_at: Self::parse_time(&row.created_at)?,
        };
        let _: Option<ThreadArtifactRecord> = self
            .core
            .engine()
            .db()
            .create(record.id.clone())
            .content(record)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }

    async fn list_thread_artifacts(
        &self,
        thread_id: &str,
        run_id: Option<&str>,
    ) -> Result<Vec<ThreadArtifactRow>> {
        let id = ThreadId::from_str(thread_id)
            .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
        if self.get_thread(id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: thread_id.to_string(),
            });
        }
        let rows: Vec<ThreadArtifactRecord> = self.core.engine().query_with(
            "SELECT * FROM thread_artifact WHERE thread_id = $thread AND owner_id = $owner AND ($run IS NONE OR run_id = $run) ORDER BY created_at ASC;",
            vec![
                ("thread", crate::engine::value(RecordId::new("thread", id.to_string()))),
                ("owner", crate::engine::value(self.owner_id.clone())),
                ("run", crate::engine::value(run_id.map(str::to_string))),
            ],
        ).await.map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::thread_artifact_row).collect())
    }

    async fn insert_thread_feedback(&self, row: &ThreadFeedbackRow) -> Result<()> {
        let thread_id = ThreadId::from_str(&row.thread_id)
            .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
        if self.get_thread(thread_id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: row.thread_id.clone(),
            });
        }
        let record = ThreadFeedbackRecord {
            id: RecordId::new("thread_feedback", row.id.as_str()),
            record_id: row.id.clone(),
            owner_id: self.owner_id.clone(),
            thread_id: RecordId::new("thread", thread_id.to_string()),
            run_id: row.run_id.clone(),
            category: row.category.clone(),
            rating: row.rating,
            comment: row.comment.clone(),
            created_at: Self::parse_time(&row.created_at)?,
        };
        let _: Option<ThreadFeedbackRecord> = self
            .core
            .engine()
            .db()
            .create(record.id.clone())
            .content(record)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }

    async fn list_thread_feedback(
        &self,
        thread_id: &str,
        run_id: Option<&str>,
    ) -> Result<Vec<ThreadFeedbackRow>> {
        let id = ThreadId::from_str(thread_id)
            .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
        if self.get_thread(id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: thread_id.to_string(),
            });
        }
        let rows: Vec<ThreadFeedbackRecord> = self.core.engine().query_with(
            "SELECT * FROM thread_feedback WHERE thread_id = $thread AND owner_id = $owner AND ($run IS NONE OR run_id = $run) ORDER BY created_at ASC;",
            vec![
                ("thread", crate::engine::value(RecordId::new("thread", id.to_string()))),
                ("owner", crate::engine::value(self.owner_id.clone())),
                ("run", crate::engine::value(run_id.map(str::to_string))),
            ],
        ).await.map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::thread_feedback_row).collect())
    }

    async fn delete_thread_feedback(&self, thread_id: &str, feedback_id: &str) -> Result<bool> {
        let id = ThreadId::from_str(thread_id)
            .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
        if self.get_thread(id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: thread_id.to_string(),
            });
        }
        let deleted: Vec<ThreadFeedbackRecord> = self.core.engine().query_with(
            "DELETE thread_feedback WHERE record_id = $feedback AND thread_id = $thread AND owner_id = $owner RETURN BEFORE;",
            vec![
                ("feedback", crate::engine::value(feedback_id.to_string())),
                ("thread", crate::engine::value(RecordId::new("thread", id.to_string()))),
                ("owner", crate::engine::value(self.owner_id.clone())),
            ],
        ).await.map_err(storage_error)?;
        Ok(!deleted.is_empty())
    }

    async fn insert_thread_upload(&self, row: &ThreadUploadRow) -> Result<()> {
        let thread_id = ThreadId::from_str(&row.thread_id)
            .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
        if self.get_thread(thread_id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: row.thread_id.clone(),
            });
        }
        let record = ThreadUploadRecord {
            id: RecordId::new("thread_upload", row.id.as_str()),
            record_id: row.id.clone(),
            owner_id: self.owner_id.clone(),
            thread_id: RecordId::new("thread", thread_id.to_string()),
            filename: row.filename.clone(),
            path: row.path.clone(),
            bytes: row.bytes,
            content_type: row.content_type.clone(),
            created_at: Self::parse_time(&row.created_at)?,
        };
        let _: Option<ThreadUploadRecord> = self
            .core
            .engine()
            .db()
            .create(record.id.clone())
            .content(record)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }

    async fn list_thread_uploads(&self, thread_id: &str) -> Result<Vec<ThreadUploadRow>> {
        let id = ThreadId::from_str(thread_id)
            .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
        if self.get_thread(id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: thread_id.to_string(),
            });
        }
        let rows: Vec<ThreadUploadRecord> = self.core.engine().query_with(
            "SELECT * FROM thread_upload WHERE thread_id = $thread AND owner_id = $owner ORDER BY created_at ASC;",
            vec![("thread", crate::engine::value(RecordId::new("thread", id.to_string()))),
                 ("owner", crate::engine::value(self.owner_id.clone()))],
        ).await.map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::thread_upload_row).collect())
    }

    async fn delete_thread_upload(&self, thread_id: &str, filename: &str) -> Result<bool> {
        let id = ThreadId::from_str(thread_id)
            .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
        if self.get_thread(id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: thread_id.to_string(),
            });
        }
        let deleted: Vec<ThreadUploadRecord> = self.core.engine().query_with(
            "DELETE thread_upload WHERE thread_id = $thread AND owner_id = $owner AND filename = $filename RETURN BEFORE;",
            vec![
                ("thread", crate::engine::value(RecordId::new("thread", id.to_string()))),
                ("owner", crate::engine::value(self.owner_id.clone())),
                ("filename", crate::engine::value(filename.to_string())),
            ],
        ).await.map_err(storage_error)?;
        Ok(!deleted.is_empty())
    }

    async fn insert_thread_agent_message(&self, row: &ThreadAgentMessageRow) -> Result<()> {
        let thread_id = ThreadId::from_str(&row.thread_id)
            .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
        if self.get_thread(thread_id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: row.thread_id.clone(),
            });
        }
        let record = ThreadAgentMessageRecord {
            id: RecordId::new("thread_agent_message", row.id.as_str()),
            record_id: row.id.clone(),
            owner_id: self.owner_id.clone(),
            thread_id: RecordId::new("thread", thread_id.to_string()),
            from_agent: row.from_agent.clone(),
            to_agent: row.to_agent.clone(),
            kind: row.kind.clone(),
            content: row.content.clone(),
            status: row.status.clone(),
            read_at: row.read_at.as_deref().map(Self::parse_time).transpose()?,
            acked_at: row.acked_at.as_deref().map(Self::parse_time).transpose()?,
            created_at: Self::parse_time(&row.created_at)?,
        };
        let _: Option<ThreadAgentMessageRecord> = self
            .core
            .engine()
            .db()
            .create(record.id.clone())
            .content(record)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }

    async fn list_thread_agent_messages(
        &self,
        thread_id: &str,
        agent: Option<&str>,
    ) -> Result<Vec<ThreadAgentMessageRow>> {
        let id = ThreadId::from_str(thread_id)
            .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
        if self.get_thread(id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: thread_id.to_string(),
            });
        }
        let rows: Vec<ThreadAgentMessageRecord> = self.core.engine().query_with(
            "SELECT * FROM thread_agent_message WHERE thread_id = $thread AND owner_id = $owner AND ($agent IS NONE OR to_agent = $agent) ORDER BY created_at ASC;",
            vec![("thread", crate::engine::value(RecordId::new("thread", id.to_string()))),
                 ("owner", crate::engine::value(self.owner_id.clone())),
                 ("agent", crate::engine::value(agent.map(str::to_string)))],
        ).await.map_err(storage_error)?;
        Ok(rows
            .into_iter()
            .map(Self::thread_agent_message_row)
            .collect())
    }

    async fn list_thread_suggestions(&self, thread_id: &str) -> Result<Vec<ThreadSuggestionRow>> {
        let id = ThreadId::from_str(thread_id)
            .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
        if self.get_thread(id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: thread_id.to_string(),
            });
        }
        let rows: Vec<ThreadSuggestionRecord> = self.core.engine().query_with(
            "SELECT * FROM thread_suggestion WHERE thread_id = $thread AND owner_id = $owner ORDER BY created_at ASC;",
            vec![
                ("thread", crate::engine::value(RecordId::new("thread", id.to_string()))),
                ("owner", crate::engine::value(self.owner_id.clone())),
            ],
        ).await.map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::thread_suggestion_row).collect())
    }

    async fn insert_thread_scheduled_task(&self, row: &ThreadScheduledTaskRow) -> Result<()> {
        let thread_id = ThreadId::from_str(&row.thread_id)
            .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
        if self.get_thread(thread_id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: row.thread_id.clone(),
            });
        }
        let record = ThreadScheduledTaskRecord {
            id: RecordId::new("thread_scheduled_task", row.id.as_str()),
            record_id: row.id.clone(),
            owner_id: self.owner_id.clone(),
            thread_id: RecordId::new("thread", thread_id.to_string()),
            kind: row.kind.clone(),
            spec: row.spec.clone(),
            state: row.state.clone(),
            due_at: row.due_at.clone(),
            last_run_at: row.last_run_at.clone(),
            created_at: Self::parse_time(&row.created_at)?,
        };
        let _: Option<ThreadScheduledTaskRecord> = self
            .core
            .engine()
            .db()
            .create(record.id.clone())
            .content(record)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }

    async fn list_thread_scheduled_tasks(
        &self,
        thread_id: &str,
    ) -> Result<Vec<ThreadScheduledTaskRow>> {
        let id = ThreadId::from_str(thread_id)
            .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
        if self.get_thread(id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: thread_id.to_string(),
            });
        }
        let rows: Vec<ThreadScheduledTaskRecord> = self.core.engine().query_with(
            "SELECT * FROM thread_scheduled_task WHERE thread_id = $thread AND owner_id = $owner ORDER BY created_at ASC;",
            vec![
                ("thread", crate::engine::value(RecordId::new("thread", id.to_string()))),
                ("owner", crate::engine::value(self.owner_id.clone())),
            ],
        ).await.map_err(storage_error)?;
        Ok(rows
            .into_iter()
            .map(Self::thread_scheduled_task_row)
            .collect())
    }

    async fn upsert_thread_agent_roster(
        &self,
        thread_id: &str,
        agent_name: &str,
        role: Option<&str>,
        status: &str,
    ) -> Result<()> {
        let id = ThreadId::from_str(thread_id)
            .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
        if self.get_thread(id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: thread_id.to_string(),
            });
        }
        let record_id = format!("{}__{}__{}", self.owner_id, id, agent_name);
        let record = ThreadAgentRosterRecord {
            id: RecordId::new("thread_agent_roster", record_id.as_str()),
            record_id,
            owner_id: self.owner_id.clone(),
            thread_id: RecordId::new("thread", id.to_string()),
            agent_name: agent_name.to_string(),
            role: role.map(str::to_string),
            status: status.to_string(),
            updated_at: Datetime::now(),
        };
        let _: Option<ThreadAgentRosterRecord> = self
            .core
            .engine()
            .db()
            .upsert(record.id.clone())
            .content(record)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }

    async fn list_thread_agent_roster(&self, thread_id: &str) -> Result<Vec<ThreadAgentRosterRow>> {
        let id = ThreadId::from_str(thread_id)
            .map_err(|error| PhoenixError::Invalid(error.to_string()))?;
        if self.get_thread(id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: thread_id.to_string(),
            });
        }
        let rows: Vec<ThreadAgentRosterRecord> = self.core.engine().query_with(
            "SELECT * FROM thread_agent_roster WHERE thread_id = $thread AND owner_id = $owner ORDER BY agent_name ASC;",
            vec![
                ("thread", crate::engine::value(RecordId::new("thread", id.to_string()))),
                ("owner", crate::engine::value(self.owner_id.clone())),
            ],
        ).await.map_err(storage_error)?;
        Ok(rows
            .into_iter()
            .map(Self::thread_agent_roster_row)
            .collect())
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
            created_at,
        };
        let _: Option<QueuedMessageRecord> = self
            .core
            .engine()
            .db()
            .create(record.id.clone())
            .content(record)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(QueuedMessage {
            id: id_string,
            thread_id: id.to_string(),
            content: content.to_string(),
            created_at: created_at.to_string(),
        })
    }

    async fn list_queued_messages(&self, id: ThreadId, limit: usize) -> Result<Vec<QueuedMessage>> {
        if self.get_thread(id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: id.to_string(),
            });
        }
        let rows: Vec<QueuedMessageRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM queued_message WHERE thread_id = $thread AND owner_id = $owner \
                 ORDER BY created_at ASC, record_id ASC LIMIT $limit;",
                vec![
                    (
                        "thread",
                        crate::engine::value(RecordId::new("thread", id.to_string())),
                    ),
                    ("owner", crate::engine::value(self.owner_id.clone())),
                    ("limit", crate::engine::value(limit.clamp(1, 500) as i64)),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::queued_row).collect())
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
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::queued_row).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SurrealEngine;
    use phoenix_core::ThreadId;

    fn message_row(thread: &ThreadId, index: usize) -> MessageRow {
        MessageRow {
            id: format!("{thread}-seed-{index}"),
            thread_id: thread.to_string(),
            role: "user".into(),
            parts: format!("{{\"text\":\"message {index}\"}}"),
            tool_calls: None,
            tool_call_id: None,
            name: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            run_id: None,
        }
    }

    /// Task 11: forking a 100-message thread used to open one transaction (and
    /// re-read the same thread) per message. The counter is shared by engine
    /// clones, so a delta of one proves the fork is a single transaction.
    #[tokio::test]
    async fn a_hundred_message_fork_runs_in_one_transaction() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let core = SurrealCoreStore::new(engine.clone());
        let repository = SurrealConversationRepository::new(core, "owner-a");
        let source = ThreadId::new();
        let fork = ThreadId::new();
        repository
            .create_thread(source, Some("origin"), None)
            .await
            .unwrap();
        for index in 0..100 {
            repository
                .insert_message(&message_row(&source, index))
                .await
                .unwrap();
        }

        let before = engine.transactions_started();
        assert!(repository
            .fork_thread(source, fork, Some("fork"), None)
            .await
            .unwrap());
        let after = engine.transactions_started();
        assert_eq!(
            after - before,
            1,
            "a 100-message fork must be one transaction, not one per message"
        );
        let copied = repository.list_messages(fork, 500).await.unwrap();
        assert_eq!(copied.len(), 100, "every message is copied exactly once");
        assert!(copied
            .iter()
            .all(|message| message.thread_id == fork.to_string()));
    }
}
