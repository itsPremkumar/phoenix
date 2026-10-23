//! Owner-scoped transcript search backed by SurrealDB FULLTEXT/BM25.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage::search::{
    DEMOTED_SOURCES, DISCOVER_MAX_RESULTS, DISCOVER_SCAN_LIMIT, HIDDEN_SOURCES, READ_MAX_CONTENT,
};
use phoenix_storage::{
    SearchHit, SearchMode, SearchQuery, SearchResults, SessionSearchRepository, SessionSummary,
};
use serde::Deserialize;
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, RecordIdKey, SurrealValue, Value};

use crate::{SurrealCoreStore, SurrealEngine};

#[derive(Debug, Deserialize, SurrealValue)]
struct SearchRow {
    record_id: String,
    thread_id: RecordId,
    role: String,
    parts: String,
    created_at: Datetime,
    score: Option<f64>,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct MessageCountRow {
    count: i64,
}

#[derive(Clone)]
pub struct SurrealSessionSearchRepository {
    engine: SurrealEngine,
    core: SurrealCoreStore,
    owner_id: String,
}

impl SurrealSessionSearchRepository {
    pub fn new(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self {
            core: SurrealCoreStore::new(engine.clone()),
            engine,
            owner_id: owner_id.into(),
        }
    }

    fn storage_error(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    async fn thread_summary(&self, thread_id: &str) -> Result<Option<SessionSummary>> {
        let Some(thread) = self
            .core
            .get_thread_for_owner(thread_id, &self.owner_id)
            .await
            .map_err(Self::storage_error)?
        else {
            return Ok(None);
        };
        let thread_record = RecordId::new("thread", thread_id);
        let count: Vec<MessageCountRow> = self.engine.query_with(
            "SELECT count() AS count FROM message WHERE owner_id = $owner AND thread_id = $thread GROUP ALL;",
            vec![("owner", Value::from_t(self.owner_id.clone())), ("thread", Value::from_t(thread_record.clone()))],
        ).await.map_err(Self::storage_error)?;
        let latest: Vec<SearchRow> = self.engine.query_with(
            "SELECT record_id, thread_id, role, parts, created_at, 0.0 AS score FROM message WHERE owner_id = $owner AND thread_id = $thread ORDER BY created_at DESC LIMIT 1;",
            vec![("owner", Value::from_t(self.owner_id.clone())), ("thread", Value::from_t(thread_record))],
        ).await.map_err(Self::storage_error)?;
        let last_message_at = latest
            .first()
            .map(|message| message.created_at.to_string())
            .unwrap_or_else(|| thread.updated_at.to_string());
        let workspace = thread.workspace.clone();
        let demoted = workspace
            .as_deref()
            .is_some_and(|value| DEMOTED_SOURCES.contains(&value));
        Ok(Some(SessionSummary {
            thread_id: thread_id.to_string(),
            title: thread.title,
            workspace,
            message_count: count
                .first()
                .map(|row| row.count.max(0) as u64)
                .unwrap_or_default(),
            last_message_at,
            demoted,
        }))
    }

    async fn summaries(&self, hits: &[SearchHit]) -> Result<Vec<SessionSummary>> {
        let mut summaries = Vec::new();
        for hit in hits {
            if let Some(summary) = self.thread_summary(&hit.thread_id).await? {
                if !summaries
                    .iter()
                    .any(|existing: &SessionSummary| existing.thread_id == summary.thread_id)
                {
                    summaries.push(summary);
                }
            }
        }
        Ok(summaries)
    }

    async fn search_rows(
        &self,
        statement: &str,
        params: Vec<(&'static str, Value)>,
    ) -> Result<Vec<SearchRow>> {
        self.engine
            .query_with(statement, params)
            .await
            .map_err(Self::storage_error)
    }

    async fn browse(&self, request: &SearchQuery) -> Result<SearchResults> {
        let limit = request.limit.unwrap_or(50).clamp(1, 500);
        let threads = self
            .core
            .list_threads(&self.owner_id, limit.saturating_mul(3))
            .await
            .map_err(Self::storage_error)?;
        let mut sessions = Vec::new();
        for thread in threads {
            let hidden = thread
                .workspace
                .as_deref()
                .is_some_and(|value| HIDDEN_SOURCES.contains(&value));
            let demoted = thread
                .workspace
                .as_deref()
                .is_some_and(|value| DEMOTED_SOURCES.contains(&value));
            if hidden || (demoted && !request.include_demoted) {
                continue;
            }
            if let Some(summary) = self.thread_summary(&thread.record_id).await? {
                sessions.push(summary);
            }
            if sessions.len() >= limit {
                break;
            }
        }
        Ok(SearchResults {
            hits: Vec::new(),
            sessions,
            strategy: "browse".into(),
            scanned: 0,
        })
    }
}

#[async_trait]
impl SessionSearchRepository for SurrealSessionSearchRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn SessionSearchRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id))
    }

    async fn search_sessions(&self, request: &SearchQuery) -> Result<SearchResults> {
        let owner = Value::from_t(self.owner_id.clone());
        match request.mode() {
            SearchMode::Discovery => {
                let query = request.query.as_deref().unwrap_or_default().trim();
                if query.is_empty() {
                    return Ok(empty("fulltext_bm25"));
                }
                let limit = request
                    .limit
                    .unwrap_or(DISCOVER_MAX_RESULTS)
                    .min(DISCOVER_MAX_RESULTS);
                let statement = "SELECT record_id, thread_id, role, parts, created_at, search::score(0) AS score FROM message \
                    WHERE owner_id = $owner AND role IN ['user','assistant','system'] \
                    AND thread_id IN (SELECT VALUE id FROM thread WHERE owner_id = $owner) \
                    AND search_text @0@ $query \
                    AND ($after = '' OR created_at >= <datetime>$after) \
                    AND ($before = '' OR created_at <= <datetime>$before) \
                    ORDER BY score DESC LIMIT $scan;";
                let rows = self
                    .search_rows(
                        statement,
                        vec![
                            ("owner", owner),
                            ("query", Value::from_t(query.to_string())),
                            (
                                "after",
                                Value::from_t(request.after.clone().unwrap_or_default()),
                            ),
                            (
                                "before",
                                Value::from_t(request.before.clone().unwrap_or_default()),
                            ),
                            ("scan", Value::from_t(DISCOVER_SCAN_LIMIT as i64)),
                        ],
                    )
                    .await?;
                let scanned = rows.len();
                let mut seen = std::collections::HashSet::new();
                let mut hits = Vec::new();
                for row in rows {
                    let thread_id = record_key(row.thread_id.key);
                    if !seen.insert(thread_id.clone()) {
                        continue;
                    }
                    let Some(summary) = self.thread_summary(&thread_id).await? else {
                        continue;
                    };
                    if HIDDEN_SOURCES.contains(&summary.workspace.as_deref().unwrap_or_default()) {
                        continue;
                    }
                    if summary.demoted && !request.include_demoted {
                        continue;
                    }
                    let (content, truncated) = truncate(&row.parts);
                    hits.push(SearchHit {
                        message_id: row.record_id,
                        thread_id,
                        role: row.role,
                        content,
                        created_at: row.created_at.to_string(),
                        score: row.score.unwrap_or_default(),
                        truncated,
                    });
                    if hits.len() >= limit {
                        break;
                    }
                }
                let sessions = self.summaries(&hits).await?;
                Ok(SearchResults {
                    hits,
                    sessions,
                    strategy: "fulltext_bm25".into(),
                    scanned,
                })
            }
            SearchMode::Scroll => {
                let Some(thread_id) = request.session_id.as_deref() else {
                    return Ok(empty("scroll"));
                };
                let Some(anchor) = request.around_message_id.as_deref() else {
                    return self
                        .search_sessions(&SearchQuery {
                            session_id: request.session_id.clone(),
                            limit: request.limit,
                            after: request.after.clone(),
                            before: request.before.clone(),
                            ..Default::default()
                        })
                        .await;
                };
                if self
                    .core
                    .get_thread_for_owner(thread_id, &self.owner_id)
                    .await
                    .map_err(Self::storage_error)?
                    .is_none()
                {
                    return Ok(empty("scroll"));
                }
                let messages = self
                    .core
                    .list_messages_for_owner(thread_id, &self.owner_id, 100_000)
                    .await
                    .map_err(Self::storage_error)?;
                let Some(index) = messages
                    .iter()
                    .position(|message| message.record_id == anchor)
                else {
                    return Ok(empty("scroll"));
                };
                let window = request.limit.unwrap_or(10).clamp(1, 100);
                let start = index.saturating_sub(window);
                let end = (index + window + 1).min(messages.len());
                let hits = messages[start..end]
                    .iter()
                    .map(|message| {
                        let (content, truncated) = truncate(&message.parts);
                        SearchHit {
                            message_id: message.record_id.clone(),
                            thread_id: thread_id.to_string(),
                            role: message.role.clone(),
                            content,
                            created_at: message.created_at.to_string(),
                            score: 0.0,
                            truncated,
                        }
                    })
                    .collect::<Vec<_>>();
                let sessions = self.summaries(&hits).await?;
                Ok(SearchResults {
                    scanned: hits.len(),
                    hits,
                    sessions,
                    strategy: "scroll".into(),
                })
            }
            SearchMode::Read => {
                let Some(thread_id) = request.session_id.as_deref() else {
                    return self.browse(request).await;
                };
                if self
                    .core
                    .get_thread_for_owner(thread_id, &self.owner_id)
                    .await
                    .map_err(Self::storage_error)?
                    .is_none()
                {
                    return Ok(empty("read"));
                }
                let limit = request.limit.unwrap_or(200).clamp(1, 1_000);
                let statement = "SELECT record_id, thread_id, role, parts, created_at, 0.0 AS score FROM message \
                    WHERE owner_id = $owner AND thread_id = $thread \
                    AND ($after = '' OR created_at >= <datetime>$after) \
                    AND ($before = '' OR created_at <= <datetime>$before) \
                    ORDER BY created_at ASC LIMIT $limit;";
                let rows = self
                    .search_rows(
                        statement,
                        vec![
                            ("owner", owner),
                            ("thread", Value::from_t(RecordId::new("thread", thread_id))),
                            (
                                "after",
                                Value::from_t(request.after.clone().unwrap_or_default()),
                            ),
                            (
                                "before",
                                Value::from_t(request.before.clone().unwrap_or_default()),
                            ),
                            ("limit", Value::from_t(limit as i64)),
                        ],
                    )
                    .await?;
                let scanned = rows.len();
                let hits = rows.into_iter().map(search_hit).collect::<Vec<_>>();
                let sessions = self.summaries(&hits).await?;
                Ok(SearchResults {
                    hits,
                    sessions,
                    strategy: "read".into(),
                    scanned,
                })
            }
            SearchMode::Browse => self.browse(request).await,
        }
    }
}

fn search_hit(row: SearchRow) -> SearchHit {
    let (content, truncated) = truncate(&row.parts);
    SearchHit {
        message_id: row.record_id,
        thread_id: record_key(row.thread_id.key),
        role: row.role,
        content,
        created_at: row.created_at.to_string(),
        score: row.score.unwrap_or_default(),
        truncated,
    }
}

fn truncate(text: &str) -> (String, bool) {
    if text.chars().count() <= READ_MAX_CONTENT {
        return (text.to_string(), false);
    }
    (text.chars().take(READ_MAX_CONTENT).collect(), true)
}

fn empty(strategy: &str) -> SearchResults {
    SearchResults {
        strategy: strategy.into(),
        ..Default::default()
    }
}

fn record_key(key: RecordIdKey) -> String {
    match key {
        RecordIdKey::String(value) => value,
        RecordIdKey::Uuid(value) => value.to_string(),
        RecordIdKey::Number(value) => value.to_string(),
        other => serde_json::to_string(&other).unwrap_or_default(),
    }
}
