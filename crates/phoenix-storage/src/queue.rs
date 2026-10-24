//! Queued thread messages: instructions lined up for a busy thread.
//!
//! A queued message is delivered with the next turn of its thread, so an operator can tell
//! a running session what to do next without interrupting it.

use phoenix_core::{PhoenixError, Result, ThreadId};

/// One queued message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedMessage {
    pub id: String,
    pub thread_id: String,
    pub content: String,
    pub created_at: String,
}

impl crate::Store {
    /// Queue a message for a thread.
    pub async fn queue_message(&self, thread_id: ThreadId, content: &str) -> Result<QueuedMessage> {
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
        let id = phoenix_core::EventId::new().to_string();
        let thread = thread_id.to_string();
        let content = content.to_string();
        let pool = self.pool.clone();
        let row = tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO queued_messages(id, thread_id, content, created_at) \
                         VALUES (?1, ?2, ?3, datetime('now'))",
                        rusqlite::params![id, thread, content],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                connection
                    .query_row(
                        "SELECT id, thread_id, content, created_at FROM queued_messages WHERE id = ?1",
                        rusqlite::params![id],
                        |row| {
                            Ok(QueuedMessage {
                                id: row.get(0)?,
                                thread_id: row.get(1)?,
                                content: row.get(2)?,
                                created_at: row.get(3)?,
                            })
                        },
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(row)
    }

    /// The messages queued for a thread, oldest first.
    pub async fn list_queued_messages(
        &self,
        thread_id: ThreadId,
        limit: usize,
    ) -> Result<Vec<QueuedMessage>> {
        let pool = self.pool.clone();
        let thread = thread_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT id, thread_id, content, created_at FROM queued_messages \
                         WHERE thread_id = ?1 ORDER BY created_at ASC, id ASC LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(
                        rusqlite::params![thread, limit.clamp(1, 200) as i64],
                        |row| {
                            Ok(QueuedMessage {
                                id: row.get(0)?,
                                thread_id: row.get(1)?,
                                content: row.get(2)?,
                                created_at: row.get(3)?,
                            })
                        },
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Take the queued messages of a thread: they are removed and returned, oldest first.
    pub async fn take_queued_messages(&self, thread_id: ThreadId) -> Result<Vec<QueuedMessage>> {
        let messages = self.list_queued_messages(thread_id, 200).await?;
        if messages.is_empty() {
            return Ok(messages);
        }
        let pool = self.pool.clone();
        let thread = thread_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "DELETE FROM queued_messages WHERE thread_id = ?1",
                        rusqlite::params![thread],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?;
        Ok(messages)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn queued_messages_are_delivered_in_order_and_then_removed() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("queue.db")).unwrap();
        let thread = ThreadId::new();
        store.queue_message(thread, "first").await.unwrap();
        store.queue_message(thread, "second").await.unwrap();

        let queued = store.list_queued_messages(thread, 10).await.unwrap();
        assert_eq!(queued.len(), 2);
        assert_eq!(queued[0].content, "first");

        let taken = store.take_queued_messages(thread).await.unwrap();
        assert_eq!(taken.len(), 2);
        assert!(
            store
                .list_queued_messages(thread, 10)
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn an_empty_queued_message_is_rejected() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("queue.db")).unwrap();
        assert!(store.queue_message(ThreadId::new(), "   ").await.is_err());
    }
}
