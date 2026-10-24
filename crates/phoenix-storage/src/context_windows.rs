//! The context window archive.
//!
//! Compaction shortens a conversation so the model can keep working, but it destroys the
//! *window*: the exact set of messages the model was holding when the window filled up.
//! The transcript in `messages` is never rewritten, so nothing is lost from the database's
//! point of view — but the window as a unit is gone, and a long-running task that spans
//! ten windows needs to be able to go back to the first one.
//!
//! This module stores each window as it was:
//!
//! - one [`ContextWindowRow`] per window, carrying the index, the reason, the user prompt
//!   that opened it and the summary that replaced it;
//! - one [`ContextWindowMessageRow`] per message, so a window can be read back verbatim
//!   *and* searched message by message.
//!
//! The window is a snapshot, not a transcript. A window that is archived twice — the same
//! thread compacted twice with nothing in between — is two windows, and the second one
//! says so. The index (`seq`) is what makes the sequence navigable.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use rusqlite::{OptionalExtension, params};

use crate::store::Store;

/// Why a context window was archived.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowReason {
    /// The window filled up and the conversation was compacted.
    Compaction,
    /// The provider refused the request because the context did not fit.
    Overflow,
    /// The window was archived on request.
    Manual,
}

impl WindowReason {
    /// The stored name of the reason.
    pub fn as_str(&self) -> &'static str {
        match self {
            WindowReason::Compaction => "compaction",
            WindowReason::Overflow => "overflow",
            WindowReason::Manual => "manual",
        }
    }

    /// Read a stored reason. An unknown name is `manual`, because the archive must be
    /// readable even if a future version writes a reason this one does not know.
    pub fn from_str(value: &str) -> Self {
        match value {
            "compaction" => WindowReason::Compaction,
            "overflow" => WindowReason::Overflow,
            _ => WindowReason::Manual,
        }
    }
}

/// One archived context window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextWindowRow {
    /// The window's identifier.
    pub id: String,
    /// The thread the window belongs to.
    pub thread_id: String,
    /// The run that archived the window.
    pub run_id: Option<String>,
    /// Which window of the thread this is, counting from one.
    pub seq: i64,
    /// Why the window was archived.
    pub reason: String,
    /// The number of messages the window held.
    pub message_count: i64,
    /// Whether the window was stored in part.
    ///
    /// A window over the byte budget keeps its head and its tail and drops the middle.
    /// The row says so rather than pretending to be complete.
    pub truncated: bool,
    /// How many messages the window held before the bound was applied.
    pub original_message_count: i64,
    /// The number of messages the thread held in total when the window was archived.
    pub thread_message_count: i64,
    /// The number of bytes the window held.
    pub bytes: i64,
    /// The estimated token count of the window.
    pub tokens: i64,
    /// The user prompt that opened the window.
    pub prompt: String,
    /// The summary that replaced the window in the model's context.
    pub summary: String,
    /// The id of the window's first message.
    pub first_message_id: String,
    /// The id of the window's last message.
    pub last_message_id: String,
    /// When the window was archived.
    pub created_at: String,
}

/// One message inside an archived context window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextWindowMessageRow {
    /// The row's identifier.
    pub id: String,
    /// The window the message belongs to.
    pub window_id: String,
    /// Which window of the thread the message belongs to.
    pub window_seq: i64,
    /// The thread the message belongs to.
    pub thread_id: String,
    /// The message's position inside the window, counting from zero.
    pub position: i64,
    /// The id of the message in the transcript.
    pub message_id: String,
    /// The role that produced the message.
    pub role: String,
    /// The tool that produced the message, when it was a tool result.
    pub name: Option<String>,
    /// The message's text.
    pub content: String,
    /// The number of bytes the message held.
    pub bytes: i64,
    /// When the message was created.
    pub created_at: String,
}

/// A search hit in the archived windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextWindowHit {
    /// The window the hit belongs to.
    pub window_id: String,
    /// Which window of the thread the hit belongs to.
    pub window_seq: i64,
    /// The message the hit is in.
    pub message_id: String,
    /// The role that produced the message.
    pub role: String,
    /// The position of the message inside the window.
    pub position: i64,
    /// The matching text.
    pub content: String,
    /// The number of bytes the message held.
    pub bytes: i64,
}

/// Persistence boundary for archived agent context windows.
#[async_trait]
pub trait ContextWindowRepository: Send + Sync {
    async fn next_context_window_seq(&self, thread_id: &str) -> Result<i64>;
    async fn count_thread_messages(&self, thread_id: &str) -> Result<i64>;
    async fn insert_context_window(
        &self,
        window: &ContextWindowRow,
        messages: &[ContextWindowMessageRow],
    ) -> Result<()>;
    async fn list_context_windows(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> Result<Vec<ContextWindowRow>>;
    async fn get_context_window(&self, id: &str) -> Result<Option<ContextWindowRow>>;
    async fn get_context_window_at(
        &self,
        thread_id: &str,
        seq: i64,
    ) -> Result<Option<ContextWindowRow>>;
    async fn list_context_window_messages(
        &self,
        window_id: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<ContextWindowMessageRow>>;
    async fn count_context_window_messages(&self, window_id: &str) -> Result<i64>;
    async fn search_context_window_messages(
        &self,
        thread_id: Option<&str>,
        query: &str,
        limit: usize,
    ) -> Result<(Vec<ContextWindowHit>, &'static str)>;
    async fn prune_context_windows(&self, thread_id: &str, keep: usize) -> Result<usize>;
}

impl Store {
    // ---- the archive ------------------------------------------------------

    /// The index the next window of a thread will take.
    ///
    /// Windows are numbered from one and never reused, so "window 7" means the same thing
    /// for the whole life of the thread.
    pub async fn next_context_window_seq(&self, thread_id: &str) -> Result<i64> {
        let pool = self.pool.clone();
        let thread_id = thread_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT COALESCE(MAX(seq), 0) + 1 FROM context_windows WHERE thread_id = ?1",
                    params![thread_id],
                    |row| row.get::<_, i64>(0),
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// How many messages a thread holds in total.
    ///
    /// The agent reads a bounded window of a thread back, so the window's own message
    /// count saturates. The thread's count does not, and it is the counter that says
    /// whether the conversation has moved on since the last window was archived.
    pub async fn count_thread_messages(&self, thread_id: &str) -> Result<i64> {
        let pool = self.pool.clone();
        let thread_id = thread_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT COUNT(*) FROM messages WHERE thread_id = ?1",
                    params![thread_id],
                    |row| row.get::<_, i64>(0),
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Archive one context window, with all of its messages.
    ///
    /// The write is transactional: a window whose messages did not land is worse than no
    /// window at all, because it looks complete and is not.
    pub async fn insert_context_window(
        &self,
        window: &ContextWindowRow,
        messages: &[ContextWindowMessageRow],
    ) -> Result<()> {
        let pool = self.pool.clone();
        let window = window.clone();
        let messages = messages.to_vec();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let tx = conn
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                tx.execute(
                    "INSERT INTO context_windows
                        (id, thread_id, run_id, seq, reason, message_count, truncated,
                         original_message_count, thread_message_count, bytes, tokens,
                         prompt, summary, first_message_id, last_message_id, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
                    params![
                        window.id,
                        window.thread_id,
                        window.run_id,
                        window.seq,
                        window.reason,
                        window.message_count,
                        window.truncated as i64,
                        window.original_message_count,
                        window.thread_message_count,
                        window.bytes,
                        window.tokens,
                        window.prompt,
                        window.summary,
                        window.first_message_id,
                        window.last_message_id,
                        window.created_at,
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                for message in &messages {
                    tx.execute(
                        "INSERT INTO context_window_messages
                            (id, window_id, window_seq, thread_id, position, message_id,
                             role, name, content, bytes, created_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                        params![
                            message.id,
                            message.window_id,
                            message.window_seq,
                            message.thread_id,
                            message.position,
                            message.message_id,
                            message.role,
                            message.name,
                            message.content,
                            message.bytes,
                            message.created_at,
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                }
                tx.commit()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The archived windows of a thread, newest first.
    pub async fn list_context_windows(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> Result<Vec<ContextWindowRow>> {
        let pool = self.pool.clone();
        let thread_id = thread_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, thread_id, run_id, seq, reason, message_count, truncated,
                                original_message_count, thread_message_count, bytes, tokens,
                                prompt, summary, first_message_id, last_message_id, created_at
                         FROM context_windows
                         WHERE thread_id = ?1
                         ORDER BY seq DESC
                         LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![thread_id, limit as i64], |row| {
                        context_window_from_row(row)
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// One archived window, by id.
    pub async fn get_context_window(&self, id: &str) -> Result<Option<ContextWindowRow>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, thread_id, run_id, seq, reason, message_count, truncated,
                                original_message_count, thread_message_count, bytes, tokens,
                                prompt, summary, first_message_id, last_message_id, created_at
                         FROM context_windows
                         WHERE id = ?1",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                stmt.query_row(params![id], |row| context_window_from_row(row))
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The window of a thread at a given index.
    pub async fn get_context_window_at(
        &self,
        thread_id: &str,
        seq: i64,
    ) -> Result<Option<ContextWindowRow>> {
        let pool = self.pool.clone();
        let thread_id = thread_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, thread_id, run_id, seq, reason, message_count, truncated,
                                original_message_count, thread_message_count, bytes, tokens,
                                prompt, summary, first_message_id, last_message_id, created_at
                         FROM context_windows
                         WHERE thread_id = ?1 AND seq = ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                stmt.query_row(params![thread_id, seq], |row| context_window_from_row(row))
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The messages of an archived window, in the order they were given.
    pub async fn list_context_window_messages(
        &self,
        window_id: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<ContextWindowMessageRow>> {
        let pool = self.pool.clone();
        let window_id = window_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, window_id, window_seq, thread_id, position, message_id,
                                role, name, content, bytes, created_at
                         FROM context_window_messages
                         WHERE window_id = ?1
                         ORDER BY position ASC
                         LIMIT ?2 OFFSET ?3",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![window_id, limit as i64, offset as i64], |row| {
                        context_window_message_from_row(row)
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// How many messages an archived window holds.
    pub async fn count_context_window_messages(&self, window_id: &str) -> Result<i64> {
        let pool = self.pool.clone();
        let window_id = window_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT COUNT(*) FROM context_window_messages WHERE window_id = ?1",
                    params![window_id],
                    |row| row.get::<_, i64>(0),
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Search the archived windows of a thread.
    ///
    /// The full-text index is tried first. When the query is not a word the index can
    /// match — a path fragment, a punctuation-heavy identifier — the scan falls back to a
    /// `LIKE` pass, and the result says which one answered.
    pub async fn search_context_window_messages(
        &self,
        thread_id: Option<&str>,
        query: &str,
        limit: usize,
    ) -> Result<(Vec<ContextWindowHit>, &'static str)> {
        let pool = self.pool.clone();
        let thread_id = thread_id.map(str::to_string);
        let query = query.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let trimmed = query.trim();
                if trimmed.is_empty() {
                    return Ok((Vec::new(), "empty"));
                }
                // The full-text index. The query is quoted so a user-supplied phrase is
                // searched for as a phrase, and a stray quote cannot break the statement.
                //
                // The MATCH names the table, not its alias: SQLite resolves a MATCH
                // constraint against the schema and rejects an alias with "no such
                // column". The join is on the message id, for the same reason the session
                // search joins on the id rather than on the rowid.
                let phrase = format!("\"{}\"", trimmed.replace('"', "\"\""));
                let fts = conn
                    .prepare(
                        "SELECT m.window_id, m.window_seq, m.message_id, m.role, m.position,
                                m.content, m.bytes
                         FROM context_window_messages_fts f
                         JOIN context_window_messages m ON m.message_id = f.message_id
                         WHERE context_window_messages_fts MATCH ?1
                           AND (?2 IS NULL OR m.thread_id = ?2)
                         ORDER BY m.window_seq DESC, m.position ASC
                         LIMIT ?3",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()));
                if let Ok(mut stmt) = fts {
                    let rows = stmt.query_map(params![phrase, thread_id, limit as i64], |row| {
                        Ok(ContextWindowHit {
                            window_id: row.get(0)?,
                            window_seq: row.get(1)?,
                            message_id: row.get(2)?,
                            role: row.get(3)?,
                            position: row.get(4)?,
                            content: row.get(5)?,
                            bytes: row.get(6)?,
                        })
                    });
                    if let Ok(rows) = rows {
                        let hits: Vec<ContextWindowHit> =
                            rows.filter_map(std::result::Result::ok).collect();
                        if !hits.is_empty() {
                            return Ok((hits, "fts"));
                        }
                    }
                }
                // The fallback. A LIKE scan is slower but it matches anything, including a
                // path fragment the tokenizer split apart.
                let pattern = format!("%{}%", trimmed.replace('%', "\\%").replace('_', "\\_"));
                let mut stmt = conn
                    .prepare(
                        "SELECT window_id, window_seq, message_id, role, position, content, bytes
                         FROM context_window_messages
                         WHERE content LIKE ?1 ESCAPE '\\'
                           AND (?2 IS NULL OR thread_id = ?2)
                         ORDER BY window_seq DESC, position ASC
                         LIMIT ?3",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![pattern, thread_id, limit as i64], |row| {
                        Ok(ContextWindowHit {
                            window_id: row.get(0)?,
                            window_seq: row.get(1)?,
                            message_id: row.get(2)?,
                            role: row.get(3)?,
                            position: row.get(4)?,
                            content: row.get(5)?,
                            bytes: row.get(6)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let hits = rows
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok((hits, "scan"))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Drop the oldest windows of a thread, keeping the newest `keep` of them.
    ///
    /// The archive is bounded: a thread that runs for a week must not fill the disk. The
    /// windows that are dropped are the oldest ones, because the recent ones are the ones
    /// a continuing task is still working through.
    pub async fn prune_context_windows(&self, thread_id: &str, keep: usize) -> Result<usize> {
        let pool = self.pool.clone();
        let thread_id = thread_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let tx = conn
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                // The messages go with the window: the cascade does it, but doing it here
                // keeps the count honest even if the foreign key was never enforced.
                tx.execute(
                    "DELETE FROM context_window_messages
                     WHERE window_id IN (
                         SELECT id FROM context_windows
                         WHERE thread_id = ?1
                           AND id NOT IN (
                               SELECT id FROM context_windows
                               WHERE thread_id = ?1
                               ORDER BY seq DESC
                               LIMIT ?2
                           )
                     )",
                    params![thread_id, keep as i64],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let removed = tx
                    .execute(
                        "DELETE FROM context_windows
                         WHERE thread_id = ?1
                           AND id NOT IN (
                               SELECT id FROM context_windows
                               WHERE thread_id = ?1
                               ORDER BY seq DESC
                               LIMIT ?2
                           )",
                        params![thread_id, keep as i64],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                tx.commit()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(removed)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

#[async_trait]
impl ContextWindowRepository for Store {
    async fn next_context_window_seq(&self, thread_id: &str) -> Result<i64> {
        Store::next_context_window_seq(self, thread_id).await
    }
    async fn count_thread_messages(&self, thread_id: &str) -> Result<i64> {
        Store::count_thread_messages(self, thread_id).await
    }
    async fn insert_context_window(
        &self,
        window: &ContextWindowRow,
        messages: &[ContextWindowMessageRow],
    ) -> Result<()> {
        Store::insert_context_window(self, window, messages).await
    }
    async fn list_context_windows(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> Result<Vec<ContextWindowRow>> {
        Store::list_context_windows(self, thread_id, limit).await
    }
    async fn get_context_window(&self, id: &str) -> Result<Option<ContextWindowRow>> {
        Store::get_context_window(self, id).await
    }
    async fn get_context_window_at(
        &self,
        thread_id: &str,
        seq: i64,
    ) -> Result<Option<ContextWindowRow>> {
        Store::get_context_window_at(self, thread_id, seq).await
    }
    async fn list_context_window_messages(
        &self,
        window_id: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<ContextWindowMessageRow>> {
        Store::list_context_window_messages(self, window_id, offset, limit).await
    }
    async fn count_context_window_messages(&self, window_id: &str) -> Result<i64> {
        Store::count_context_window_messages(self, window_id).await
    }
    async fn search_context_window_messages(
        &self,
        thread_id: Option<&str>,
        query: &str,
        limit: usize,
    ) -> Result<(Vec<ContextWindowHit>, &'static str)> {
        Store::search_context_window_messages(self, thread_id, query, limit).await
    }
    async fn prune_context_windows(&self, thread_id: &str, keep: usize) -> Result<usize> {
        Store::prune_context_windows(self, thread_id, keep).await
    }
}

/// Read one window row.
fn context_window_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ContextWindowRow> {
    Ok(ContextWindowRow {
        id: row.get(0)?,
        thread_id: row.get(1)?,
        run_id: row.get(2)?,
        seq: row.get(3)?,
        reason: row.get(4)?,
        message_count: row.get(5)?,
        truncated: row.get::<_, i64>(6)? != 0,
        original_message_count: row.get(7)?,
        thread_message_count: row.get(8)?,
        bytes: row.get(9)?,
        tokens: row.get(10)?,
        prompt: row.get(11)?,
        summary: row.get(12)?,
        first_message_id: row.get(13)?,
        last_message_id: row.get(14)?,
        created_at: row.get(15)?,
    })
}

/// Read one window message row.
fn context_window_message_from_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<ContextWindowMessageRow> {
    Ok(ContextWindowMessageRow {
        id: row.get(0)?,
        window_id: row.get(1)?,
        window_seq: row.get(2)?,
        thread_id: row.get(3)?,
        position: row.get(4)?,
        message_id: row.get(5)?,
        role: row.get(6)?,
        name: row.get(7)?,
        content: row.get(8)?,
        bytes: row.get(9)?,
        created_at: row.get(10)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use phoenix_core::ThreadId;

    /// A store on a throwaway database.
    ///
    /// A store on a throwaway database.
    ///
    /// The directory is leaked into the test so the database outlives the helper: a
    /// `TempDir` that is dropped here would delete the file the store still has open.
    fn store() -> Store {
        let dir = Box::leak(Box::new(tempfile::tempdir().expect("a temp dir")));
        let path = dir.path().join("phoenix.db");
        Store::new(&path).expect("a store")
    }

    fn window(thread_id: &str, seq: i64) -> ContextWindowRow {
        ContextWindowRow {
            id: format!("win-{seq}"),
            thread_id: thread_id.to_string(),
            run_id: Some("run-1".into()),
            seq,
            reason: "compaction".into(),
            message_count: 2,
            truncated: false,
            original_message_count: 2,
            thread_message_count: 2,
            bytes: 42,
            tokens: 10,
            prompt: "the original request".into(),
            summary: "a summary".into(),
            first_message_id: "msg-1".into(),
            last_message_id: "msg-2".into(),
            created_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    fn message(
        window_id: &str,
        thread_id: &str,
        seq: i64,
        position: i64,
        content: &str,
    ) -> ContextWindowMessageRow {
        ContextWindowMessageRow {
            id: format!("{window_id}-m{position}"),
            window_id: window_id.to_string(),
            window_seq: seq,
            thread_id: thread_id.to_string(),
            position,
            message_id: format!("msg-{position}"),
            role: "user".into(),
            name: None,
            content: content.into(),
            bytes: content.len() as i64,
            created_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    #[tokio::test]
    async fn a_window_is_stored_and_read_back() {
        let store = store();
        let thread = ThreadId::new();
        store.create_thread(thread, Some("t"), None).await.unwrap();
        let row = window(&thread.to_string(), 1);
        let messages = vec![
            message("win-1", &thread.to_string(), 1, 0, "the original request"),
            message("win-1", &thread.to_string(), 1, 1, "the answer"),
        ];
        store
            .insert_context_window(&row, &messages)
            .await
            .expect("the window lands");
        let read = store
            .get_context_window("win-1")
            .await
            .expect("a read")
            .expect("the window");
        assert_eq!(read.seq, 1);
        assert_eq!(read.prompt, "the original request");
        assert_eq!(read.message_count, 2);
        let read_messages = store
            .list_context_window_messages("win-1", 0, 100)
            .await
            .expect("the messages");
        assert_eq!(read_messages.len(), 2);
        assert_eq!(read_messages[0].content, "the original request");
    }

    #[tokio::test]
    async fn the_windows_are_numbered_in_order() {
        let store = store();
        let thread = ThreadId::new();
        store.create_thread(thread, Some("t"), None).await.unwrap();
        let tid = thread.to_string();
        assert_eq!(store.next_context_window_seq(&tid).await.unwrap(), 1);
        store
            .insert_context_window(&window(&tid, 1), &[])
            .await
            .unwrap();
        assert_eq!(store.next_context_window_seq(&tid).await.unwrap(), 2);
        store
            .insert_context_window(&window(&tid, 2), &[])
            .await
            .unwrap();
        let windows = store.list_context_windows(&tid, 10).await.unwrap();
        assert_eq!(windows.len(), 2);
        // Newest first.
        assert_eq!(windows[0].seq, 2);
        assert_eq!(windows[1].seq, 1);
    }

    #[tokio::test]
    async fn the_archive_is_searchable() {
        let store = store();
        let thread = ThreadId::new();
        store.create_thread(thread, Some("t"), None).await.unwrap();
        let tid = thread.to_string();
        let mut row = window(&tid, 1);
        row.thread_id = tid.clone();
        store
            .insert_context_window(
                &row,
                &[message(
                    "win-1",
                    &tid,
                    1,
                    0,
                    "the migration is called aurora",
                )],
            )
            .await
            .unwrap();
        let (hits, strategy) = store
            .search_context_window_messages(Some(&tid), "aurora", 10)
            .await
            .expect("a search");
        assert_eq!(hits.len(), 1);
        // The full-text index answers a plain word; the scan is only the fallback.
        assert_eq!(strategy, "fts", "the search fell back to the scan");
        assert_eq!(hits[0].content, "the migration is called aurora");
    }

    #[tokio::test]
    async fn the_index_holds_the_archived_messages() {
        let store = store();
        let thread = ThreadId::new();
        store.create_thread(thread, Some("t"), None).await.unwrap();
        let tid = thread.to_string();
        let mut row = window(&tid, 1);
        row.thread_id = tid.clone();
        store
            .insert_context_window(
                &row,
                &[message(
                    "win-1",
                    &tid,
                    1,
                    0,
                    "the migration is called aurora",
                )],
            )
            .await
            .unwrap();
        let pool = store.pool.clone();
        let indexed = pool
            .with_conn(|conn| {
                conn.query_row(
                    "SELECT count(*) FROM context_window_messages_fts",
                    [],
                    |row| row.get::<_, i64>(0),
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
            .expect("the index is readable");
        assert!(indexed > 0, "the index holds no rows");
    }

    #[tokio::test]
    async fn a_search_falls_back_to_a_scan_when_the_index_cannot_answer() {
        let store = store();
        let thread = ThreadId::new();
        store.create_thread(thread, Some("t"), None).await.unwrap();
        let tid = thread.to_string();
        let mut row = window(&tid, 1);
        row.thread_id = tid.clone();
        store
            .insert_context_window(
                &row,
                &[message(
                    "win-1",
                    &tid,
                    1,
                    0,
                    "the path is crates/phoenix-agent/src/lib.rs",
                )],
            )
            .await
            .unwrap();
        // A fragment that falls inside a single word is not a term the tokenizer can
        // match, so the index cannot answer it and the scan does.
        let (hits, strategy) = store
            .search_context_window_messages(Some(&tid), "enix-ag", 10)
            .await
            .expect("a search");
        assert_eq!(hits.len(), 1);
        assert_eq!(strategy, "scan");
    }

    #[tokio::test]
    async fn a_search_that_matches_nothing_finds_nothing() {
        let store = store();
        let thread = ThreadId::new();
        store.create_thread(thread, Some("t"), None).await.unwrap();
        let tid = thread.to_string();
        let (hits, _) = store
            .search_context_window_messages(Some(&tid), "nothing here", 10)
            .await
            .expect("a search");
        assert!(hits.is_empty());
    }

    #[tokio::test]
    async fn the_oldest_windows_are_pruned_first() {
        let store = store();
        let thread = ThreadId::new();
        store.create_thread(thread, Some("t"), None).await.unwrap();
        let tid = thread.to_string();
        for seq in 1..=4 {
            let mut row = window(&tid, seq);
            row.id = format!("win-{seq}");
            row.thread_id = tid.clone();
            store
                .insert_context_window(&row, &[message(&row.id, &tid, seq, 0, "hello")])
                .await
                .unwrap();
        }
        let removed = store.prune_context_windows(&tid, 2).await.unwrap();
        assert_eq!(removed, 2);
        let windows = store.list_context_windows(&tid, 10).await.unwrap();
        assert_eq!(windows.len(), 2);
        assert_eq!(windows[0].seq, 4);
        assert_eq!(windows[1].seq, 3);
        // The messages of the pruned windows go with them.
        assert_eq!(
            store.count_context_window_messages("win-1").await.unwrap(),
            0
        );
        assert_eq!(
            store.count_context_window_messages("win-4").await.unwrap(),
            1
        );
    }
}
