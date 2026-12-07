use crate::assistants::{AssistantCompatRow, CompatRunRow, CompatThreadRow};
use crate::{
    AssistantRepository, BotRepository, ConversationRepository, MessageRow, RunRepository,
};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, RunId, ThreadId};
use serde::{Deserialize, Serialize};
use std::str::FromStr;
use std::sync::Arc;
use surrealdb::types::SurrealValue;

use crate::{engine::value, SurrealEngine};

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct AssistantRecord {
    record_id: String,
    owner_id: String,
    id: String,
    bot_id: String,
    name: String,
    model: String,
    instructions: String,
    state: String,
    created_at: String,
    deleted_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct CompatThreadRecord {
    record_id: String,
    owner_id: String,
    compat_id: String,
    thread_id: String,
    assistant_id: Option<String>,
    created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct CompatRunRecord {
    record_id: String,
    owner_id: String,
    compat_id: String,
    run_id: String,
    thread_id: Option<String>,
    assistant_id: Option<String>,
    created_at: String,
}

#[derive(Clone)]
pub struct SurrealAssistantRepository {
    engine: SurrealEngine,
    owner_id: String,
    bots: Arc<dyn BotRepository>,
    conversations: Arc<dyn ConversationRepository>,
    runs: Arc<dyn RunRepository>,
}

impl SurrealAssistantRepository {
    pub fn new(
        engine: SurrealEngine,
        owner_id: impl Into<String>,
        bots: Arc<dyn BotRepository>,
        conversations: Arc<dyn ConversationRepository>,
        runs: Arc<dyn RunRepository>,
    ) -> Self {
        Self {
            engine,
            owner_id: owner_id.into(),
            bots,
            conversations,
            runs,
        }
    }

    fn storage_error(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    fn assistant_row(row: AssistantRecord) -> AssistantCompatRow {
        AssistantCompatRow {
            id: row.id,
            bot_id: row.bot_id,
            name: row.name,
            model: row.model,
            instructions: row.instructions,
            state: row.state,
            created_at: row.created_at,
        }
    }

    fn thread_row(row: CompatThreadRecord) -> CompatThreadRow {
        CompatThreadRow {
            compat_id: row.compat_id,
            thread_id: row.thread_id,
            assistant_id: row.assistant_id,
            created_at: row.created_at,
        }
    }

    fn run_row(row: CompatRunRecord) -> CompatRunRow {
        CompatRunRow {
            compat_id: row.compat_id,
            run_id: row.run_id,
            thread_id: row.thread_id,
            assistant_id: row.assistant_id,
            created_at: row.created_at,
        }
    }

    async fn insert_thread_mapping(&self, row: &CompatThreadRow) -> Result<()> {
        let record = CompatThreadRecord {
            record_id: row.compat_id.clone(),
            owner_id: self.owner_id.clone(),
            compat_id: row.compat_id.clone(),
            thread_id: row.thread_id.clone(),
            assistant_id: row.assistant_id.clone(),
            created_at: row.created_at.clone(),
        };
        self.engine
            .query_with::<CompatThreadRecord>(
                "CREATE type::record('assistant_thread', $record_id) CONTENT $record RETURN AFTER;",
                vec![
                    ("record_id", value(record.record_id.clone())),
                    ("record", value(record)),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(())
    }
}

#[async_trait]
impl AssistantRepository for SurrealAssistantRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn AssistantRepository> {
        Arc::new(Self::new(
            self.engine.clone(),
            owner_id,
            self.bots.scoped_to(owner_id),
            self.conversations.scoped_to(owner_id),
            self.runs.scoped_to(owner_id),
        ))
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
            .bots
            .create_bot(crate::BotSpec {
                name: &bot_name,
                display_name: Some(display),
                role: "general",
                soul: instructions.filter(|s| !s.trim().is_empty()),
                model,
                department: None,
                capabilities: &[],
                toolsets: &[],
                skills: &[],
                budget: None,
                max_concurrency: 2,
                metadata: None,
                actor: "openai-compat",
            })
            .await?;
        let id = format!("asst_{}", uuid::Uuid::new_v4().simple());
        let row = AssistantCompatRow {
            id: id.clone(),
            bot_id: bot.id,
            name: display.to_string(),
            model: model.unwrap_or("").trim().to_string(),
            instructions: instructions.unwrap_or("").trim().to_string(),
            state: "active".into(),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        let record = AssistantRecord {
            record_id: id.clone(),
            owner_id: self.owner_id.clone(),
            id,
            bot_id: row.bot_id.clone(),
            name: row.name.clone(),
            model: row.model.clone(),
            instructions: row.instructions.clone(),
            state: row.state.clone(),
            created_at: row.created_at.clone(),
            deleted_at: None,
        };
        self.engine
            .query_with::<AssistantRecord>(
                "CREATE type::record('assistant_compat', $record_id) CONTENT $record RETURN AFTER;",
                vec![
                    ("record_id", value(record.record_id.clone())),
                    ("record", value(record)),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(row)
    }

    async fn list_assistants(&self, limit: usize) -> Result<Vec<AssistantCompatRow>> {
        let rows: Vec<AssistantRecord> = self.engine.query_with(
            "SELECT * FROM assistant_compat WHERE owner_id = $owner AND state = 'active' ORDER BY created_at DESC, record_id DESC LIMIT $limit;",
            vec![("owner", value(self.owner_id.clone())), ("limit", value(limit.max(1) as i64))],
        ).await.map_err(Self::storage_error)?;
        Ok(rows.into_iter().map(Self::assistant_row).collect())
    }

    async fn get_assistant(&self, compat_id: &str) -> Result<Option<AssistantCompatRow>> {
        let rows: Vec<AssistantRecord> = self.engine.query_with(
            "SELECT * FROM assistant_compat WHERE owner_id = $owner AND id = $id AND state = 'active' LIMIT 1;",
            vec![("owner", value(self.owner_id.clone())), ("id", value(compat_id.trim().to_string()))],
        ).await.map_err(Self::storage_error)?;
        Ok(rows.into_iter().next().map(Self::assistant_row))
    }

    async fn delete_assistant(&self, compat_id: &str) -> Result<bool> {
        let rows: Vec<AssistantRecord> = self.engine.query_with(
            "UPDATE assistant_compat SET state = 'deleted', deleted_at = string::from(time::now()) WHERE owner_id = $owner AND id = $id AND state = 'active' RETURN AFTER;",
            vec![("owner", value(self.owner_id.clone())), ("id", value(compat_id.trim().to_string()))],
        ).await.map_err(Self::storage_error)?;
        Ok(!rows.is_empty())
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
                            id: id.to_string(),
                        })?,
                )
            }
            None => None,
        };
        let thread_id = ThreadId::new();
        self.conversations
            .create_thread(thread_id, Some("compat thread"), None)
            .await?;
        if let Some(assistant) = assistant.as_ref() {
            self.conversations
                .set_thread_bot(thread_id, &assistant.bot_id)
                .await?;
        }
        let row = CompatThreadRow {
            compat_id: format!("thread_{}", uuid::Uuid::new_v4().simple()),
            thread_id: thread_id.to_string(),
            assistant_id: assistant_id.map(str::to_string),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        self.insert_thread_mapping(&row).await?;
        Ok(row)
    }

    async fn get_compat_thread(&self, compat_id: &str) -> Result<Option<CompatThreadRow>> {
        let rows: Vec<CompatThreadRecord> = self.engine.query_with(
            "SELECT * FROM assistant_thread WHERE owner_id = $owner AND compat_id = $id LIMIT 1;",
            vec![("owner", value(self.owner_id.clone())), ("id", value(compat_id.trim().to_string()))],
        ).await.map_err(Self::storage_error)?;
        let Some(row) = rows.into_iter().next() else {
            return Ok(None);
        };
        let id = row
            .thread_id
            .parse::<ThreadId>()
            .map_err(|_| PhoenixError::Invalid("the mapped thread id is invalid".into()))?;
        if self.conversations.get_thread(id).await?.is_none() {
            return Ok(None);
        }
        Ok(Some(Self::thread_row(row)))
    }

    async fn list_compat_threads(&self, limit: usize) -> Result<Vec<CompatThreadRow>> {
        let rows: Vec<CompatThreadRecord> = self.engine.query_with(
            "SELECT * FROM assistant_thread WHERE owner_id = $owner ORDER BY created_at DESC, record_id DESC LIMIT $limit;",
            vec![("owner", value(self.owner_id.clone())), ("limit", value(limit.max(1) as i64))],
        ).await.map_err(Self::storage_error)?;
        Ok(rows.into_iter().map(Self::thread_row).collect())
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
        if self.conversations.get_thread(native).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: thread_id.into(),
            });
        }
        let id = format!("msg_{}", uuid::Uuid::new_v4().simple());
        let created_at = chrono::Utc::now().to_rfc3339();
        let message = MessageRow {
            id: id.clone(),
            thread_id: thread_id.trim().to_string(),
            role: role.into(),
            parts: crate::assistants::text_parts(text).unwrap_or_else(|| "[]".into()),
            tool_calls: None,
            tool_call_id: None,
            name: None,
            created_at: created_at.clone(),
            run_id: None,
        };
        self.conversations.insert_message(&message).await?;
        Ok((id, created_at))
    }

    async fn list_compat_messages(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> Result<Vec<(String, String, String, String)>> {
        let native = ThreadId::from_str(thread_id.trim())
            .map_err(|_| PhoenixError::Invalid("the thread id is not a thread".into()))?;
        if self.conversations.get_thread(native).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: thread_id.into(),
            });
        }
        let rows = self
            .conversations
            .list_recent_messages(native, limit.max(1))
            .await?;
        Ok(rows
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
                    id: id.to_string(),
                });
            }
        }
        let thread_id = ThreadId::from_str(thread_id.trim())
            .map_err(|_| PhoenixError::Invalid("the thread id is not a thread".into()))?;
        if self.conversations.get_thread(thread_id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: thread_id.to_string(),
            });
        }
        let run_id = RunId::new();
        self.runs
            .create_run_with_parent(run_id, thread_id, input.trim(), None)
            .await?;
        let row = CompatRunRow {
            compat_id: format!("run_{}", uuid::Uuid::new_v4().simple()),
            run_id: run_id.to_string(),
            thread_id: Some(thread_id.to_string()),
            assistant_id: assistant_id
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        let record = CompatRunRecord {
            record_id: row.compat_id.clone(),
            owner_id: self.owner_id.clone(),
            compat_id: row.compat_id.clone(),
            run_id: row.run_id.clone(),
            thread_id: row.thread_id.clone(),
            assistant_id: row.assistant_id.clone(),
            created_at: row.created_at.clone(),
        };
        self.engine
            .query_with::<CompatRunRecord>(
                "CREATE type::record('assistant_run', $record_id) CONTENT $record RETURN AFTER;",
                vec![
                    ("record_id", value(record.record_id.clone())),
                    ("record", value(record)),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(row)
    }

    async fn list_compat_runs(&self, thread_id: &str, limit: usize) -> Result<Vec<CompatRunRow>> {
        let rows: Vec<CompatRunRecord> = self.engine.query_with(
            "SELECT * FROM assistant_run WHERE owner_id = $owner AND thread_id = $thread ORDER BY created_at DESC, record_id DESC LIMIT $limit;",
            vec![("owner", value(self.owner_id.clone())), ("thread", value(thread_id.trim().to_string())), ("limit", value(limit.max(1) as i64))],
        ).await.map_err(Self::storage_error)?;
        Ok(rows.into_iter().map(Self::run_row).collect())
    }

    async fn compat_run_state(&self, compat_id: &str) -> Result<Option<(CompatRunRow, String)>> {
        let rows: Vec<CompatRunRecord> = self
            .engine
            .query_with(
                "SELECT * FROM assistant_run WHERE owner_id = $owner AND compat_id = $id LIMIT 1;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("id", value(compat_id.trim().to_string())),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        let Some(row) = rows.into_iter().next() else {
            return Ok(None);
        };
        let run_id = RunId::from_str(&row.run_id)
            .map_err(|_| PhoenixError::Invalid("the mapped run id is invalid".into()))?;
        let Some(run) = self.runs.get_run(run_id).await? else {
            return Ok(None);
        };
        Ok(Some((Self::run_row(row), run.state)))
    }
}
