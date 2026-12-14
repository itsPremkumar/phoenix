use crate::search::{
    DEMOTED_SOURCES, DISCOVER_MAX_RESULTS, DISCOVER_SCAN_LIMIT, HIDDEN_SOURCES, READ_MAX_CONTENT,
};
use crate::{
    SearchHit, SearchMode, SearchQuery, SearchResults, SessionSearchRepository, SessionSummary,
};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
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

/// The thread columns a summary needs. The row is keyed by the record id, the
/// same key the hits carry.
#[derive(Debug, Deserialize, SurrealValue)]
struct ThreadSummaryRow {
    id: RecordId,
    title: Option<String>,
    workspace: Option<String>,
    updated_at: Datetime,
}

/// One grouped message row: the message count and the newest message time for
/// the thread, both aggregated by the datastore.
#[derive(Debug, Deserialize, SurrealValue)]
struct ThreadMessageStatsRow {
    thread_id: RecordId,
    count: i64,
    latest: Option<Datetime>,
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
        let thread_ids = [thread_id.to_string()];
        Ok(self.thread_summaries(&thread_ids).await?.into_iter().next())
    }

    /// Summaries for a page of thread ids, in first-seen order, costing one
    /// statement per table for the whole page instead of one set per thread:
    /// the thread rows, then one grouped message statement carrying both the
    /// message count and the latest message timestamp (`time::max` is the
    /// aggregate form of the old `ORDER BY created_at DESC LIMIT 1`).
    ///
    /// A thread that does not exist for this owner is skipped, exactly like
    /// the per-thread lookup this replaces.
    async fn thread_summaries(&self, thread_ids: &[String]) -> Result<Vec<SessionSummary>> {
        let mut unique: Vec<String> = Vec::new();
        let mut seen = HashSet::new();
        for thread_id in thread_ids {
            if seen.insert(thread_id.as_str()) {
                unique.push(thread_id.clone());
            }
        }
        if unique.is_empty() {
            return Ok(Vec::new());
        }
        let records: Vec<RecordId> = unique
            .iter()
            .map(|thread_id| RecordId::new("thread", thread_id.as_str()))
            .collect();
        let threads: Vec<ThreadSummaryRow> = self
            .engine
            .query_with(
                "SELECT id, title, workspace, updated_at FROM thread WHERE owner_id = $owner AND id IN $ids;",
                vec![
                    ("owner", Value::from_t(self.owner_id.clone())),
                    ("ids", Value::from_t(records.clone())),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        let stats: Vec<ThreadMessageStatsRow> = self
            .engine
            .query_with(
                "SELECT thread_id, count() AS count, time::max(created_at) AS latest FROM message WHERE owner_id = $owner AND thread_id IN $ids GROUP BY thread_id;",
                vec![
                    ("owner", Value::from_t(self.owner_id.clone())),
                    ("ids", Value::from_t(records)),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        let mut threads: HashMap<String, ThreadSummaryRow> = threads
            .into_iter()
            .map(|thread| (record_key(thread.id.key.clone()), thread))
            .collect();
        let mut stats: HashMap<String, ThreadMessageStatsRow> = stats
            .into_iter()
            .map(|row| (record_key(row.thread_id.key.clone()), row))
            .collect();
        Ok(unique
            .into_iter()
            .filter_map(|thread_id| {
                let thread = threads.remove(&thread_id)?;
                let stats = stats.remove(&thread_id);
                let workspace = thread.workspace;
                let demoted = workspace
                    .as_deref()
                    .is_some_and(|value| DEMOTED_SOURCES.contains(&value));
                let message_count = stats.as_ref().map_or(0, |stats| {
                    u64::try_from(stats.count.max(0)).unwrap_or_default()
                });
                let last_message_at = stats.and_then(|stats| stats.latest).map_or_else(
                    || thread.updated_at.to_string(),
                    |latest| latest.to_string(),
                );
                Some(SessionSummary {
                    thread_id,
                    title: thread.title,
                    workspace,
                    message_count,
                    last_message_at,
                    demoted,
                })
            })
            .collect())
    }

    async fn summaries(&self, hits: &[SearchHit]) -> Result<Vec<SessionSummary>> {
        let thread_ids: Vec<String> = hits.iter().map(|hit| hit.thread_id.clone()).collect();
        self.thread_summaries(&thread_ids).await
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
    crate::repositories::common::record_key_from_key_ref(&key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MessageRecord, ThreadRecord};
    use phoenix_core::ThreadId;

    const OWNER: &str = "owner-a";

    fn thread_record(id: &ThreadId, updated_at: Datetime) -> ThreadRecord {
        ThreadRecord {
            id: RecordId::new("thread", id.to_string()),
            record_id: id.to_string(),
            owner_id: OWNER.to_string(),
            title: Some(format!("thread {id}")),
            workspace: Some("workspace".to_string()),
            mode: "default".to_string(),
            session_name: None,
            forked_from: None,
            forked_at_message_id: None,
            created_at: updated_at,
            updated_at,
            history_seq: 0,
        }
    }

    fn message_record(thread: &ThreadId, index: usize, created_at: Datetime) -> MessageRecord {
        let record_id = format!("{thread}-m{index}");
        MessageRecord {
            id: RecordId::new("message", record_id.clone()),
            record_id,
            owner_id: OWNER.to_string(),
            thread_id: RecordId::new("thread", thread.to_string()),
            run_id: None,
            role: "user".to_string(),
            parts: format!("{{\"text\":\"message {index}\"}}"),
            name: None,
            tool_call_id: None,
            tool_calls: None,
            created_at,
        }
    }

    fn hit(thread: &ThreadId) -> SearchHit {
        SearchHit {
            message_id: format!("{thread}-hit"),
            thread_id: thread.to_string(),
            role: "user".to_string(),
            content: "hit".to_string(),
            created_at: Datetime::now().to_string(),
            score: 1.0,
            truncated: false,
        }
    }

    /// A page of hits must cost a constant number of statements: one for the
    /// thread rows and one grouped statement for the message counts and the
    /// latest message timestamp, no matter how many hits the page holds. The
    /// old per-hit summary issued ~3 statements per hit (~600 for this page).
    #[tokio::test]
    async fn a_page_of_hits_costs_a_constant_number_of_queries() {
        const PAGE: usize = 200;
        let engine = SurrealEngine::open_isolated().await.unwrap();
        // Pre-existing schema gap, unrelated to this task: 0004's thread DDL
        // group is a deferred data-backfill group ((4, 1) in
        // `DATA_BACKFILL_GROUPS`), so a boot-only store never defines the
        // thread fields and a fresh database cannot store a thread. The
        // fixture restores the 0004 definitions (the same workaround as the
        // E1/E2 tests).
        engine
            .execute_with(
                "DEFINE FIELD IF NOT EXISTS record_id ON TABLE thread TYPE string;
                 DEFINE FIELD IF NOT EXISTS title ON TABLE thread TYPE option<string>;
                 DEFINE FIELD IF NOT EXISTS workspace ON TABLE thread TYPE option<string>;
                 DEFINE FIELD IF NOT EXISTS mode ON TABLE thread TYPE string DEFAULT 'default';
                 DEFINE FIELD IF NOT EXISTS session_name ON TABLE thread TYPE option<string>;
                 DEFINE FIELD IF NOT EXISTS forked_from ON TABLE thread TYPE option<string>;
                 DEFINE FIELD IF NOT EXISTS forked_at_message_id ON TABLE thread TYPE option<string>;
                 DEFINE FIELD IF NOT EXISTS created_at ON TABLE thread TYPE datetime;
                 DEFINE FIELD IF NOT EXISTS updated_at ON TABLE thread TYPE datetime;
                 DEFINE FIELD IF NOT EXISTS history_seq ON TABLE thread TYPE int DEFAULT 0;",
                vec![],
            )
            .await
            .unwrap();
        let core = SurrealCoreStore::new(engine.clone());
        let mut threads = Vec::with_capacity(PAGE);
        let mut latest = Vec::with_capacity(PAGE);
        for _ in 0..PAGE {
            let thread = ThreadId::new();
            core.create_thread(&thread_record(&thread, Datetime::now()))
                .await
                .unwrap();
            for index in 0..2 {
                let created_at = Datetime::now();
                core.append_message(&message_record(&thread, index, created_at))
                    .await
                    .unwrap();
                latest.push(created_at);
            }
            threads.push(thread);
        }
        let hits: Vec<SearchHit> = threads.iter().map(hit).collect();
        let repository = SurrealSessionSearchRepository::new(engine.clone(), OWNER);

        let before = engine.statements_executed();
        let summaries = repository.summaries(&hits).await.unwrap();
        let executed = engine.statements_executed() - before;

        assert_eq!(summaries.len(), PAGE);
        assert_eq!(
            summaries
                .iter()
                .map(|summary| summary.thread_id.clone())
                .collect::<Vec<_>>(),
            threads.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "summaries keep the first-seen hit order"
        );
        for (summary, expected_latest) in summaries.iter().zip(latest.chunks(2)) {
            assert_eq!(summary.message_count, 2, "both messages are counted");
            assert_eq!(
                summary.last_message_at,
                expected_latest[1].to_string(),
                "the latest message timestamp is the newest one"
            );
        }
        assert!(
            executed <= 3,
            "a {PAGE}-hit page must cost a constant number of statements, executed {executed}"
        );

        // The single-thread path browse and discovery still use returns the
        // same summary through the same batch.
        let single = repository
            .thread_summary(&threads[0].to_string())
            .await
            .unwrap()
            .expect("the seeded thread has a summary");
        assert_eq!(single, summaries[0]);
    }
}
