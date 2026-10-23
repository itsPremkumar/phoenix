//! The messaging channels: the transcript, the bindings and the delivery outbox.
//!
//! A channel is a way for a person to reach the agent when they are not in the browser.
//! The conversation is a Phoenix thread, so the same history, the same tools and the
//! same approvals apply whether the operator typed in a tab or spoke into a chat.
//!
//! Three things are worth understanding about the design:
//!
//! * **A binding is durable.** The chat-to-thread mapping survives a restart, so a
//!   conversation does not start over every time the process is restarted.
//! * **A delivery is idempotent.** Every outbound message carries a key, and the outbox
//!   refuses to enqueue the same key twice. A retry after a timeout therefore cannot
//!   deliver the same message twice.
//! * **A failure stays visible.** A message that could not be delivered stays in the
//!   outbox with its error, rather than disappearing.

use chrono::Utc;
use phoenix_core::{PhoenixError, Result, ThreadId};
use rusqlite::OptionalExtension;

/// A chat-to-thread binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelBinding {
    pub channel: String,
    pub chat_id: String,
    pub thread_id: String,
    pub principal_id: Option<String>,
    pub owner_id: Option<String>,
    pub label: Option<String>,
    pub active: bool,
    pub created_at: String,
    pub updated_at: String,
}

/// A message that arrived on or was delivered to a channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelMessage {
    pub id: String,
    pub channel: String,
    pub chat_id: String,
    /// `inbound` or `outbound`.
    pub direction: String,
    pub thread_id: Option<String>,
    pub run_id: Option<String>,
    pub message_id: Option<String>,
    pub body: Option<String>,
    pub media_kind: Option<String>,
    pub media_ref: Option<String>,
    pub status: String,
    pub error: Option<String>,
    pub idempotency_key: Option<String>,
    pub created_at: String,
    pub sent_at: Option<String>,
}

/// A queued delivery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxEntry {
    pub id: String,
    pub channel: String,
    pub chat_id: String,
    pub payload: String,
    pub attempts: i64,
    pub next_attempt_at: Option<String>,
    pub status: String,
    pub error: Option<String>,
    pub idempotency_key: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl crate::Store {
    /// Bind a chat to a thread.
    ///
    /// The binding is replaced when the chat is bound again, which is how an operator
    /// moves a conversation to a different thread.
    pub async fn bind_channel(
        &self,
        channel: &str,
        chat_id: &str,
        thread_id: ThreadId,
        principal_id: Option<&str>,
        owner_id: Option<&str>,
        label: Option<&str>,
    ) -> Result<ChannelBinding> {
        let id_channel = channel.to_string();
        let id_chat = chat_id.to_string();
        let id_thread = thread_id.to_string();
        let id_principal = principal_id.map(|value| value.to_string());
        let id_owner = owner_id.map(|value| value.to_string());
        let id_label = label.map(|value| value.to_string());
        let pool = self.pool.clone();

        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO channel_bindings(channel, chat_id, thread_id, principal_id, \
                         owner_id, label, active, created_at, updated_at) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, datetime('now'), datetime('now')) \
                         ON CONFLICT(channel, chat_id) DO UPDATE SET thread_id = ?3, \
                         principal_id = ?4, owner_id = ?5, label = ?6, active = 1, \
                         updated_at = datetime('now')",
                        rusqlite::params![
                            id_channel,
                            id_chat,
                            id_thread,
                            id_principal,
                            id_owner,
                            id_label
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                connection
                    .query_row(
                        "SELECT channel, chat_id, thread_id, principal_id, owner_id, label, \
                         active, created_at, updated_at FROM channel_bindings \
                         WHERE channel = ?1 AND chat_id = ?2",
                        rusqlite::params![id_channel, id_chat],
                        |row| {
                            Ok(ChannelBinding {
                                channel: row.get(0)?,
                                chat_id: row.get(1)?,
                                thread_id: row.get(2)?,
                                principal_id: row.get(3)?,
                                owner_id: row.get(4)?,
                                label: row.get(5)?,
                                active: row.get::<_, i64>(6)? != 0,
                                created_at: row.get(7)?,
                                updated_at: row.get(8)?,
                            })
                        },
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The binding of a chat.
    pub async fn channel_binding(
        &self,
        channel: &str,
        chat_id: &str,
    ) -> Result<Option<ChannelBinding>> {
        let pool = self.pool.clone();
        let channel = channel.to_string();
        let chat_id = chat_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .query_row(
                        "SELECT channel, chat_id, thread_id, principal_id, owner_id, label, \
                         active, created_at, updated_at FROM channel_bindings \
                         WHERE channel = ?1 AND chat_id = ?2",
                        rusqlite::params![channel, chat_id],
                        |row| {
                            Ok(ChannelBinding {
                                channel: row.get(0)?,
                                chat_id: row.get(1)?,
                                thread_id: row.get(2)?,
                                principal_id: row.get(3)?,
                                owner_id: row.get(4)?,
                                label: row.get(5)?,
                                active: row.get::<_, i64>(6)? != 0,
                                created_at: row.get(7)?,
                                updated_at: row.get(8)?,
                            })
                        },
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The bindings.
    pub async fn list_channel_bindings(&self) -> Result<Vec<ChannelBinding>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT channel, chat_id, thread_id, principal_id, owner_id, label, \
                         active, created_at, updated_at FROM channel_bindings \
                         ORDER BY channel ASC, chat_id ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map([], |row| {
                        Ok(ChannelBinding {
                            channel: row.get(0)?,
                            chat_id: row.get(1)?,
                            thread_id: row.get(2)?,
                            principal_id: row.get(3)?,
                            owner_id: row.get(4)?,
                            label: row.get(5)?,
                            active: row.get::<_, i64>(6)? != 0,
                            created_at: row.get(7)?,
                            updated_at: row.get(8)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Forget a binding.
    pub async fn unbind_channel(&self, channel: &str, chat_id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let channel = channel.to_string();
        let chat_id = chat_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let removed = connection
                    .execute(
                        "DELETE FROM channel_bindings WHERE channel = ?1 AND chat_id = ?2",
                        rusqlite::params![channel, chat_id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(removed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record a channel message.
    ///
    /// A message with an idempotency key that has already been recorded is not recorded
    /// twice: the existing row is returned.
    #[allow(clippy::too_many_arguments)]
    pub async fn record_channel_message(
        &self,
        channel: &str,
        chat_id: &str,
        direction: &str,
        thread_id: Option<ThreadId>,
        run_id: Option<&str>,
        message_id: Option<&str>,
        body: Option<&str>,
        media_kind: Option<&str>,
        media_ref: Option<&str>,
        idempotency_key: Option<&str>,
    ) -> Result<ChannelMessage> {
        let id = phoenix_core::EventId::new().to_string();
        let channel = channel.to_string();
        let chat_id = chat_id.to_string();
        let direction = direction.to_string();
        let thread_id = thread_id.map(|value| value.to_string());
        let run_id = run_id.map(|value| value.to_string());
        let message_id = message_id.map(|value| value.to_string());
        let body = body.map(|value| value.to_string());
        let media_kind = media_kind.map(|value| value.to_string());
        let media_ref = media_ref.map(|value| value.to_string());
        let idempotency_key = idempotency_key.map(|value| value.to_string());
        let pool = self.pool.clone();

        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                if let Some(key) = &idempotency_key {
                    let existing: Option<String> = connection
                        .query_row(
                            "SELECT id FROM channel_messages WHERE idempotency_key = ?1",
                            rusqlite::params![key],
                            |row| row.get(0),
                        )
                        .optional()
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    if let Some(existing) = existing {
                        return connection
                            .query_row(
                                "SELECT id, channel, chat_id, direction, thread_id, run_id, \
                                 message_id, body, media_kind, media_ref, status, error, \
                                 idempotency_key, created_at, sent_at FROM channel_messages \
                                 WHERE id = ?1",
                                rusqlite::params![existing],
                                |row| channel_message_from_row(row),
                            )
                            .map_err(|error| PhoenixError::Storage(error.to_string()));
                    }
                }
                connection
                    .execute(
                        "INSERT INTO channel_messages(id, channel, chat_id, direction, thread_id, \
                         run_id, message_id, body, media_kind, media_ref, status, \
                         idempotency_key, created_at) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'queued', ?11, \
                         datetime('now'))",
                        rusqlite::params![
                            id,
                            channel,
                            chat_id,
                            direction,
                            thread_id,
                            run_id,
                            message_id,
                            body,
                            media_kind,
                            media_ref,
                            idempotency_key
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                connection
                    .query_row(
                        "SELECT id, channel, chat_id, direction, thread_id, run_id, message_id, \
                         body, media_kind, media_ref, status, error, idempotency_key, created_at, \
                         sent_at FROM channel_messages WHERE id = ?1",
                        rusqlite::params![id],
                        |row| channel_message_from_row(row),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Mark a message as delivered.
    pub async fn mark_channel_message_sent(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE channel_messages SET status = 'sent', sent_at = datetime('now') \
                         WHERE id = ?1",
                        rusqlite::params![id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Mark a message as failed.
    pub async fn mark_channel_message_failed(&self, id: &str, error: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let error = error.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE channel_messages SET status = 'failed', error = ?2 \
                         WHERE id = ?1",
                        rusqlite::params![id, error],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The messages of a chat, oldest first.
    pub async fn list_channel_messages(
        &self,
        channel: &str,
        chat_id: &str,
        limit: usize,
    ) -> Result<Vec<ChannelMessage>> {
        let pool = self.pool.clone();
        let channel = channel.to_string();
        let chat_id = chat_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT id, channel, chat_id, direction, thread_id, run_id, message_id, \
                         body, media_kind, media_ref, status, error, idempotency_key, created_at, \
                         sent_at FROM channel_messages WHERE channel = ?1 AND chat_id = ?2 \
                         ORDER BY created_at ASC, id ASC LIMIT ?3",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(
                        rusqlite::params![channel, chat_id, limit.clamp(1, 500) as i64],
                        |row| channel_message_from_row(row),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Enqueue a delivery.
    ///
    /// The idempotency key makes the enqueue idempotent: a retry after a timeout does
    /// not queue the same message twice.
    pub async fn enqueue_delivery(
        &self,
        channel: &str,
        chat_id: &str,
        payload: &str,
        idempotency_key: Option<&str>,
    ) -> Result<OutboxEntry> {
        let id = phoenix_core::EventId::new().to_string();
        let channel = channel.to_string();
        let chat_id = chat_id.to_string();
        let payload = payload.to_string();
        let idempotency_key = idempotency_key.map(|value| value.to_string());
        let pool = self.pool.clone();

        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                if let Some(key) = &idempotency_key {
                    let existing: Option<String> = connection
                        .query_row(
                            "SELECT id FROM channel_outbox WHERE idempotency_key = ?1",
                            rusqlite::params![key],
                            |row| row.get(0),
                        )
                        .optional()
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    if let Some(existing) = existing {
                        return connection
                            .query_row(
                                "SELECT id, channel, chat_id, payload, attempts, \
                                 next_attempt_at, status, error, idempotency_key, created_at, \
                                 updated_at FROM channel_outbox WHERE id = ?1",
                                rusqlite::params![existing],
                                |row| outbox_from_row(row),
                            )
                            .map_err(|error| PhoenixError::Storage(error.to_string()));
                    }
                }
                connection
                    .execute(
                        "INSERT INTO channel_outbox(id, channel, chat_id, payload, attempts, \
                         next_attempt_at, status, idempotency_key, created_at, updated_at) \
                         VALUES (?1, ?2, ?3, ?4, 0, datetime('now'), 'queued', ?5, \
                         datetime('now'), datetime('now'))",
                        rusqlite::params![id, channel, chat_id, payload, idempotency_key],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                connection
                    .query_row(
                        "SELECT id, channel, chat_id, payload, attempts, next_attempt_at, status, \
                         error, idempotency_key, created_at, updated_at FROM channel_outbox \
                         WHERE id = ?1",
                        rusqlite::params![id],
                        |row| outbox_from_row(row),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The deliveries that are due.
    pub async fn due_deliveries(&self, limit: usize) -> Result<Vec<OutboxEntry>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT id, channel, chat_id, payload, attempts, next_attempt_at, status, \
                         error, idempotency_key, created_at, updated_at FROM channel_outbox \
                         WHERE status = 'queued' AND (next_attempt_at IS NULL OR \
                         next_attempt_at <= datetime('now')) ORDER BY created_at ASC LIMIT ?1",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(rusqlite::params![limit.clamp(1, 500) as i64], |row| {
                        outbox_from_row(row)
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record the outcome of a delivery attempt.
    pub async fn finish_delivery(
        &self,
        id: &str,
        success: bool,
        error: Option<&str>,
        retry_in_secs: Option<i64>,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let error = error.map(|value| value.to_string());
        let pool = pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                if success {
                    connection
                        .execute(
                            "UPDATE channel_outbox SET status = 'sent', error = NULL, \
                             updated_at = datetime('now') WHERE id = ?1",
                            rusqlite::params![id],
                        )
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                } else {
                    connection
                        .execute(
                            "UPDATE channel_outbox SET attempts = attempts + 1, error = ?2, \
                             status = CASE WHEN attempts + 1 >= 5 THEN 'failed' ELSE 'queued' END, \
                             next_attempt_at = datetime('now', ?3), updated_at = datetime('now') \
                             WHERE id = ?1",
                            rusqlite::params![
                                id,
                                error,
                                format!("+{} seconds", retry_in_secs.unwrap_or(30))
                            ],
                        )
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                }
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

/// Read a message row.
fn channel_message_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ChannelMessage> {
    Ok(ChannelMessage {
        id: row.get(0)?,
        channel: row.get(1)?,
        chat_id: row.get(2)?,
        direction: row.get(3)?,
        thread_id: row.get(4)?,
        run_id: row.get(5)?,
        message_id: row.get(6)?,
        body: row.get(7)?,
        media_kind: row.get(8)?,
        media_ref: row.get(9)?,
        status: row.get(10)?,
        error: row.get(11)?,
        idempotency_key: row.get(12)?,
        created_at: row.get(13)?,
        sent_at: row.get(14)?,
    })
}

/// Read an outbox row.
fn outbox_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<OutboxEntry> {
    Ok(OutboxEntry {
        id: row.get(0)?,
        channel: row.get(1)?,
        chat_id: row.get(2)?,
        payload: row.get(3)?,
        attempts: row.get(4)?,
        next_attempt_at: row.get(5)?,
        status: row.get(6)?,
        error: row.get(7)?,
        idempotency_key: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

/// The instant a delivery was queued.
pub fn queued_at() -> String {
    Utc::now().to_rfc3339()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn a_chat_is_bound_to_a_thread_and_the_binding_survives() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("channels.db")).unwrap();
        let thread = ThreadId::new();
        store
            .bind_channel("telegram", "12345", thread, Some("p1"), Some("o1"), None)
            .await
            .unwrap();

        let binding = store
            .channel_binding("telegram", "12345")
            .await
            .unwrap()
            .expect("bound");
        assert_eq!(binding.thread_id, thread.to_string());
        assert_eq!(binding.principal_id.as_deref(), Some("p1"));
        assert!(binding.active);
    }

    #[tokio::test]
    async fn a_message_with_an_idempotency_key_is_recorded_once() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("channels.db")).unwrap();
        let first = store
            .record_channel_message(
                "telegram",
                "12345",
                "inbound",
                None,
                None,
                None,
                Some("hello"),
                None,
                None,
                Some("key-1"),
            )
            .await
            .unwrap();
        let second = store
            .record_channel_message(
                "telegram",
                "12345",
                "inbound",
                None,
                None,
                None,
                Some("hello"),
                None,
                None,
                Some("key-1"),
            )
            .await
            .unwrap();
        assert_eq!(first.id, second.id);
        let messages = store
            .list_channel_messages("telegram", "12345", 10)
            .await
            .unwrap();
        assert_eq!(messages.len(), 1);
    }

    #[tokio::test]
    async fn a_delivery_is_enqueued_once_and_retried_with_backoff() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("channels.db")).unwrap();
        let first = store
            .enqueue_delivery("telegram", "12345", "{}", Some("key-2"))
            .await
            .unwrap();
        let second = store
            .enqueue_delivery("telegram", "12345", "{}", Some("key-2"))
            .await
            .unwrap();
        assert_eq!(first.id, second.id);

        store
            .finish_delivery(&first.id, false, Some("timeout"), Some(30))
            .await
            .unwrap();
        let due = store.due_deliveries(10).await.unwrap();
        // The retry is scheduled 30 seconds out, so it is not due yet.
        assert!(due.is_empty());
    }
}
