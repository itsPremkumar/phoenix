//! The inter-agent board: a small, thread- or task-scoped message list.
//!
//! The workforce runtime already has swarm-scoped `agent_messages`; this board is the
//! simpler, operator-visible surface: an agent posts a message, another agent (or the
//! operator, through `phoenix board`) reads it.

use std::sync::Arc;

use phoenix_core::{PhoenixError, Result, TaskId, ThreadId};
use rusqlite::{Row, params};

/// One board message.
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

const BOARD_COLUMNS: &str =
    "id, thread_id, task_id, topic, from_agent, content, status, created_at";

fn board_row(row: &Row<'_>) -> rusqlite::Result<BoardMessage> {
    Ok(BoardMessage {
        id: row.get(0)?,
        thread_id: row.get(1)?,
        task_id: row.get(2)?,
        topic: row.get(3)?,
        from_agent: row.get(4)?,
        content: row.get(5)?,
        status: row.get(6)?,
        created_at: row.get(7)?,
    })
}

impl crate::Store {
    /// Post a message on the board.
    ///
    /// The message must name either a thread or a task, and the content is bounded so a
    /// runaway agent cannot fill the database.
    pub async fn post_board_message(
        &self,
        thread_id: Option<ThreadId>,
        task_id: Option<TaskId>,
        topic: &str,
        from_agent: Option<&str>,
        content: &str,
    ) -> Result<BoardMessage> {
        let content = content.trim();
        if content.is_empty() {
            return Err(PhoenixError::Invalid(
                "a board message needs content".into(),
            ));
        }
        if content.len() > 16 * 1024 {
            return Err(PhoenixError::Invalid(
                "a board message must be at most 16 KiB".into(),
            ));
        }
        if thread_id.is_none() && task_id.is_none() {
            return Err(PhoenixError::Invalid(
                "a board message must name a thread or a task".into(),
            ));
        }
        let topic = topic.trim();
        let topic = if topic.is_empty() { "general" } else { topic };
        if topic.len() > 64 {
            return Err(PhoenixError::Invalid(
                "a board topic must be at most 64 bytes".into(),
            ));
        }
        let id = phoenix_core::EventId::new().to_string();
        let thread = thread_id.map(|id| id.to_string());
        let task = task_id.map(|id| id.to_string());
        let from = from_agent
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty() && value.len() <= 128);
        let content = content.to_string();
        let topic = topic.to_string();
        let pool = self.pool.clone();
        let row = tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO board_messages(id, thread_id, task_id, topic, from_agent, content, status, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'unread', datetime('now'))",
                        params![id, thread, task, topic, from, content],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                connection
                    .query_row(
                        &format!("SELECT {BOARD_COLUMNS} FROM board_messages WHERE id = ?1"),
                        params![id],
                        board_row,
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(row)
    }

    /// List board messages, newest first, optionally filtered by thread or task.
    pub async fn list_board_messages(
        &self,
        thread_id: Option<ThreadId>,
        task_id: Option<TaskId>,
        limit: usize,
    ) -> Result<Vec<BoardMessage>> {
        let thread = thread_id.map(|id| id.to_string());
        let task = task_id.map(|id| id.to_string());
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {BOARD_COLUMNS} FROM board_messages WHERE (?1 IS NULL OR thread_id = ?1) AND (?2 IS NULL OR task_id = ?2) ORDER BY created_at DESC, id DESC LIMIT ?3"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(
                        params![thread, task, limit.clamp(1, 500) as i64],
                        board_row,
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Mark a board message as read.
    pub async fn mark_board_message_read(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE board_messages SET status = 'read' WHERE id = ?1 AND status != 'read'",
                        params![id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

/// Convenience constructor mirroring the other storage helpers.
pub fn board_service(store: Arc<crate::Store>) -> Arc<crate::Store> {
    store
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn board_messages_round_trip_and_are_listed_newest_first() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("board.db")).unwrap();
        let thread = ThreadId::new();
        store
            .post_board_message(Some(thread), None, "general", Some("worker"), "first")
            .await
            .unwrap();
        store
            .post_board_message(Some(thread), None, "general", Some("reviewer"), "second")
            .await
            .unwrap();
        let messages = store
            .list_board_messages(Some(thread), None, 10)
            .await
            .unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].content, "second");
        assert_eq!(messages[1].from_agent.as_deref(), Some("worker"));

        assert!(
            store
                .mark_board_message_read(&messages[0].id)
                .await
                .unwrap()
        );
        let messages = store
            .list_board_messages(Some(thread), None, 10)
            .await
            .unwrap();
        assert_eq!(messages[0].status, "read");
    }

    #[tokio::test]
    async fn board_messages_need_a_target_and_content() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("board.db")).unwrap();
        assert!(
            store
                .post_board_message(None, None, "general", None, "orphan")
                .await
                .is_err()
        );
        let thread = ThreadId::new();
        assert!(
            store
                .post_board_message(Some(thread), None, "general", None, "   ")
                .await
                .is_err()
        );
    }
}
