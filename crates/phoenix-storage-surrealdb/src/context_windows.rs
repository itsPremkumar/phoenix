//! Durable context-window archives and full-text lookup on SurrealDB.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use phoenix_core::{PhoenixError, Result};
use phoenix_storage::{
    ContextWindowHit, ContextWindowMessageRow, ContextWindowRepository, ContextWindowRow,
};
use serde::{Deserialize, Serialize};
use surrealdb::types::{Datetime, RecordId, RecordIdKey, SurrealValue};

use crate::engine::{SurrealEngine, value};

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct WindowRecord {
    id: RecordId,
    record_id: String,
    thread_id: RecordId,
    run_id: Option<String>,
    seq: i64,
    reason: String,
    message_count: i64,
    truncated: bool,
    original_message_count: i64,
    thread_message_count: i64,
    bytes: i64,
    tokens: i64,
    prompt: String,
    summary: String,
    first_message_id: String,
    last_message_id: String,
    created_at: Datetime,
}
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct WindowMessageRecord {
    id: RecordId,
    record_id: String,
    window_id: RecordId,
    window_seq: i64,
    thread_id: RecordId,
    position: i64,
    message_id: String,
    role: String,
    name: Option<String>,
    content: String,
    bytes: i64,
    created_at: Datetime,
}
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct CountRecord {
    count: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct HitRecord {
    window_id: RecordId,
    window_seq: i64,
    message_id: String,
    role: String,
    position: i64,
    content: String,
    bytes: i64,
}

#[derive(Clone)]
pub struct SurrealContextWindowRepository {
    engine: SurrealEngine,
}
impl SurrealContextWindowRepository {
    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }
    fn id(table: &str, key: &str) -> RecordId {
        RecordId::new(table, key)
    }
    fn key(key: &RecordIdKey) -> String {
        match key {
            RecordIdKey::String(v) => v.clone(),
            RecordIdKey::Uuid(v) => v.to_string(),
            RecordIdKey::Number(v) => v.to_string(),
            _ => serde_json::to_string(key).unwrap_or_default(),
        }
    }
    fn dt(s: &str) -> std::result::Result<Datetime, PhoenixError> {
        s.parse().map_err(|e| {
            PhoenixError::Storage(format!("invalid context archive timestamp {s:?}: {e}"))
        })
    }
    fn ts(d: Datetime) -> String {
        DateTime::<Utc>::from(d).to_rfc3339()
    }
    fn window(r: WindowRecord) -> ContextWindowRow {
        ContextWindowRow {
            id: r.record_id,
            thread_id: Self::key(&r.thread_id.key),
            run_id: r.run_id,
            seq: r.seq,
            reason: r.reason,
            message_count: r.message_count,
            truncated: r.truncated,
            original_message_count: r.original_message_count,
            thread_message_count: r.thread_message_count,
            bytes: r.bytes,
            tokens: r.tokens,
            prompt: r.prompt,
            summary: r.summary,
            first_message_id: r.first_message_id,
            last_message_id: r.last_message_id,
            created_at: Self::ts(r.created_at),
        }
    }
    fn message(r: WindowMessageRecord) -> ContextWindowMessageRow {
        ContextWindowMessageRow {
            id: r.record_id,
            window_id: Self::key(&r.window_id.key),
            window_seq: r.window_seq,
            thread_id: Self::key(&r.thread_id.key),
            position: r.position,
            message_id: r.message_id,
            role: r.role,
            name: r.name,
            content: r.content,
            bytes: r.bytes,
            created_at: Self::ts(r.created_at),
        }
    }
    fn storage(e: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(e.to_string())
    }
}

#[async_trait]
impl ContextWindowRepository for SurrealContextWindowRepository {
    async fn next_context_window_seq(&self, thread_id: &str) -> Result<i64> {
        let rows = self
            .engine
            .query_with::<WindowRecord>(
                "SELECT * FROM context_window WHERE thread_id = $thread ORDER BY seq DESC LIMIT 1",
                vec![("thread", value(Self::id("thread", thread_id)))],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.first().map_or(1, |r| r.seq + 1))
    }
    async fn count_thread_messages(&self, thread_id: &str) -> Result<i64> {
        let rows = self
            .engine
            .query_with::<CountRecord>(
                "SELECT count() AS count FROM message WHERE thread_id = $thread GROUP ALL",
                vec![("thread", value(Self::id("thread", thread_id)))],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.first().map_or(0, |r| r.count))
    }
    async fn insert_context_window(
        &self,
        window: &ContextWindowRow,
        messages: &[ContextWindowMessageRow],
    ) -> Result<()> {
        let window = WindowRecord {
            id: Self::id("context_window", &window.id),
            record_id: window.id.clone(),
            thread_id: Self::id("thread", &window.thread_id),
            run_id: window.run_id.clone(),
            seq: window.seq,
            reason: window.reason.clone(),
            message_count: window.message_count,
            truncated: window.truncated,
            original_message_count: window.original_message_count,
            thread_message_count: window.thread_message_count,
            bytes: window.bytes,
            tokens: window.tokens,
            prompt: window.prompt.clone(),
            summary: window.summary.clone(),
            first_message_id: window.first_message_id.clone(),
            last_message_id: window.last_message_id.clone(),
            created_at: Self::dt(&window.created_at)?,
        };
        let records = messages
            .iter()
            .map(|m| {
                Ok(WindowMessageRecord {
                    id: Self::id("context_window_message", &m.id),
                    record_id: m.id.clone(),
                    window_id: Self::id("context_window", &m.window_id),
                    window_seq: m.window_seq,
                    thread_id: Self::id("thread", &m.thread_id),
                    position: m.position,
                    message_id: m.message_id.clone(),
                    role: m.role.clone(),
                    name: m.name.clone(),
                    content: m.content.clone(),
                    bytes: m.bytes,
                    created_at: Self::dt(&m.created_at)?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let engine = self.engine.clone();
        engine
            .transaction(move |tx| {
                Box::pin(async move {
                    tx.query("UPSERT $id CONTENT $row")
                        .bind(("id", value(window.id.clone())))
                        .bind(("row", value(window)))
                        .await
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    for row in records {
                        tx.query("UPSERT $id CONTENT $row")
                            .bind(("id", value(row.id.clone())))
                            .bind(("row", value(row)))
                            .await
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    }
                    Ok(())
                })
            })
            .await
            .map_err(Self::storage)
    }
    async fn list_context_windows(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> Result<Vec<ContextWindowRow>> {
        Ok(self.engine.query_with::<WindowRecord>("SELECT * FROM context_window WHERE thread_id = $thread ORDER BY seq DESC LIMIT $limit", vec![("thread", value(Self::id("thread", thread_id))), ("limit", value(limit as i64))]).await.map_err(Self::storage)?.into_iter().map(Self::window).collect())
    }
    async fn get_context_window(&self, id: &str) -> Result<Option<ContextWindowRow>> {
        let row: Option<WindowRecord> = self
            .engine
            .db()
            .select(Self::id("context_window", id))
            .await
            .map_err(Self::storage)?;
        Ok(row.map(Self::window))
    }
    async fn get_context_window_at(
        &self,
        thread_id: &str,
        seq: i64,
    ) -> Result<Option<ContextWindowRow>> {
        let rows = self
            .engine
            .query_with::<WindowRecord>(
                "SELECT * FROM context_window WHERE thread_id = $thread AND seq = $seq LIMIT 1",
                vec![
                    ("thread", value(Self::id("thread", thread_id))),
                    ("seq", value(seq)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().next().map(Self::window))
    }
    async fn list_context_window_messages(
        &self,
        window_id: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<ContextWindowMessageRow>> {
        Ok(self.engine.query_with::<WindowMessageRecord>("SELECT * FROM context_window_message WHERE window_id = $window ORDER BY position LIMIT $limit START $offset", vec![("window", value(Self::id("context_window", window_id))), ("limit", value(limit as i64)), ("offset", value(offset as i64))]).await.map_err(Self::storage)?.into_iter().map(Self::message).collect())
    }
    async fn count_context_window_messages(&self, window_id: &str) -> Result<i64> {
        let rows = self.engine.query_with::<CountRecord>("SELECT count() AS count FROM context_window_message WHERE window_id = $window GROUP ALL", vec![("window", value(Self::id("context_window", window_id)))]).await.map_err(Self::storage)?;
        Ok(rows.first().map_or(0, |r| r.count))
    }
    async fn search_context_window_messages(
        &self,
        thread_id: Option<&str>,
        query: &str,
        limit: usize,
    ) -> Result<(Vec<ContextWindowHit>, &'static str)> {
        let query = query.trim();
        if query.is_empty() {
            return Ok((Vec::new(), "empty"));
        }
        let thread = thread_id
            .map(|id| value(Self::id("thread", id)))
            .unwrap_or(surrealdb::types::Value::None);
        let params = vec![
            ("thread", thread),
            ("q", value(query.to_owned())),
            ("limit", value(limit as i64)),
        ];
        let rows = self.engine.query_with::<HitRecord>("SELECT window_id, window_seq, message_id, role, position, content, bytes FROM context_window_message WHERE ($thread = NONE OR thread_id = $thread) AND search_text @0@ $q ORDER BY window_seq DESC, position ASC LIMIT $limit", params.clone()).await.map_err(Self::storage)?;
        let strategy = if rows.is_empty() { "scan" } else { "fulltext" };
        let rows = if rows.is_empty() {
            self.engine.query_with::<HitRecord>("SELECT window_id, window_seq, message_id, role, position, content, bytes FROM context_window_message WHERE ($thread = NONE OR thread_id = $thread) AND string::contains(content, $q) ORDER BY window_seq DESC, position ASC LIMIT $limit", params).await.map_err(Self::storage)?
        } else {
            rows
        };
        Ok((
            rows.into_iter()
                .map(|r| ContextWindowHit {
                    window_id: Self::key(&r.window_id.key),
                    window_seq: r.window_seq,
                    message_id: r.message_id,
                    role: r.role,
                    position: r.position,
                    content: r.content,
                    bytes: r.bytes,
                })
                .collect(),
            strategy,
        ))
    }
    async fn prune_context_windows(&self, thread_id: &str, keep: usize) -> Result<usize> {
        let thread = Self::id("thread", thread_id);
        let windows = self
            .engine
            .query_with::<WindowRecord>(
                "SELECT * FROM context_window WHERE thread_id = $thread ORDER BY seq DESC",
                vec![("thread", value(thread.clone()))],
            )
            .await
            .map_err(Self::storage)?;
        let old = windows.into_iter().skip(keep).collect::<Vec<_>>();
        if old.is_empty() {
            return Ok(0);
        }
        let ids = old.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        let engine = self.engine.clone();
        engine
            .transaction(move |tx| {
                Box::pin(async move {
                    tx.query("DELETE context_window_message WHERE window_id IN $ids")
                        .bind(("ids", value(ids.clone())))
                        .await
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    tx.query("DELETE context_window WHERE id IN $ids")
                        .bind(("ids", value(ids)))
                        .await
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?
                        .check()
                        .map_err(|error| crate::SurrealError::Query(error.to_string()))?;
                    Ok(old.len())
                })
            })
            .await
            .map_err(Self::storage)
    }
}
