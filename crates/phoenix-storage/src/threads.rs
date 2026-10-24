//! Thread-scoped records: state, history, branches, feedback, uploads, artifacts, suggestions,
//! scheduled tasks and the agent message plane.

use phoenix_core::{PhoenixError, Result, ThreadId};
use rusqlite::{OptionalExtension, params};

use crate::store::Store;

/// A resumable state entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadStateRow {
    pub thread_id: String,
    pub key: String,
    pub value: String,
    pub updated_at: String,
}

/// A history entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadHistoryRow {
    pub id: String,
    pub thread_id: String,
    pub seq: i64,
    pub kind: String,
    pub payload: String,
    pub previous_message_id: Option<String>,
    pub created_at: String,
}

/// A branch of a thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadBranchRow {
    pub id: String,
    pub thread_id: String,
    pub name: String,
    pub parent_id: Option<String>,
    pub state: String,
    pub created_at: String,
}

/// Feedback recorded against a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadFeedbackRow {
    pub id: String,
    pub thread_id: String,
    pub run_id: Option<String>,
    pub category: String,
    pub rating: i64,
    pub comment: Option<String>,
    pub created_at: String,
}

/// An uploaded file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadUploadRow {
    pub id: String,
    pub thread_id: String,
    pub filename: String,
    pub path: String,
    pub bytes: i64,
    pub content_type: Option<String>,
    pub created_at: String,
}

/// A produced artifact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadArtifactRow {
    pub id: String,
    pub thread_id: String,
    pub run_id: Option<String>,
    pub path: String,
    pub kind: Option<String>,
    pub bytes: i64,
    pub created_at: String,
}

/// A suggested next action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadSuggestionRow {
    pub id: String,
    pub thread_id: String,
    pub kind: String,
    pub text: String,
    pub used: bool,
    pub created_at: String,
}

/// A thread-scoped scheduled task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadScheduledTaskRow {
    pub id: String,
    pub thread_id: String,
    pub kind: String,
    pub spec: String,
    pub state: String,
    pub due_at: Option<String>,
    pub last_run_at: Option<String>,
    pub created_at: String,
}

/// An agent message in a thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadAgentMessageRow {
    pub id: String,
    pub thread_id: String,
    pub from_agent: String,
    pub to_agent: Option<String>,
    pub kind: String,
    pub content: String,
    pub status: String,
    pub read_at: Option<String>,
    pub acked_at: Option<String>,
    pub created_at: String,
}

/// A member of a thread's agent roster.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadAgentRosterRow {
    pub thread_id: String,
    pub agent_name: String,
    pub role: Option<String>,
    pub status: String,
    pub updated_at: String,
}

impl Store {
    // ---- thread lifecycle --------------------------------------------------

    /// Update a thread's title and workspace.
    pub async fn update_thread(
        &self,
        id: ThreadId,
        title: Option<&str>,
        workspace: Option<&str>,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let title = title.map(str::to_string);
        let workspace = workspace.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE threads SET title = COALESCE(?2, title),
                                workspace = COALESCE(?3, workspace),
                                updated_at = datetime('now')
                         WHERE id = ?1",
                        params![id, title, workspace],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // ---- state -------------------------------------------------------------

    /// Set a state entry.
    pub async fn set_thread_state(&self, thread_id: &str, key: &str, value: &str) -> Result<()> {
        let pool = self.pool.clone();
        let thread_id = thread_id.to_string();
        let key = key.to_string();
        let value = value.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO thread_state(thread_id, key, value, updated_at)
                     VALUES (?1, ?2, ?3, datetime('now'))
                     ON CONFLICT(thread_id, key) DO UPDATE SET
                        value = excluded.value, updated_at = datetime('now')",
                    params![thread_id, key, value],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Read every state entry of a thread.
    pub async fn list_thread_state(&self, thread_id: &str) -> Result<Vec<ThreadStateRow>> {
        let pool = self.pool.clone();
        let thread_id = thread_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT thread_id, key, value, updated_at
                         FROM thread_state WHERE thread_id = ?1 ORDER BY key ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![thread_id], |row| {
                        Ok(ThreadStateRow {
                            thread_id: row.get(0)?,
                            key: row.get(1)?,
                            value: row.get(2)?,
                            updated_at: row.get(3)?,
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

    // ---- history -----------------------------------------------------------

    /// Append a history entry.
    pub async fn append_thread_history(&self, entry: &ThreadHistoryRow) -> Result<i64> {
        let pool = self.pool.clone();
        let entry = entry.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let seq: i64 = conn
                    .query_row(
                        "SELECT COALESCE(MAX(seq), 0) + 1 FROM thread_history WHERE thread_id = ?1",
                        params![entry.thread_id],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                conn.execute(
                    "INSERT INTO thread_history(id, thread_id, seq, kind, payload,
                                               previous_message_id, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        entry.id,
                        entry.thread_id,
                        seq,
                        entry.kind,
                        entry.payload,
                        entry.previous_message_id,
                        entry.created_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(seq)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a thread's history.
    pub async fn list_thread_history(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> Result<Vec<ThreadHistoryRow>> {
        let pool = self.pool.clone();
        let thread_id = thread_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, thread_id, seq, kind, payload, previous_message_id, created_at
                         FROM thread_history WHERE thread_id = ?1 ORDER BY seq ASC LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![thread_id, limit as i64], |row| {
                        Ok(ThreadHistoryRow {
                            id: row.get(0)?,
                            thread_id: row.get(1)?,
                            seq: row.get(2)?,
                            kind: row.get(3)?,
                            payload: row.get(4)?,
                            previous_message_id: row.get(5)?,
                            created_at: row.get(6)?,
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

    // ---- branches ----------------------------------------------------------

    /// Create a branch of a thread.
    pub async fn insert_thread_branch(&self, branch: &ThreadBranchRow) -> Result<()> {
        let pool = self.pool.clone();
        let branch = branch.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO thread_branches(id, thread_id, name, parent_id, state, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        branch.id,
                        branch.thread_id,
                        branch.name,
                        branch.parent_id,
                        branch.state,
                        branch.created_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a thread's branches.
    pub async fn list_thread_branches(&self, thread_id: &str) -> Result<Vec<ThreadBranchRow>> {
        let pool = self.pool.clone();
        let thread_id = thread_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, thread_id, name, parent_id, state, created_at
                         FROM thread_branches WHERE thread_id = ?1 ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![thread_id], |row| {
                        Ok(ThreadBranchRow {
                            id: row.get(0)?,
                            thread_id: row.get(1)?,
                            name: row.get(2)?,
                            parent_id: row.get(3)?,
                            state: row.get(4)?,
                            created_at: row.get(5)?,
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

    // ---- feedback ----------------------------------------------------------

    /// Record feedback.
    pub async fn insert_thread_feedback(&self, feedback: &ThreadFeedbackRow) -> Result<()> {
        let pool = self.pool.clone();
        let feedback = feedback.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO thread_feedback(id, thread_id, run_id, category, rating, comment,
                                                created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        feedback.id,
                        feedback.thread_id,
                        feedback.run_id,
                        feedback.category,
                        feedback.rating,
                        feedback.comment,
                        feedback.created_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a thread's feedback.
    pub async fn list_thread_feedback(
        &self,
        thread_id: &str,
        run_id: Option<&str>,
    ) -> Result<Vec<ThreadFeedbackRow>> {
        let pool = self.pool.clone();
        let thread_id = thread_id.to_string();
        let run_id = run_id.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, thread_id, run_id, category, rating, comment, created_at
                         FROM thread_feedback
                         WHERE thread_id = ?1 AND (?2 IS NULL OR run_id = ?2)
                         ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![thread_id, run_id], |row| {
                        Ok(ThreadFeedbackRow {
                            id: row.get(0)?,
                            thread_id: row.get(1)?,
                            run_id: row.get(2)?,
                            category: row.get(3)?,
                            rating: row.get(4)?,
                            comment: row.get(5)?,
                            created_at: row.get(6)?,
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

    /// Delete a feedback record.
    pub async fn delete_thread_feedback(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute("DELETE FROM thread_feedback WHERE id = ?1", params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Delete feedback only when it belongs to the specified thread.
    pub async fn delete_thread_feedback_for_thread(
        &self,
        thread_id: &str,
        id: &str,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let thread_id = thread_id.to_string();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "DELETE FROM thread_feedback WHERE id = ?1 AND thread_id = ?2",
                        params![id, thread_id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // ---- uploads and artifacts --------------------------------------------

    /// Record an upload.
    pub async fn insert_thread_upload(&self, upload: &ThreadUploadRow) -> Result<()> {
        let pool = self.pool.clone();
        let upload = upload.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO thread_uploads(id, thread_id, filename, path, bytes, content_type,
                                               created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                     ON CONFLICT(thread_id, filename) DO UPDATE SET
                        path = excluded.path, bytes = excluded.bytes",
                    params![
                        upload.id,
                        upload.thread_id,
                        upload.filename,
                        upload.path,
                        upload.bytes,
                        upload.content_type,
                        upload.created_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a thread's uploads.
    pub async fn list_thread_uploads(&self, thread_id: &str) -> Result<Vec<ThreadUploadRow>> {
        let pool = self.pool.clone();
        let thread_id = thread_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, thread_id, filename, path, bytes, content_type, created_at
                         FROM thread_uploads WHERE thread_id = ?1 ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![thread_id], |row| {
                        Ok(ThreadUploadRow {
                            id: row.get(0)?,
                            thread_id: row.get(1)?,
                            filename: row.get(2)?,
                            path: row.get(3)?,
                            bytes: row.get(4)?,
                            content_type: row.get(5)?,
                            created_at: row.get(6)?,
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

    /// Delete an upload.
    pub async fn delete_thread_upload(&self, thread_id: &str, filename: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let thread_id = thread_id.to_string();
        let filename = filename.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "DELETE FROM thread_uploads WHERE thread_id = ?1 AND filename = ?2",
                        params![thread_id, filename],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record an artifact.
    pub async fn insert_thread_artifact(&self, artifact: &ThreadArtifactRow) -> Result<()> {
        let pool = self.pool.clone();
        let artifact = artifact.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO thread_artifacts(id, thread_id, run_id, path, kind, bytes, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        artifact.id,
                        artifact.thread_id,
                        artifact.run_id,
                        artifact.path,
                        artifact.kind,
                        artifact.bytes,
                        artifact.created_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a thread's artifacts.
    pub async fn list_thread_artifacts(
        &self,
        thread_id: &str,
        run_id: Option<&str>,
    ) -> Result<Vec<ThreadArtifactRow>> {
        let pool = self.pool.clone();
        let thread_id = thread_id.to_string();
        let run_id = run_id.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, thread_id, run_id, path, kind, bytes, created_at
                         FROM thread_artifacts
                         WHERE thread_id = ?1 AND (?2 IS NULL OR run_id = ?2)
                         ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![thread_id, run_id], |row| {
                        Ok(ThreadArtifactRow {
                            id: row.get(0)?,
                            thread_id: row.get(1)?,
                            run_id: row.get(2)?,
                            path: row.get(3)?,
                            kind: row.get(4)?,
                            bytes: row.get(5)?,
                            created_at: row.get(6)?,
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

    // ---- suggestions, scheduled tasks, agent messages -----------------------

    /// Record a suggestion.
    pub async fn insert_thread_suggestion(&self, suggestion: &ThreadSuggestionRow) -> Result<()> {
        let pool = self.pool.clone();
        let suggestion = suggestion.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO thread_suggestions(id, thread_id, kind, text, used, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        suggestion.id,
                        suggestion.thread_id,
                        suggestion.kind,
                        suggestion.text,
                        i64::from(suggestion.used),
                        suggestion.created_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a thread's suggestions.
    pub async fn list_thread_suggestions(
        &self,
        thread_id: &str,
    ) -> Result<Vec<ThreadSuggestionRow>> {
        let pool = self.pool.clone();
        let thread_id = thread_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, thread_id, kind, text, used, created_at
                         FROM thread_suggestions WHERE thread_id = ?1 ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![thread_id], |row| {
                        Ok(ThreadSuggestionRow {
                            id: row.get(0)?,
                            thread_id: row.get(1)?,
                            kind: row.get(2)?,
                            text: row.get(3)?,
                            used: row.get::<_, i64>(4)? != 0,
                            created_at: row.get(5)?,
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

    /// Record a thread-scoped scheduled task.
    pub async fn insert_thread_scheduled_task(&self, task: &ThreadScheduledTaskRow) -> Result<()> {
        let pool = self.pool.clone();
        let task = task.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO thread_scheduled_tasks(id, thread_id, kind, spec, state, due_at,
                                                       last_run_at, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        task.id,
                        task.thread_id,
                        task.kind,
                        task.spec,
                        task.state,
                        task.due_at,
                        task.last_run_at,
                        task.created_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a thread's scheduled tasks.
    pub async fn list_thread_scheduled_tasks(
        &self,
        thread_id: &str,
    ) -> Result<Vec<ThreadScheduledTaskRow>> {
        let pool = self.pool.clone();
        let thread_id = thread_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, thread_id, kind, spec, state, due_at, last_run_at, created_at
                         FROM thread_scheduled_tasks WHERE thread_id = ?1 ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![thread_id], |row| {
                        Ok(ThreadScheduledTaskRow {
                            id: row.get(0)?,
                            thread_id: row.get(1)?,
                            kind: row.get(2)?,
                            spec: row.get(3)?,
                            state: row.get(4)?,
                            due_at: row.get(5)?,
                            last_run_at: row.get(6)?,
                            created_at: row.get(7)?,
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

    /// Post an agent message into a thread.
    pub async fn insert_thread_agent_message(&self, message: &ThreadAgentMessageRow) -> Result<()> {
        let pool = self.pool.clone();
        let message = message.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO thread_agent_messages(id, thread_id, from_agent, to_agent, kind,
                                                    content, status, read_at, acked_at, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    params![
                        message.id,
                        message.thread_id,
                        message.from_agent,
                        message.to_agent,
                        message.kind,
                        message.content,
                        message.status,
                        message.read_at,
                        message.acked_at,
                        message.created_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a thread's agent messages.
    pub async fn list_thread_agent_messages(
        &self,
        thread_id: &str,
        to_agent: Option<&str>,
    ) -> Result<Vec<ThreadAgentMessageRow>> {
        let pool = self.pool.clone();
        let thread_id = thread_id.to_string();
        let to_agent = to_agent.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, thread_id, from_agent, to_agent, kind, content, status, read_at,
                                acked_at, created_at
                         FROM thread_agent_messages
                         WHERE thread_id = ?1 AND (?2 IS NULL OR to_agent = ?2)
                         ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![thread_id, to_agent], |row| {
                        Ok(ThreadAgentMessageRow {
                            id: row.get(0)?,
                            thread_id: row.get(1)?,
                            from_agent: row.get(2)?,
                            to_agent: row.get(3)?,
                            kind: row.get(4)?,
                            content: row.get(5)?,
                            status: row.get(6)?,
                            read_at: row.get(7)?,
                            acked_at: row.get(8)?,
                            created_at: row.get(9)?,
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

    /// Mark an agent message read or acknowledged.
    pub async fn set_thread_agent_message_status(&self, id: &str, status: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let status = status.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE thread_agent_messages SET
                            status = ?2,
                            read_at = CASE WHEN ?2 IN ('read', 'acked') THEN datetime('now') ELSE read_at END,
                            acked_at = CASE WHEN ?2 = 'acked' THEN datetime('now') ELSE acked_at END
                         WHERE id = ?1",
                        params![id, status],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Register an agent in a thread's roster.
    pub async fn upsert_thread_agent_roster(
        &self,
        thread_id: &str,
        agent_name: &str,
        role: Option<&str>,
        status: &str,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let thread_id = thread_id.to_string();
        let agent_name = agent_name.to_string();
        let role = role.map(str::to_string);
        let status = status.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO thread_agent_roster(thread_id, agent_name, role, status, updated_at)
                     VALUES (?1, ?2, ?3, ?4, datetime('now'))
                     ON CONFLICT(thread_id, agent_name) DO UPDATE SET
                        role = excluded.role, status = excluded.status,
                        updated_at = datetime('now')",
                    params![thread_id, agent_name, role, status],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a thread's agent roster.
    pub async fn list_thread_agent_roster(
        &self,
        thread_id: &str,
    ) -> Result<Vec<ThreadAgentRosterRow>> {
        let pool = self.pool.clone();
        let thread_id = thread_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT thread_id, agent_name, role, status, updated_at
                         FROM thread_agent_roster WHERE thread_id = ?1 ORDER BY agent_name ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![thread_id], |row| {
                        Ok(ThreadAgentRosterRow {
                            thread_id: row.get(0)?,
                            agent_name: row.get(1)?,
                            role: row.get(2)?,
                            status: row.get(3)?,
                            updated_at: row.get(4)?,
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

    // ---- session posture ---------------------------------------------------

    /// The permission mode a session runs under.
    ///
    /// A session that has never been configured runs as `default`: every gated call is
    /// parked for a human. The mode is read as a string because the storage layer does
    /// not know the mode vocabulary — that belongs to the trust layer, which parses it
    /// and falls back to the conservative mode when it meets a name it does not know.
    pub async fn thread_mode(&self, thread_id: &str) -> Result<String> {
        let pool = self.pool.clone();
        let thread_id = thread_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT mode FROM threads WHERE id = ?1",
                    params![thread_id],
                    |row| row.get::<_, String>(0),
                )
                .optional()
                .map(|mode| mode.unwrap_or_else(|| "default".to_string()))
                .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Set the permission mode a session runs under.
    pub async fn set_thread_mode(&self, thread_id: &str, mode: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let thread_id = thread_id.to_string();
        let mode = mode.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE threads SET mode = ?2, updated_at = datetime('now') WHERE id = ?1",
                        params![thread_id, mode],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The name other sessions address this one by.
    pub async fn thread_session_name(&self, thread_id: &str) -> Result<Option<String>> {
        let pool = self.pool.clone();
        let thread_id = thread_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT session_name FROM threads WHERE id = ?1",
                    params![thread_id],
                    |row| row.get::<_, Option<String>>(0),
                )
                .optional()
                .map(|name| name.flatten())
                .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Name this session, so another session can address it.
    ///
    /// A name must address exactly one session, so a name that is already taken is
    /// refused. Two sessions under one name would make every message to it ambiguous.
    pub async fn set_thread_session_name(&self, thread_id: &str, name: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let thread_id = thread_id.to_string();
        let name = name.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let taken: Option<String> = conn
                    .query_row(
                        "SELECT id FROM threads WHERE session_name = ?1 AND id <> ?2",
                        params![name, thread_id],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if taken.is_some() {
                    return Err(PhoenixError::Invalid(format!(
                        "the session name `{name}` is already taken"
                    )));
                }
                let changed = conn
                    .execute(
                        "UPDATE threads SET session_name = ?2, updated_at = datetime('now')
                         WHERE id = ?1",
                        params![thread_id, name],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Fork a session.
    ///
    /// The fork is a new session that carries the conversation up to a point. The
    /// original keeps its own history: a fork is a branch, not a move, so the session it
    /// came from can still be resumed unchanged.
    ///
    /// `at_message_id` cuts the history at one message. `None` copies the whole
    /// conversation.
    pub async fn fork_thread(
        &self,
        source: &str,
        new_id: &str,
        name: Option<&str>,
        at_message_id: Option<&str>,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let source = source.to_string();
        let new_id = new_id.to_string();
        let name = name.map(str::to_string);
        let at_message_id = at_message_id.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let origin: Option<(Option<String>, Option<String>, Option<String>, String)> = conn
                    .query_row(
                        "SELECT title, workspace, mode, created_at FROM threads WHERE id = ?1",
                        params![source],
                        |row| {
                            Ok((
                                row.get(0)?,
                                row.get(1)?,
                                row.get(2)?,
                                row.get(3)?,
                            ))
                        },
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let Some((title, workspace, mode, _created)) = origin else {
                    return Ok(false);
                };
                let fork_title = match &title {
                    Some(title) => Some(format!("{title} (fork)")),
                    None => Some("(fork)".to_string()),
                };
                conn.execute(
                    "INSERT INTO threads(id, title, workspace, created_at, updated_at, mode,
                                         session_name, forked_from, forked_at_message_id)
                     VALUES (?1, ?2, ?3, datetime('now'), datetime('now'), ?4, ?5, ?6, ?7)",
                    params![
                        new_id,
                        fork_title,
                        workspace,
                        mode.unwrap_or_else(|| "default".to_string()),
                        name,
                        source,
                        at_message_id,
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                // The history is copied up to the cut, in order, with fresh message ids so
                // the fork's transcript is its own and not a second view of the original.
                let messages = {
                    let mut stmt = conn
                        .prepare(
                            "SELECT id, role, parts, tool_calls, tool_call_id, name, created_at, run_id
                             FROM messages
                             WHERE thread_id = ?1
                               AND (?2 IS NULL OR rowid <= (SELECT rowid FROM messages WHERE id = ?2))
                             ORDER BY rowid ASC",
                        )
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    let rows = stmt
                        .query_map(params![source, at_message_id], |row| {
                            Ok((
                                row.get::<_, String>(0)?,
                                row.get::<_, String>(1)?,
                                row.get::<_, String>(2)?,
                                row.get::<_, Option<String>>(3)?,
                                row.get::<_, Option<String>>(4)?,
                                row.get::<_, Option<String>>(5)?,
                                row.get::<_, String>(6)?,
                                row.get::<_, Option<String>>(7)?,
                            ))
                        })
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    rows.collect::<std::result::Result<Vec<_>, _>>()
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?
                };
                for (index, message) in messages.into_iter().enumerate() {
                    conn.execute(
                        "INSERT INTO messages(id, thread_id, role, parts, tool_calls, tool_call_id,
                                              name, created_at, run_id)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                        params![
                            format!("{new_id}-m{index}"),
                            new_id,
                            message.1,
                            message.2,
                            message.3,
                            message.4,
                            message.5,
                            message.6,
                            message.7,
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                }
                Ok(true)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}
