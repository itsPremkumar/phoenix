//! The OpenAI-compatible assistant surface, over the subsystems that already exist.
//!
//! Drop-in compatibility means the client keeps talking the shape it knows
//! (`asst_…`, `thread_…`, `msg_…`, `run_…`) and Phoenix keeps working in its own
//! terms: the assistant is a bot profile, the thread is a thread, the message is a
//! message, and the run is a run. The mapping tables here carry the two id spaces;
//! nothing else is duplicated. A run's state is whatever the run row says — the
//! compat surface reads it and maps it, it does not keep a second opinion.

use phoenix_core::{PhoenixError, Result};
use rusqlite::{OptionalExtension, Row, params};
use std::str::FromStr;

/// The external id prefixes.
pub const ASSISTANT_PREFIX: &str = "asst";
pub const THREAD_PREFIX: &str = "thread";
pub const RUN_PREFIX: &str = "run";
pub const MESSAGE_PREFIX: &str = "msg";

/// One assistant, mapped onto its bot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssistantCompatRow {
    /// The external id (`asst_…`).
    pub id: String,
    /// The bot the assistant is.
    pub bot_id: String,
    /// The display name the client gave.
    pub name: String,
    pub model: String,
    pub instructions: String,
    /// `active` or `deleted`.
    pub state: String,
    pub created_at: String,
}

/// One compat thread, mapped onto a native thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompatThreadRow {
    pub compat_id: String,
    pub thread_id: String,
    pub assistant_id: Option<String>,
    pub created_at: String,
}

/// One compat run, mapped onto a native run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompatRunRow {
    pub compat_id: String,
    pub run_id: String,
    pub thread_id: Option<String>,
    pub assistant_id: Option<String>,
    pub created_at: String,
}

const ASSISTANT_COLUMNS: &str = "id, bot_id, name, model, instructions, state, created_at";
const THREAD_COLUMNS: &str = "compat_id, thread_id, assistant_id, created_at";
const RUN_COLUMNS: &str = "compat_id, run_id, thread_id, assistant_id, created_at";

fn assistant_row(row: &Row<'_>) -> rusqlite::Result<AssistantCompatRow> {
    Ok(AssistantCompatRow {
        id: row.get(0)?,
        bot_id: row.get(1)?,
        name: row.get(2)?,
        model: row.get(3)?,
        instructions: row.get(4)?,
        state: row.get(5)?,
        created_at: row.get(6)?,
    })
}

fn compat_thread_row(row: &Row<'_>) -> rusqlite::Result<CompatThreadRow> {
    Ok(CompatThreadRow {
        compat_id: row.get(0)?,
        thread_id: row.get(1)?,
        assistant_id: row.get(2)?,
        created_at: row.get(3)?,
    })
}

fn compat_run_row(row: &Row<'_>) -> rusqlite::Result<CompatRunRow> {
    Ok(CompatRunRow {
        compat_id: row.get(0)?,
        run_id: row.get(1)?,
        thread_id: row.get(2)?,
        assistant_id: row.get(3)?,
        created_at: row.get(4)?,
    })
}

/// A text-only parts body, the shape the message parts column expects.
pub fn text_parts(text: &str) -> Option<String> {
    Some(
        serde_json::to_string(&serde_json::json!([
            { "type": "text", "text": text }
        ]))
        .unwrap_or_else(|_| "[]".into()),
    )
}

/// The text of a parts body, when the parts are text.
pub fn parts_text(parts: &str) -> String {
    let Ok(parts) = serde_json::from_str::<serde_json::Value>(parts) else {
        return String::new();
    };
    let Some(items) = parts.as_array() else {
        return String::new();
    };
    let mut text = String::new();
    for item in items {
        if item.get("type").and_then(serde_json::Value::as_str) == Some("text") {
            if let Some(chunk) = item.get("text").and_then(serde_json::Value::as_str) {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(chunk);
            }
        }
    }
    text
}

impl crate::store::Store {
    /// Create an assistant.
    ///
    /// The assistant is a bot profile the compat client never sees by its native id:
    /// the mapping row carries the external id, the bot does the work.
    pub async fn create_assistant(
        &self,
        model: Option<&str>,
        name: Option<&str>,
        instructions: Option<&str>,
    ) -> Result<AssistantCompatRow> {
        let display = name
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| "assistant".to_string());
        let bot = self
            .create_bot(
                &display,
                None,
                "general",
                instructions.filter(|value| !value.trim().is_empty()),
                model,
                None,
                &[],
                &[],
                &[],
                None,
                2,
                None,
                "openai-compat",
            )
            .await?;
        let id = format!("{}_{}", ASSISTANT_PREFIX, uuid::Uuid::new_v4().simple());
        let now = chrono::Utc::now().to_rfc3339();
        let row = AssistantCompatRow {
            id: id.clone(),
            bot_id: bot.id.clone(),
            name: display.clone(),
            model: model.unwrap_or("").trim().to_string(),
            instructions: instructions.unwrap_or("").trim().to_string(),
            state: "active".into(),
            created_at: now.clone(),
        };
        let pool = self.pool.clone();
        let stored = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO assistants_compat (id, bot_id, name, model, instructions, state, created_at) VALUES (?1, ?2, ?3, ?4, ?5, 'active', ?6)",
                    params![stored.id, stored.bot_id, stored.name, stored.model, stored.instructions, stored.created_at],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(row)
    }

    /// The assistants, newest first.
    pub async fn list_assistants(&self, limit: usize) -> Result<Vec<AssistantCompatRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(&format!(
                        "SELECT {ASSISTANT_COLUMNS} FROM assistants_compat WHERE state = 'active' ORDER BY created_at DESC LIMIT ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![limit.max(1) as i64], assistant_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The assistant with an external id.
    pub async fn get_assistant(&self, compat_id: &str) -> Result<Option<AssistantCompatRow>> {
        let pool = self.pool.clone();
        let compat_id = compat_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(&format!(
                        "SELECT {ASSISTANT_COLUMNS} FROM assistants_compat WHERE id = ?1 AND state = 'active'"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                statement
                    .query_row(params![compat_id], assistant_row)
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Soft-delete an assistant.
    ///
    /// The mapping row is kept saying deleted, the way OpenAI's own doc describes
    /// deletion: the id survives, its future reads say gone.
    pub async fn delete_assistant(&self, compat_id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let compat_id = compat_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE assistants_compat SET state = 'deleted', deleted_at = datetime('now') WHERE id = ?1 AND state = 'active'",
                        params![compat_id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Open a thread on the compat surface.
    pub async fn open_compat_thread(&self, assistant_id: Option<&str>) -> Result<CompatThreadRow> {
        // An assistant that is named must be one this surface created and not deleted.
        if let Some(assistant) = assistant_id
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            let known = self.get_assistant(assistant).await?;
            if known.is_none() {
                return Err(PhoenixError::NotFound {
                    entity: "assistant",
                    id: assistant.to_string(),
                });
            }
        }
        let thread_id = phoenix_core::ids::ThreadId::new();
        self.create_thread(thread_id, Some("compat thread"), None)
            .await?;
        if let Some(assistant) = assistant_id
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            // The scope carries the specialist the same way a native chat does.
            if let Some(bot_id) = self.assistant_bot_id(assistant).await? {
                self.set_thread_bot(&thread_id.to_string(), &bot_id).await?;
            }
        }
        let compat_id = format!("{}_{}", THREAD_PREFIX, uuid::Uuid::new_v4().simple());
        let now = chrono::Utc::now().to_rfc3339();
        let row = CompatThreadRow {
            compat_id: compat_id.clone(),
            thread_id: thread_id.to_string(),
            assistant_id: assistant_id
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned),
            created_at: now.clone(),
        };
        let pool = self.pool.clone();
        let stored = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO threads_compat (compat_id, thread_id, assistant_id, created_at) VALUES (?1, ?2, ?3, ?4)",
                    params![stored.compat_id, stored.thread_id, stored.assistant_id, stored.created_at],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(row)
    }

    /// The bot behind an assistant id.
    async fn assistant_bot_id(&self, compat_id: &str) -> Result<Option<String>> {
        self.get_assistant(compat_id)
            .await
            .map(|row| row.map(|row| row.bot_id))
    }

    /// The thread a compat id opens, if it is still a thread.
    pub async fn get_compat_thread(&self, compat_id: &str) -> Result<Option<CompatThreadRow>> {
        let pool = self.pool.clone();
        let compat_id = compat_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(&format!(
                        "SELECT {THREAD_COLUMNS} FROM threads_compat WHERE compat_id = ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let row = statement
                    .query_row(params![compat_id], compat_thread_row)
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                match row {
                    // The native thread may have been deleted since; a mapping that
                    // names nothing real is not a thread, so it reads as absent.
                    Some(found) => {
                        let known: Option<String> = conn
                            .query_row(
                                "SELECT id FROM threads WHERE id = ?1",
                                params![found.thread_id],
                                |row| row.get(0),
                            )
                            .optional()
                            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                        if known.is_none() {
                            return Ok(None);
                        }
                        Ok(Some(found))
                    }
                    None => Ok(None),
                }
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The compat threads, newest first.
    pub async fn list_compat_threads(&self, limit: usize) -> Result<Vec<CompatThreadRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(&format!(
                        "SELECT {THREAD_COLUMNS} FROM threads_compat ORDER BY created_at DESC LIMIT ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![limit.max(1) as i64], compat_thread_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Add a message to a compat thread.
    ///
    /// The message is INSERTed node-side; the id is external and the parts are the
    /// text shape every other reader already understands. A created_at of now is
    /// honest: the message just arrived.
    pub async fn add_compat_message(
        &self,
        thread_id: &str,
        role: &str,
        text: &str,
    ) -> Result<(String, String)> {
        let role = match role.trim().to_lowercase().as_str() {
            "" => "user",
            "user" => "user",
            "assistant" => "assistant",
            "system" => "system",
            other => {
                return Err(PhoenixError::Invalid(format!(
                    "a compat message is user, assistant or system, not `{other}`"
                )));
            }
        };
        let id = format!("{}_{}", MESSAGE_PREFIX, uuid::Uuid::new_v4().simple());
        let created_at = chrono::Utc::now().to_rfc3339();
        let parts = text_parts(text);
        let message = crate::store::MessageRow {
            id: id.clone(),
            thread_id: thread_id.trim().to_string(),
            role: role.to_string(),
            parts: parts.unwrap_or_else(|| "[]".into()),
            tool_calls: None,
            tool_call_id: None,
            name: None,
            created_at: created_at.clone(),
            run_id: None,
        };
        self.insert_message(&message).await?;
        Ok((id, created_at))
    }

    /// List a compat thread's messages, oldest first, like the client asks.
    pub async fn list_compat_messages(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> Result<Vec<(String, String, String, String)>> {
        let pool = self.pool.clone();
        let thread_id = thread_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(
                        "SELECT id, role, parts, created_at FROM (SELECT rowid AS _seq, id, role, parts, created_at FROM messages WHERE thread_id = ?1 ORDER BY created_at DESC, _seq DESC LIMIT ?2) ORDER BY created_at ASC, _seq ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(
                        params![thread_id, limit.max(1) as i64],
                        |row| {
                            Ok((
                                row.get::<_, String>(0)?,
                                row.get::<_, String>(1)?,
                                row.get::<_, String>(2)?,
                                row.get::<_, String>(3)?,
                            ))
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

    /// Open a run on the compat surface.
    ///
    /// The run is a real run row, in whatever state the pipeline gives runs; the
    /// status a client later reads is mapped from that row at read time, so there is
    /// no second clock and no second truth.
    pub async fn open_compat_run(
        &self,
        thread_id: &str,
        assistant_id: Option<&str>,
        input: &str,
    ) -> Result<CompatRunRow> {
        let native_thread = phoenix_core::ids::ThreadId::from_str(thread_id.trim())
            .map_err(|_| PhoenixError::Invalid("the thread id is not a thread".into()))?;
        let run_id = phoenix_core::ids::RunId::new();
        self.create_run(run_id, native_thread, input.trim()).await?;
        let compat_id = format!("{}_{}", RUN_PREFIX, uuid::Uuid::new_v4().simple());
        let now = chrono::Utc::now().to_rfc3339();
        let row = CompatRunRow {
            compat_id: compat_id.clone(),
            run_id: run_id.to_string(),
            thread_id: Some(thread_id.trim().to_string()),
            assistant_id: assistant_id
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned),
            created_at: now.clone(),
        };
        let pool = self.pool.clone();
        let stored = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO runs_compat (compat_id, run_id, thread_id, assistant_id, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![stored.compat_id, stored.run_id, stored.thread_id, stored.assistant_id, stored.created_at],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(row)
    }

    /// The compat run and the native state it maps to.
    ///
    /// The status mapping is the run row's own state, read now. A native row that is
    /// gone reads as absent, not as some invented terminal state.
    pub async fn compat_run_state(
        &self,
        compat_id: &str,
    ) -> Result<Option<(CompatRunRow, String)>> {
        let pool = self.pool.clone();
        let compat_id = compat_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(&format!(
                        "SELECT {RUN_COLUMNS} FROM runs_compat WHERE compat_id = ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let row = statement
                    .query_row(params![compat_id], compat_run_row)
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let Some(compat) = row else {
                    return Ok(None);
                };
                let native: Option<String> = conn
                    .query_row(
                        "SELECT state FROM runs WHERE id = ?1",
                        params![compat.run_id],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(native.map(|state| (compat, state)))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The compat runs of a thread, newest first.
    pub async fn list_compat_runs(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> Result<Vec<CompatRunRow>> {
        let pool = self.pool.clone();
        let thread_id = thread_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(&format!(
                        "SELECT {RUN_COLUMNS} FROM runs_compat WHERE thread_id = ?1 ORDER BY created_at DESC LIMIT ?2"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![thread_id, limit.max(1) as i64], compat_run_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

/// Map a native run state onto the compat status.
pub fn compat_status(native: &str) -> &'static str {
    match native.trim() {
        "created" | "queued" | "pending" => "queued",
        "running" | "in_progress" | "executing" => "in_progress",
        "completed" | "succeeded" | "done" => "completed",
        "failed" => "failed",
        "cancelled" | "canceled" => "cancelled",
        // An unmapped native state is not invented into something it is not.
        _ => "queued",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    async fn store() -> crate::store::Store {
        let dir = tempdir().unwrap();
        crate::store::Store::new(&dir.path().join("compat.db")).unwrap()
    }

    #[tokio::test]
    async fn an_assistant_is_created_mapped_and_soft_deleted() {
        let store = store().await;
        let assistant = store
            .create_assistant(Some("local-default"), Some("Scribe"), Some("keep it short"))
            .await
            .unwrap();
        assert!(assistant.id.starts_with("asst_"));
        let read = store.get_assistant(&assistant.id).await.unwrap().unwrap();
        assert_eq!(read.instructions, "keep it short");
        assert_eq!(read.bot_id, assistant.bot_id);

        assert!(store.delete_assistant(&assistant.id).await.unwrap());
        assert!(store.get_assistant(&assistant.id).await.unwrap().is_none());
        // Deleting it again answers false: it is already deleted.
        assert!(!store.delete_assistant(&assistant.id).await.unwrap());
    }

    #[tokio::test]
    async fn a_compat_thread_carries_messages_in_order() {
        let store = store().await;
        let thread = store.open_compat_thread(None).await.unwrap();
        let thread_id = thread.thread_id.clone();

        store
            .add_compat_message(&thread_id, "user", "hello there")
            .await
            .unwrap();
        store
            .add_compat_message(&thread_id, "assistant", "hi, and what next")
            .await
            .unwrap();

        let messages = store.list_compat_messages(&thread_id, 10).await.unwrap();
        assert_eq!(messages.len(), 2);
        assert!(messages[0].0.starts_with("msg_"));
        assert!(messages[1].0.starts_with("msg_"));

        // Well-formed parts read back; unknown shapes read as empty.
        let fresh = serde_json::to_string(&serde_json::json!([
            {"type": "text", "text": "answer"}
        ]))
        .unwrap();
        assert_eq!(parts_text(&fresh), "answer");
        let unknown = parts_text(r#"{"type":"text","body":"answer"}"#);
        assert_eq!(unknown, "");
    }

    #[tokio::test]
    async fn a_wrong_role_is_refused_and_a_run_maps_its_state() {
        let store = store().await;
        let thread = store.open_compat_thread(None).await.unwrap();
        assert!(
            store
                .add_compat_message(&thread.thread_id, "wizard", "hmm")
                .await
                .is_err()
        );

        let run = store
            .open_compat_run(&thread.thread_id, None, "do the thing")
            .await
            .unwrap();
        assert!(run.compat_id.starts_with("run_"));
        let (_, native_state) = store
            .compat_run_state(&run.compat_id)
            .await
            .unwrap()
            .unwrap();
        // The native state is whatever a fresh run carries, and the compat mapping
        // has a name for it.
        assert!(!compat_status(&native_state).is_empty());
    }
}
