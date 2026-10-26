//! Persistence contract for the OpenAI-compatible assistant API.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, RunId, ThreadId};
use rusqlite::{params, OptionalExtension, Row};
use std::str::FromStr;
use std::sync::Arc;

use crate::assistants::{AssistantCompatRow, CompatRunRow, CompatThreadRow};
use crate::{BotRepository, ConversationRepository, MessageRow, RunRepository, Store};

#[async_trait]
pub trait AssistantRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn AssistantRepository>;
    async fn create_assistant(
        &self,
        model: Option<&str>,
        name: Option<&str>,
        instructions: Option<&str>,
    ) -> Result<AssistantCompatRow>;
    async fn list_assistants(&self, limit: usize) -> Result<Vec<AssistantCompatRow>>;
    async fn get_assistant(&self, compat_id: &str) -> Result<Option<AssistantCompatRow>>;
    async fn delete_assistant(&self, compat_id: &str) -> Result<bool>;
    async fn open_compat_thread(&self, assistant_id: Option<&str>) -> Result<CompatThreadRow>;
    async fn get_compat_thread(&self, compat_id: &str) -> Result<Option<CompatThreadRow>>;
    async fn list_compat_threads(&self, limit: usize) -> Result<Vec<CompatThreadRow>>;
    async fn add_compat_message(
        &self,
        thread_id: &str,
        role: &str,
        text: &str,
    ) -> Result<(String, String)>;
    async fn list_compat_messages(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> Result<Vec<(String, String, String, String)>>;
    async fn open_compat_run(
        &self,
        thread_id: &str,
        assistant_id: Option<&str>,
        input: &str,
    ) -> Result<CompatRunRow>;
    async fn list_compat_runs(&self, thread_id: &str, limit: usize) -> Result<Vec<CompatRunRow>>;
    async fn compat_run_state(&self, compat_id: &str) -> Result<Option<(CompatRunRow, String)>>;
}

#[derive(Clone)]
struct ScopedStoreAssistantRepository {
    store: Store,
    owner_id: String,
}

impl ScopedStoreAssistantRepository {
    fn bots(&self) -> Arc<dyn BotRepository> {
        <Store as BotRepository>::scoped_to(&self.store, &self.owner_id)
    }

    fn conversations(&self) -> Arc<dyn ConversationRepository> {
        <Store as ConversationRepository>::scoped_to(&self.store, &self.owner_id)
    }

    fn runs(&self) -> Arc<dyn RunRepository> {
        <Store as RunRepository>::scoped_to(&self.store, &self.owner_id)
    }

    async fn db<T, F>(&self, f: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut rusqlite::Connection) -> Result<T> + Send + 'static,
    {
        let pool = self.store.pool.clone();
        tokio::task::spawn_blocking(move || pool.with_conn(f))
            .await
            .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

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

    fn thread_row(row: &Row<'_>) -> rusqlite::Result<CompatThreadRow> {
        Ok(CompatThreadRow {
            compat_id: row.get(0)?,
            thread_id: row.get(1)?,
            assistant_id: row.get(2)?,
            created_at: row.get(3)?,
        })
    }

    fn run_row(row: &Row<'_>) -> rusqlite::Result<CompatRunRow> {
        Ok(CompatRunRow {
            compat_id: row.get(0)?,
            run_id: row.get(1)?,
            thread_id: row.get(2)?,
            assistant_id: row.get(3)?,
            created_at: row.get(4)?,
        })
    }
}

#[async_trait]
impl AssistantRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn AssistantRepository> {
        Arc::new(ScopedStoreAssistantRepository {
            store: self.clone(),
            owner_id: owner_id.to_owned(),
        })
    }
    async fn create_assistant(
        &self,
        model: Option<&str>,
        name: Option<&str>,
        instructions: Option<&str>,
    ) -> Result<AssistantCompatRow> {
        <Store as AssistantRepository>::scoped_to(self, "local-user")
            .create_assistant(model, name, instructions)
            .await
    }
    async fn list_assistants(&self, limit: usize) -> Result<Vec<AssistantCompatRow>> {
        <Store as AssistantRepository>::scoped_to(self, "local-user")
            .list_assistants(limit)
            .await
    }
    async fn get_assistant(&self, compat_id: &str) -> Result<Option<AssistantCompatRow>> {
        <Store as AssistantRepository>::scoped_to(self, "local-user")
            .get_assistant(compat_id)
            .await
    }
    async fn delete_assistant(&self, compat_id: &str) -> Result<bool> {
        <Store as AssistantRepository>::scoped_to(self, "local-user")
            .delete_assistant(compat_id)
            .await
    }
    async fn open_compat_thread(&self, assistant_id: Option<&str>) -> Result<CompatThreadRow> {
        <Store as AssistantRepository>::scoped_to(self, "local-user")
            .open_compat_thread(assistant_id)
            .await
    }
    async fn get_compat_thread(&self, compat_id: &str) -> Result<Option<CompatThreadRow>> {
        <Store as AssistantRepository>::scoped_to(self, "local-user")
            .get_compat_thread(compat_id)
            .await
    }
    async fn list_compat_threads(&self, limit: usize) -> Result<Vec<CompatThreadRow>> {
        <Store as AssistantRepository>::scoped_to(self, "local-user")
            .list_compat_threads(limit)
            .await
    }
    async fn add_compat_message(
        &self,
        thread_id: &str,
        role: &str,
        text: &str,
    ) -> Result<(String, String)> {
        <Store as AssistantRepository>::scoped_to(self, "local-user")
            .add_compat_message(thread_id, role, text)
            .await
    }
    async fn list_compat_messages(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> Result<Vec<(String, String, String, String)>> {
        <Store as AssistantRepository>::scoped_to(self, "local-user")
            .list_compat_messages(thread_id, limit)
            .await
    }
    async fn open_compat_run(
        &self,
        thread_id: &str,
        assistant_id: Option<&str>,
        input: &str,
    ) -> Result<CompatRunRow> {
        <Store as AssistantRepository>::scoped_to(self, "local-user")
            .open_compat_run(thread_id, assistant_id, input)
            .await
    }
    async fn list_compat_runs(&self, thread_id: &str, limit: usize) -> Result<Vec<CompatRunRow>> {
        <Store as AssistantRepository>::scoped_to(self, "local-user")
            .list_compat_runs(thread_id, limit)
            .await
    }
    async fn compat_run_state(&self, compat_id: &str) -> Result<Option<(CompatRunRow, String)>> {
        <Store as AssistantRepository>::scoped_to(self, "local-user")
            .compat_run_state(compat_id)
            .await
    }
}

#[async_trait]
impl AssistantRepository for ScopedStoreAssistantRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn AssistantRepository> {
        Arc::new(Self {
            store: self.store.clone(),
            owner_id: owner_id.to_owned(),
        })
    }
    async fn create_assistant(
        &self,
        model: Option<&str>,
        name: Option<&str>,
        instructions: Option<&str>,
    ) -> Result<AssistantCompatRow> {
        let display = name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("assistant");
        let bot_name = format!("assistant-{}", uuid::Uuid::new_v4().simple());
        let bot = self
            .bots()
            .create_bot(
                &bot_name,
                Some(display),
                "general",
                instructions.filter(|s| !s.trim().is_empty()),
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
        let row = AssistantCompatRow {
            id: format!("asst_{}", uuid::Uuid::new_v4().simple()),
            bot_id: bot.id,
            name: display.to_owned(),
            model: model.unwrap_or("").trim().to_owned(),
            instructions: instructions.unwrap_or("").trim().to_owned(),
            state: "active".into(),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        let stored = row.clone();
        let owner = self.owner_id.clone();
        self.db(move |conn| {
            conn.execute("INSERT INTO assistants_compat (id, bot_id, name, model, instructions, state, created_at, owner_id) VALUES (?1, ?2, ?3, ?4, ?5, 'active', ?6, ?7)",
                params![stored.id, stored.bot_id, stored.name, stored.model, stored.instructions, stored.created_at, owner])
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
            Ok(())
        }).await?;
        Ok(row)
    }
    async fn list_assistants(&self, limit: usize) -> Result<Vec<AssistantCompatRow>> {
        self.db({ let owner = self.owner_id.clone(); move |conn| {
            let mut stmt = conn.prepare("SELECT id, bot_id, name, model, instructions, state, created_at FROM assistants_compat WHERE owner_id = ?1 AND state = 'active' ORDER BY created_at DESC LIMIT ?2")
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
            let rows = stmt.query_map(params![owner, limit.max(1) as i64], Self::assistant_row).map_err(|e| PhoenixError::Storage(e.to_string()))?;
            rows.collect::<std::result::Result<Vec<_>, _>>().map_err(|e| PhoenixError::Storage(e.to_string()))
        }}).await
    }
    async fn get_assistant(&self, compat_id: &str) -> Result<Option<AssistantCompatRow>> {
        let id = compat_id.trim().to_owned();
        self.db({ let owner = self.owner_id.clone(); move |conn| {
            conn.query_row("SELECT id, bot_id, name, model, instructions, state, created_at FROM assistants_compat WHERE owner_id = ?1 AND id = ?2 AND state = 'active'", params![owner, id], Self::assistant_row)
                .optional().map_err(|e| PhoenixError::Storage(e.to_string()))
        }}).await
    }
    async fn delete_assistant(&self, compat_id: &str) -> Result<bool> {
        let id = compat_id.trim().to_owned();
        self.db({ let owner = self.owner_id.clone(); move |conn| {
            conn.execute("UPDATE assistants_compat SET state = 'deleted', deleted_at = datetime('now') WHERE owner_id = ?1 AND id = ?2 AND state = 'active'", params![owner, id])
                .map(|n| n > 0).map_err(|e| PhoenixError::Storage(e.to_string()))
        }}).await
    }
    async fn open_compat_thread(&self, assistant_id: Option<&str>) -> Result<CompatThreadRow> {
        let assistant_id = assistant_id.map(str::trim).filter(|s| !s.is_empty());
        let assistant = match assistant_id {
            Some(id) => {
                Some(
                    self.get_assistant(id)
                        .await?
                        .ok_or_else(|| PhoenixError::NotFound {
                            entity: "assistant",
                            id: id.into(),
                        })?,
                )
            }
            None => None,
        };
        let thread_id = ThreadId::new();
        self.conversations()
            .create_thread(thread_id, Some("compat thread"), None)
            .await?;
        if let Some(assistant) = assistant.as_ref() {
            self.conversations()
                .set_thread_bot(thread_id, &assistant.bot_id)
                .await?;
        }
        let row = CompatThreadRow {
            compat_id: format!("thread_{}", uuid::Uuid::new_v4().simple()),
            thread_id: thread_id.to_string(),
            assistant_id: assistant_id.map(str::to_owned),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        let stored = row.clone();
        let owner = self.owner_id.clone();
        self.db(move |conn| {
            conn.execute("INSERT INTO threads_compat (compat_id, thread_id, assistant_id, created_at, owner_id) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![stored.compat_id, stored.thread_id, stored.assistant_id, stored.created_at, owner])
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
            Ok(())
        }).await?;
        Ok(row)
    }
    async fn get_compat_thread(&self, compat_id: &str) -> Result<Option<CompatThreadRow>> {
        let id = compat_id.trim().to_owned();
        let row = self.db({ let owner = self.owner_id.clone(); move |conn| {
            conn.query_row("SELECT compat_id, thread_id, assistant_id, created_at FROM threads_compat WHERE owner_id = ?1 AND compat_id = ?2", params![owner, id], Self::thread_row)
                .optional().map_err(|e| PhoenixError::Storage(e.to_string()))
        }}).await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let native = ThreadId::from_str(&row.thread_id)
            .map_err(|_| PhoenixError::Invalid("the mapped thread id is invalid".into()))?;
        if self.conversations().get_thread(native).await?.is_none() {
            return Ok(None);
        }
        Ok(Some(row))
    }
    async fn list_compat_threads(&self, limit: usize) -> Result<Vec<CompatThreadRow>> {
        self.db({ let owner = self.owner_id.clone(); move |conn| {
            let mut stmt = conn.prepare("SELECT compat_id, thread_id, assistant_id, created_at FROM threads_compat WHERE owner_id = ?1 ORDER BY created_at DESC LIMIT ?2")
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
            let rows = stmt.query_map(params![owner, limit.max(1) as i64], Self::thread_row).map_err(|e| PhoenixError::Storage(e.to_string()))?;
            rows.collect::<std::result::Result<Vec<_>, _>>().map_err(|e| PhoenixError::Storage(e.to_string()))
        }}).await
    }
    async fn add_compat_message(
        &self,
        thread_id: &str,
        role: &str,
        text: &str,
    ) -> Result<(String, String)> {
        let role = match role.trim().to_lowercase().as_str() {
            "" | "user" => "user",
            "assistant" => "assistant",
            "system" => "system",
            other => {
                return Err(PhoenixError::Invalid(format!(
                    "a compat message is user, assistant or system, not `{other}`"
                )));
            }
        };
        let native = ThreadId::from_str(thread_id.trim())
            .map_err(|_| PhoenixError::Invalid("the thread id is not a thread".into()))?;
        if self.conversations().get_thread(native).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: thread_id.into(),
            });
        }
        let id = format!("msg_{}", uuid::Uuid::new_v4().simple());
        let created = chrono::Utc::now().to_rfc3339();
        self.conversations()
            .insert_message(&MessageRow {
                id: id.clone(),
                thread_id: thread_id.trim().to_string(),
                role: role.into(),
                parts: crate::assistants::text_parts(text).unwrap_or_else(|| "[]".into()),
                tool_calls: None,
                tool_call_id: None,
                name: None,
                created_at: created.clone(),
                run_id: None,
            })
            .await?;
        Ok((id, created))
    }
    async fn list_compat_messages(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> Result<Vec<(String, String, String, String)>> {
        let native = ThreadId::from_str(thread_id.trim())
            .map_err(|_| PhoenixError::Invalid("the thread id is not a thread".into()))?;
        if self.conversations().get_thread(native).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: thread_id.into(),
            });
        }
        Ok(self
            .conversations()
            .list_recent_messages(native, limit.max(1))
            .await?
            .into_iter()
            .map(|m| (m.id, m.role, m.parts, m.created_at))
            .collect())
    }
    async fn open_compat_run(
        &self,
        thread_id: &str,
        assistant_id: Option<&str>,
        input: &str,
    ) -> Result<CompatRunRow> {
        if let Some(id) = assistant_id.map(str::trim).filter(|s| !s.is_empty()) {
            if self.get_assistant(id).await?.is_none() {
                return Err(PhoenixError::NotFound {
                    entity: "assistant",
                    id: id.into(),
                });
            }
        }
        let thread_id = ThreadId::from_str(thread_id.trim())
            .map_err(|_| PhoenixError::Invalid("the thread id is not a thread".into()))?;
        if self.conversations().get_thread(thread_id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: thread_id.to_string(),
            });
        }
        let run_id = RunId::new();
        self.runs()
            .create_run_with_parent(run_id, thread_id, input.trim(), None)
            .await?;
        let row = CompatRunRow {
            compat_id: format!("run_{}", uuid::Uuid::new_v4().simple()),
            run_id: run_id.to_string(),
            thread_id: Some(thread_id.to_string()),
            assistant_id: assistant_id
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        let stored = row.clone();
        let owner = self.owner_id.clone();
        self.db(move |conn| {
            conn.execute("INSERT INTO runs_compat (compat_id, run_id, thread_id, assistant_id, created_at, owner_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![stored.compat_id, stored.run_id, stored.thread_id, stored.assistant_id, stored.created_at, owner])
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
            Ok(())
        }).await?;
        Ok(row)
    }
    async fn list_compat_runs(&self, thread_id: &str, limit: usize) -> Result<Vec<CompatRunRow>> {
        let thread_id = thread_id.trim().to_owned();
        self.db({ let owner = self.owner_id.clone(); move |conn| {
            let mut stmt = conn.prepare("SELECT compat_id, run_id, thread_id, assistant_id, created_at FROM runs_compat WHERE owner_id = ?1 AND thread_id = ?2 ORDER BY created_at DESC LIMIT ?3")
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
            let rows = stmt.query_map(params![owner, thread_id, limit.max(1) as i64], Self::run_row).map_err(|e| PhoenixError::Storage(e.to_string()))?;
            rows.collect::<std::result::Result<Vec<_>, _>>().map_err(|e| PhoenixError::Storage(e.to_string()))
        }}).await
    }
    async fn compat_run_state(&self, compat_id: &str) -> Result<Option<(CompatRunRow, String)>> {
        let id = compat_id.trim().to_owned();
        let row = self.db({ let owner = self.owner_id.clone(); move |conn| {
            conn.query_row("SELECT compat_id, run_id, thread_id, assistant_id, created_at FROM runs_compat WHERE owner_id = ?1 AND compat_id = ?2", params![owner, id], Self::run_row)
                .optional().map_err(|e| PhoenixError::Storage(e.to_string()))
        }}).await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let run_id = RunId::from_str(&row.run_id)
            .map_err(|_| PhoenixError::Invalid("the mapped run id is invalid".into()))?;
        let Some(run) = self.runs().get_run(run_id).await? else {
            return Ok(None);
        };
        Ok(Some((row, run.state)))
    }
}
