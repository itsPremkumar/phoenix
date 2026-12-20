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

use super::common::storage_error;
use crate::{SurrealCoreStore, SurrealEngine};

// Keep owner-scoped thread and message summary queries at a bounded size.
const THREAD_SUMMARY_BATCH_SIZE: usize = 50;
const SCROLL_DEFAULT_WINDOW: usize = 10;
// Scroll returns one anchor plus up to this many messages on each side.
const SCROLL_MAX_WINDOW: usize = 100;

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
    record_id: String,
    title: Option<String>,
    workspace: Option<String>,
    updated_at: Datetime,
}

#[derive(Debug, Deserialize, SurrealValue)]
struct MessageSummaryRow {
    thread_id: RecordId,
    count: i64,
    last_message_at: Option<Datetime>,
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

    async fn thread_summary_batch(&self, thread_ids: &[String]) -> Result<Vec<SessionSummary>> {
        if thread_ids.is_empty() {
            return Ok(Vec::new());
        }

        let thread_records = thread_ids
            .iter()
            .map(|thread_id| RecordId::new("thread", thread_id.as_str()))
            .collect::<Vec<_>>();
        let owner = Value::from_t(self.owner_id.clone());
        let (threads, message_stats) = tokio::try_join!(
            self.engine.query_with::<ThreadSummaryRow>(
                "SELECT record_id, title, workspace, updated_at FROM thread WITH INDEX thread_owner_record \
                 WHERE owner_id = $owner AND record_id IN $thread_ids;",
                vec![
                    ("owner", owner.clone()),
                    ("thread_ids", Value::from_t(thread_ids.to_vec())),
                ],
            ),
            self.engine.query_with::<MessageSummaryRow>(
                "SELECT thread_id, count() AS count, time::max(created_at) AS last_message_at \
                 FROM message WITH INDEX message_thread_owner_created \
                 WHERE owner_id = $owner AND thread_id IN $threads \
                 GROUP BY thread_id;",
                vec![("owner", owner), ("threads", Value::from_t(thread_records)),],
            ),
        )
        .map_err(storage_error)?;

        let mut stats_by_thread = HashMap::with_capacity(message_stats.len());
        for stats in message_stats {
            let thread_id =
                crate::repositories::common::record_key_from_key_ref(&stats.thread_id.key);
            stats_by_thread.insert(thread_id, stats);
        }
        let mut threads_by_id = HashMap::with_capacity(threads.len());
        for thread in threads {
            threads_by_id.insert(thread.record_id.clone(), thread);
        }

        let mut summaries = Vec::with_capacity(thread_ids.len());
        for thread_id in thread_ids {
            let Some(thread) = threads_by_id.remove(thread_id) else {
                continue;
            };
            let stats = stats_by_thread.get(thread_id);
            let message_count = match stats {
                Some(row) => u64::try_from(row.count).map_err(|error| {
                    PhoenixError::Storage(format!(
                        "session message count is out of range: {error}"
                    ))
                })?,
                None => 0,
            };
            let last_message_at = stats
                .and_then(|row| row.last_message_at.as_ref())
                .map(ToString::to_string)
                .unwrap_or_else(|| thread.updated_at.to_string());
            let demoted = thread
                .workspace
                .as_deref()
                .is_some_and(|value| DEMOTED_SOURCES.contains(&value));
            summaries.push(SessionSummary {
                thread_id: thread.record_id,
                title: thread.title,
                workspace: thread.workspace,
                message_count,
                last_message_at,
                demoted,
            });
        }
        Ok(summaries)
    }

    async fn thread_summaries(&self, thread_ids: &[String]) -> Result<Vec<SessionSummary>> {
        let mut seen = HashSet::with_capacity(thread_ids.len());
        let mut unique_ids = Vec::with_capacity(thread_ids.len());
        for thread_id in thread_ids {
            if seen.insert(thread_id.clone()) {
                unique_ids.push(thread_id.clone());
            }
        }

        let mut summaries = Vec::with_capacity(unique_ids.len());
        for batch in unique_ids.chunks(THREAD_SUMMARY_BATCH_SIZE) {
            summaries.extend(self.thread_summary_batch(batch).await?);
        }
        Ok(summaries)
    }

    async fn summaries(&self, hits: &[SearchHit]) -> Result<Vec<SessionSummary>> {
        let thread_ids = hits
            .iter()
            .map(|hit| hit.thread_id.clone())
            .collect::<Vec<_>>();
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
            .map_err(storage_error)
    }

    async fn browse(&self, request: &SearchQuery) -> Result<SearchResults> {
        let limit = request.limit.unwrap_or(50).clamp(1, 500);
        let threads = self
            .core
            .list_threads(&self.owner_id, limit.saturating_mul(3))
            .await
            .map_err(storage_error)?;
        let mut candidate_ids = Vec::new();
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
            candidate_ids.push(thread.record_id);
        }

        let batch_size = limit.min(THREAD_SUMMARY_BATCH_SIZE);
        let mut sessions = Vec::with_capacity(limit);
        for batch in candidate_ids.chunks(batch_size) {
            let mut batch_summaries = self.thread_summaries(batch).await?;
            sessions.append(&mut batch_summaries);
            if sessions.len() >= limit {
                sessions.truncate(limit);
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
                    .clamp(1, DISCOVER_MAX_RESULTS);
                let scan_limit = i64::try_from(DISCOVER_SCAN_LIMIT).map_err(|error| {
                    PhoenixError::Storage(format!("discover scan limit is out of range: {error}"))
                })?;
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
                            ("scan", Value::from_t(scan_limit)),
                        ],
                    )
                    .await?;
                let scanned = rows.len();
                let batch_size = limit.clamp(1, THREAD_SUMMARY_BATCH_SIZE);
                let mut rows = rows.into_iter();
                let mut seen = HashSet::new();
                let mut hits = Vec::new();
                let mut sessions = Vec::new();
                loop {
                    let batch = rows
                        .by_ref()
                        .take(batch_size)
                        .map(|row| {
                            let thread_id = crate::repositories::common::record_key_from_key_ref(
                                &row.thread_id.key,
                            );
                            (row, thread_id)
                        })
                        .collect::<Vec<_>>();
                    if batch.is_empty() {
                        break;
                    }

                    let mut batch_seen = HashSet::with_capacity(batch.len());
                    let mut thread_ids = Vec::with_capacity(batch.len());
                    for (_, thread_id) in &batch {
                        if !seen.contains(thread_id) && batch_seen.insert(thread_id.clone()) {
                            thread_ids.push(thread_id.clone());
                        }
                    }
                    let summaries = self.thread_summaries(&thread_ids).await?;
                    let mut summaries_by_thread = HashMap::with_capacity(summaries.len());
                    for summary in summaries {
                        summaries_by_thread.insert(summary.thread_id.clone(), summary);
                    }

                    for (row, thread_id) in batch {
                        if !seen.insert(thread_id.clone()) {
                            continue;
                        }
                        let Some(summary) = summaries_by_thread.remove(&thread_id) else {
                            continue;
                        };
                        if HIDDEN_SOURCES
                            .contains(&summary.workspace.as_deref().unwrap_or_default())
                        {
                            continue;
                        }
                        if summary.demoted && !request.include_demoted {
                            continue;
                        }
                        sessions.push(summary);
                        hits.push(search_hit(row));
                        if hits.len() >= limit {
                            break;
                        }
                    }
                    if hits.len() >= limit {
                        break;
                    }
                }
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
                let thread = RecordId::new("thread", thread_id);
                let Some(anchor_row) = self
                    .search_rows(
                        "SELECT record_id, thread_id, role, parts, created_at, 0.0 AS score FROM message \
                         WHERE id = $message AND owner_id = $owner AND thread_id = $thread \
                         AND thread_id IN (SELECT VALUE id FROM thread WHERE record_id = $thread_id \
                                           AND owner_id = $owner) LIMIT 1;",
                        vec![
                            ("message", Value::from_t(RecordId::new("message", anchor))),
                            ("owner", owner.clone()),
                            ("thread", Value::from_t(thread.clone())),
                            ("thread_id", Value::from_t(thread_id.to_string())),
                        ],
                    )
                    .await?
                    .into_iter()
                    .next()
                else {
                    return Ok(empty("scroll"));
                };

                let window = request
                    .limit
                    .unwrap_or(SCROLL_DEFAULT_WINDOW)
                    .clamp(1, SCROLL_MAX_WINDOW);
                let query_limit = i64::try_from(window).map_err(|error| {
                    PhoenixError::Storage(format!("scroll window is out of range: {error}"))
                })?;
                let anchor_created_at = anchor_row.created_at;
                let anchor_id = anchor_row.record_id.clone();
                let before_statement = "SELECT record_id, thread_id, role, parts, created_at, 0.0 AS score FROM message \
                    WHERE owner_id = $owner AND thread_id = $thread \
                    AND thread_id IN (SELECT VALUE id FROM thread WHERE record_id = $thread_id AND owner_id = $owner) \
                    AND (created_at < $created_at OR (created_at = $created_at AND record_id < $record_id)) \
                    ORDER BY created_at DESC, record_id DESC LIMIT $limit;";
                let after_statement = "SELECT record_id, thread_id, role, parts, created_at, 0.0 AS score FROM message \
                    WHERE owner_id = $owner AND thread_id = $thread \
                    AND thread_id IN (SELECT VALUE id FROM thread WHERE record_id = $thread_id AND owner_id = $owner) \
                    AND (created_at > $created_at OR (created_at = $created_at AND record_id > $record_id)) \
                    ORDER BY created_at ASC, record_id ASC LIMIT $limit;";
                let before_params = || {
                    vec![
                        ("owner", owner.clone()),
                        ("thread", Value::from_t(thread.clone())),
                        ("thread_id", Value::from_t(thread_id.to_string())),
                        ("created_at", Value::from_t(anchor_created_at)),
                        ("record_id", Value::from_t(anchor_id.clone())),
                        ("limit", Value::from_t(query_limit)),
                    ]
                };
                let (mut before, after) = tokio::try_join!(
                    self.search_rows(before_statement, before_params()),
                    self.search_rows(
                        after_statement,
                        vec![
                            ("owner", owner),
                            ("thread", Value::from_t(thread)),
                            ("thread_id", Value::from_t(thread_id.to_string())),
                            ("created_at", Value::from_t(anchor_created_at)),
                            ("record_id", Value::from_t(anchor_id)),
                            ("limit", Value::from_t(query_limit)),
                        ],
                    ),
                )?;
                before.reverse();
                let mut hits = Vec::with_capacity(window.saturating_mul(2).saturating_add(1));
                hits.extend(before.into_iter().map(search_hit));
                hits.push(search_hit(anchor_row));
                hits.extend(after.into_iter().map(search_hit));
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
                    .map_err(storage_error)?
                    .is_none()
                {
                    return Ok(empty("read"));
                }
                let limit = request.limit.unwrap_or(200).clamp(1, 1_000);
                let query_limit = i64::try_from(limit).map_err(|error| {
                    PhoenixError::Storage(format!("read limit is out of range: {error}"))
                })?;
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
                            ("limit", Value::from_t(query_limit)),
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
    match text.char_indices().nth(READ_MAX_CONTENT) {
        Some((end, _)) => match text.get(..end) {
            Some(prefix) => (prefix.to_string(), true),
            None => (text.to_string(), false),
        },
        None => (text.to_string(), false),
    }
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
    use phoenix_storage_core_repos::repositories::core::{MessageRecord, ThreadRecord};
    use std::error::Error;

    struct Fixture {
        engine: SurrealEngine,
        core: SurrealCoreStore,
        repository: SurrealSessionSearchRepository,
        source_id: String,
        source_updated_at: String,
        thread_id: String,
        messages: Vec<MessageRecord>,
        expected_last_message_at: String,
    }

    fn select_count(engine: &SurrealEngine) -> u64 {
        engine
            .query_latency_snapshot()
            .iter()
            .filter(|row| row.statement_kind == "select")
            .map(|row| row.count)
            .sum()
    }

    #[test]
    fn truncation_stops_at_the_character_limit_without_splitting_unicode() {
        let input = "é".repeat(READ_MAX_CONTENT.saturating_add(1));
        let (output, truncated) = truncate(&input);
        assert!(truncated);
        assert_eq!(output.chars().count(), READ_MAX_CONTENT);
        assert_eq!(output, "é".repeat(READ_MAX_CONTENT));
    }

    #[test]
    fn truncation_preserves_content_at_or_below_the_limit() {
        let input = "Phoenix session";
        let (output, truncated) = truncate(input);
        assert_eq!(output, input);
        assert!(!truncated);
    }

    async fn create_fixture() -> std::result::Result<Fixture, Box<dyn Error>> {
        let owner_id = "session-summary-batch-owner";
        let engine = SurrealEngine::open_isolated().await?;
        let core = SurrealCoreStore::new(engine.clone());
        let repository = SurrealSessionSearchRepository::new(engine.clone(), owner_id);
        let source_id = uuid::Uuid::now_v7().to_string();
        let thread_id = uuid::Uuid::now_v7().to_string();
        let now = Datetime::now();
        let source_updated_at = now.to_string();

        core.create_thread(&ThreadRecord {
            id: RecordId::new("thread", source_id.as_str()),
            record_id: source_id.clone(),
            owner_id: owner_id.to_string(),
            title: Some("source thread".into()),
            workspace: Some("workspace".into()),
            mode: "chat".into(),
            session_name: None,
            forked_from: None,
            forked_at_message_id: None,
            created_at: now.clone(),
            updated_at: now.clone(),
            history_seq: 0,
        })
        .await?;

        let messages = (0..100)
            .map(|index| {
                let record_id = uuid::Uuid::now_v7().to_string();
                MessageRecord {
                    id: RecordId::new("message", record_id.as_str()),
                    record_id,
                    owner_id: owner_id.to_string(),
                    thread_id: RecordId::new("thread", thread_id.as_str()),
                    run_id: None,
                    role: "user".into(),
                    parts: if index == 50 {
                        format!("SurrealDB FULLTEXT batch message {index}")
                    } else {
                        format!("batch message {index}")
                    },
                    name: None,
                    tool_call_id: None,
                    tool_calls: None,
                    created_at: Datetime::now(),
                }
            })
            .collect::<Vec<_>>();
        let expected_last_message_at = messages
            .iter()
            .map(|message| message.created_at.to_string())
            .max()
            .unwrap_or_else(|| now.to_string());
        let fork_created = core
            .fork_thread_with_messages(
                &ThreadRecord {
                    id: RecordId::new("thread", thread_id.as_str()),
                    record_id: thread_id.clone(),
                    owner_id: owner_id.to_string(),
                    title: Some("summary batch fixture".into()),
                    workspace: Some("workspace".into()),
                    mode: "chat".into(),
                    session_name: None,
                    forked_from: Some(source_id.clone()),
                    forked_at_message_id: None,
                    created_at: now.clone(),
                    updated_at: now,
                    history_seq: 0,
                },
                &messages,
                owner_id,
            )
            .await?;
        assert!(fork_created);

        Ok(Fixture {
            engine,
            core,
            repository,
            source_id,
            source_updated_at,
            thread_id,
            messages,
            expected_last_message_at,
        })
    }

    async fn verify_read_and_scroll(fixture: &Fixture) -> std::result::Result<(), Box<dyn Error>> {
        let expected_count = u64::try_from(fixture.messages.len())?;
        let before_read = select_count(&fixture.engine);
        let read = fixture
            .repository
            .search_sessions(&SearchQuery {
                session_id: Some(fixture.thread_id.clone()),
                ..Default::default()
            })
            .await?;
        assert_eq!(read.hits.len(), fixture.messages.len());
        let read_summary = read
            .sessions
            .first()
            .ok_or_else(|| std::io::Error::other("read mode did not return a session summary"))?;
        assert_eq!(read_summary.thread_id, fixture.thread_id);
        assert_eq!(read_summary.message_count, expected_count);
        assert_eq!(
            read_summary.last_message_at,
            fixture.expected_last_message_at
        );
        assert_eq!(select_count(&fixture.engine).saturating_sub(before_read), 4);

        let anchor = fixture
            .messages
            .get(50)
            .map(|message| message.record_id.clone())
            .ok_or_else(|| std::io::Error::other("scroll fixture has no anchor message"))?;
        let before_scroll = select_count(&fixture.engine);
        let scroll = fixture
            .repository
            .search_sessions(&SearchQuery {
                session_id: Some(fixture.thread_id.clone()),
                around_message_id: Some(anchor.clone()),
                ..Default::default()
            })
            .await?;
        assert_eq!(scroll.hits.len(), 21);
        assert_eq!(
            scroll.hits.get(10).map(|hit| hit.message_id.as_str()),
            Some(anchor.as_str())
        );
        assert_eq!(
            select_count(&fixture.engine).saturating_sub(before_scroll),
            5
        );
        Ok(())
    }

    async fn verify_browse_and_discovery(
        fixture: &Fixture,
    ) -> std::result::Result<(), Box<dyn Error>> {
        let expected_count = u64::try_from(fixture.messages.len())?;
        let before_browse = select_count(&fixture.engine);
        let browse = fixture
            .repository
            .search_sessions(&SearchQuery::default())
            .await?;
        let browsed_thread = browse
            .sessions
            .iter()
            .find(|summary| summary.thread_id == fixture.thread_id)
            .ok_or_else(|| std::io::Error::other("browse mode omitted the fixture thread"))?;
        assert_eq!(browsed_thread.message_count, expected_count);
        let source_summary = browse
            .sessions
            .iter()
            .find(|summary| summary.thread_id == fixture.source_id)
            .ok_or_else(|| std::io::Error::other("browse mode omitted the empty source thread"))?;
        assert_eq!(source_summary.message_count, 0);
        assert_eq!(source_summary.last_message_at, fixture.source_updated_at);
        assert_eq!(
            select_count(&fixture.engine).saturating_sub(before_browse),
            3
        );

        let before_discovery = select_count(&fixture.engine);
        let discovery = fixture
            .repository
            .search_sessions(&SearchQuery {
                query: Some("SurrealDB FULLTEXT".into()),
                limit: Some(10),
                ..Default::default()
            })
            .await?;
        assert_eq!(discovery.hits.len(), 1);
        assert_eq!(discovery.sessions.len(), 1);
        assert_eq!(discovery.sessions[0].thread_id, fixture.thread_id);
        assert_eq!(discovery.sessions[0].message_count, expected_count);
        assert_eq!(
            select_count(&fixture.engine).saturating_sub(before_discovery),
            3
        );

        for _ in 0..THREAD_SUMMARY_BATCH_SIZE + 1 {
            let record_id = uuid::Uuid::now_v7().to_string();
            let now = Datetime::now();
            fixture
                .core
                .create_thread(&ThreadRecord {
                    id: RecordId::new("thread", record_id.as_str()),
                    record_id,
                    owner_id: fixture.repository.owner_id.clone(),
                    title: Some("batch boundary thread".into()),
                    workspace: Some("workspace".into()),
                    mode: "chat".into(),
                    session_name: None,
                    forked_from: None,
                    forked_at_message_id: None,
                    created_at: now.clone(),
                    updated_at: now,
                    history_seq: 0,
                })
                .await?;
        }

        let before_boundary_browse = select_count(&fixture.engine);
        let boundary_browse = fixture
            .repository
            .search_sessions(&SearchQuery {
                limit: Some(THREAD_SUMMARY_BATCH_SIZE + 1),
                ..Default::default()
            })
            .await?;
        assert_eq!(
            boundary_browse.sessions.len(),
            THREAD_SUMMARY_BATCH_SIZE + 1
        );
        assert_eq!(
            select_count(&fixture.engine).saturating_sub(before_boundary_browse),
            5
        );
        Ok(())
    }

    #[tokio::test]
    async fn session_search_batches_summaries_for_each_mode(
    ) -> std::result::Result<(), Box<dyn Error>> {
        let fixture = create_fixture().await?;
        verify_read_and_scroll(&fixture).await?;
        verify_browse_and_discovery(&fixture).await?;
        Ok(())
    }
}
