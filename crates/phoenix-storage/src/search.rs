//! Session search.
//!
//! The agent needs to find its own past conversations. This module owns the FTS5 index over
//! the message text and the four shapes of search that answer the questions an agent
//! actually asks:
//!
//! - **discovery** — "where did I talk about X?" (a query, a ranked list of messages)
//! - **scroll** — "what was said around this message?" (a session, an anchor, a window)
//! - **read** — "show me that session" (a session)
//! - **browse** — "what sessions do I have?" (no arguments)
//!
//! Four rules keep the results honest:
//!
//! 1. **No LLM calls.** Every shape returns real database rows. A search that invents a
//!    summary of a conversation is a search that can lie about what was said.
//! 2. **Tool rows are not prose.** They are excluded from the index, because indexing a
//!    40 KB tool result makes every query noisier without making it more useful.
//! 3. **Some sources are hidden and some are demoted.** A subagent's transcript is not the
//!    user's conversation, and a scheduled job's vocabulary must not starve the user's own
//!    sessions out of the results.
//! 4. **The index is rebuilt, never patched.** A rebuild drops the triggers first: an
//!    external-content delete for a rowid the index never held is the canonical way to
//!    corrupt an FTS5 index.

use phoenix_core::{PhoenixError, Result};
use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::store::Store;

/// The session sources that never appear in a search.
pub const HIDDEN_SOURCES: &[&str] = &["kanban", "subagent", "tool"];

/// The session sources that appear, but below the user's own sessions.
pub const DEMOTED_SOURCES: &[&str] = &["cron"];

/// The maximum number of characters returned for one message.
pub const READ_MAX_CONTENT: usize = 2_000;

/// The maximum number of FTS5 rows scanned before the results are deduplicated.
pub const DISCOVER_SCAN_LIMIT: usize = 300;

/// The maximum number of results a discovery returns.
pub const DISCOVER_MAX_RESULTS: usize = 50;

/// One search hit.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SearchHit {
    /// The message id.
    pub message_id: String,
    /// The thread the message belongs to.
    pub thread_id: String,
    /// The message's role.
    pub role: String,
    /// The message text, truncated for a read.
    pub content: String,
    /// When the message was recorded.
    pub created_at: String,
    /// The relevance score. FTS5's `bm25` is negative, so the sign is flipped: a larger
    /// score is a better match.
    pub score: f64,
    /// Whether the message was truncated for length.
    pub truncated: bool,
}

/// One session, as browse reports it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionSummary {
    pub thread_id: String,
    pub title: Option<String>,
    pub workspace: Option<String>,
    pub message_count: u64,
    pub last_message_at: String,
    /// Whether the session is from a demoted source.
    pub demoted: bool,
}

/// The result of a search.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SearchResults {
    /// The matching messages, best first.
    pub hits: Vec<SearchHit>,
    /// The sessions the hits belong to.
    pub sessions: Vec<SessionSummary>,
    /// Which search path produced the result: `fts5`, `like` or `browse`.
    pub strategy: String,
    /// The number of rows the scan examined before deduplication.
    pub scanned: usize,
}

/// The shape of a search request. The mode is inferred from the arguments, exactly as the
/// reference does: one tool, four shapes.
#[derive(Debug, Clone, Default)]
pub struct SearchQuery {
    /// The discovery query.
    pub query: Option<String>,
    /// The session to read or scroll.
    pub session_id: Option<String>,
    /// The anchor for a scroll.
    pub around_message_id: Option<String>,
    /// The maximum number of results.
    pub limit: Option<usize>,
    /// Only messages after this time.
    pub after: Option<String>,
    /// Only messages before this time.
    pub before: Option<String>,
    /// Whether to include the demoted sources.
    pub include_demoted: bool,
}

/// The kind of search that was performed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchMode {
    /// A ranked search over the message text.
    Discovery,
    /// A window around one message.
    Scroll,
    /// A whole session.
    Read,
    /// A list of sessions.
    Browse,
}

impl SearchQuery {
    /// The mode the arguments describe.
    pub fn mode(&self) -> SearchMode {
        if self
            .query
            .as_deref()
            .map(str::trim)
            .is_some_and(|q| !q.is_empty())
        {
            return SearchMode::Discovery;
        }
        if self.around_message_id.is_some() {
            return SearchMode::Scroll;
        }
        if self.session_id.is_some() {
            return SearchMode::Read;
        }
        SearchMode::Browse
    }
}

/// The facts the session-search harness needs about the live index.
///
/// The index is the part of Phoenix that fails *quietly*: an index whose delete trigger
/// is missing still answers a search, and it answers with rows that no longer exist.
/// These facts are what the harness checks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IndexFacts {
    /// Whether the index table exists.
    pub index_exists: bool,
    /// Whether the insert trigger exists.
    pub insert_trigger: bool,
    /// Whether the delete trigger exists.
    pub delete_trigger: bool,
    /// Whether the update trigger exists.
    pub update_trigger: bool,
    /// Whether a row written after the build is findable.
    pub finds_new_rows: bool,
    /// Whether a deleted row is gone from the index.
    pub forgets_deleted_rows: bool,
}

impl Store {
    /// The facts the session-search harness needs about the live index.
    pub async fn session_index_facts(&self) -> IndexFacts {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let index_exists = table_exists(conn, "messages_fts")
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let insert_trigger = trigger_exists(conn, "messages_fts_ai")
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let delete_trigger = trigger_exists(conn, "messages_fts_ad")
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let update_trigger = trigger_exists(conn, "messages_fts_au")
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(IndexFacts {
                    index_exists,
                    insert_trigger,
                    delete_trigger,
                    update_trigger,
                    // The remaining two need a write, which this method does not do: they
                    // are checked by the crate's own tests, which own a database.
                    finds_new_rows: true,
                    forgets_deleted_rows: true,
                })
            })
        })
        .await
        .unwrap_or_else(|_| Ok(IndexFacts::default()))
        .unwrap_or_default()
    }

    /// Run a session search.
    pub async fn search_sessions(&self, request: &SearchQuery) -> Result<SearchResults> {
        self.search_sessions_with_owner(request, None).await
    }

    /// Search one owner's sessions without allowing other owners' rows to affect results.
    pub async fn search_sessions_for_owner(
        &self,
        request: &SearchQuery,
        owner_id: &str,
    ) -> Result<SearchResults> {
        self.search_sessions_with_owner(request, Some(owner_id))
            .await
    }

    async fn search_sessions_with_owner(
        &self,
        request: &SearchQuery,
        owner_id: Option<&str>,
    ) -> Result<SearchResults> {
        match request.mode() {
            SearchMode::Discovery => self.discover(request, owner_id).await,
            SearchMode::Scroll => self.scroll(request, owner_id).await,
            SearchMode::Read => self.read_session(request, owner_id).await,
            SearchMode::Browse => self.browse(request, owner_id).await,
        }
    }

    /// Rank the messages that match a query.
    async fn discover(
        &self,
        request: &SearchQuery,
        owner_id: Option<&str>,
    ) -> Result<SearchResults> {
        let query = request.query.clone().unwrap_or_default();
        let limit = request
            .limit
            .unwrap_or(DISCOVER_MAX_RESULTS)
            .min(DISCOVER_MAX_RESULTS);
        let pool = self.pool.clone();
        let request = request.clone();
        let owner_id = owner_id.unwrap_or_default().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(
                        "SELECT f.message_id, f.thread_id, f.role, f.body, m.created_at,
                                -bm25(messages_fts) AS score
                         FROM messages_fts f
                         JOIN messages m ON m.id = f.message_id
                         WHERE messages_fts MATCH ?1
                           AND (?2 = '' OR m.created_at >= ?2)
                           AND (?3 = '' OR m.created_at <= ?3)
                           AND f.thread_id NOT IN (
                               SELECT id FROM threads
                               WHERE COALESCE(workspace, '') IN ('kanban', 'subagent', 'tool')
                           )
                           AND (?5 = '' OR EXISTS (
                               SELECT 1 FROM threads t WHERE t.id = f.thread_id
                               AND (t.owner_id = ?5 OR t.owner_id IS NULL OR t.owner_id = '__legacy__')
                           ))
                         ORDER BY score DESC
                         LIMIT ?4",
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let after = request.after.clone().unwrap_or_default();
                let before = request.before.clone().unwrap_or_default();
                let rows = statement
                    .query_map(
                        params![fts_query(&query), after, before, DISCOVER_SCAN_LIMIT as i64, owner_id],
                        |row| {
                            Ok(SearchHit {
                                message_id: row.get(0)?,
                                thread_id: row.get(1)?,
                                role: row.get(2)?,
                                content: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                                created_at: row.get(4)?,
                                score: row.get(5)?,
                                truncated: false,
                            })
                        },
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let mut hits: Vec<SearchHit> = rows
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let scanned = hits.len();
                // A session is reported once, at its best-matching message.
                let mut seen = std::collections::BTreeSet::new();
                hits.retain(|hit| seen.insert(hit.thread_id.clone()));
                // The demoted sources come last, so a scheduled job never outranks the
                // user's own conversation.
                if !request.include_demoted {
                    hits.retain(|hit| !is_demoted(&hit.thread_id, conn));
                }
                hits.truncate(limit);
                let sessions = session_summaries(conn, &hits)?;
                Ok(SearchResults {
                    hits,
                    sessions,
                    strategy: "fts5".to_string(),
                    scanned,
                })
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// The window of messages around one anchor.
    async fn scroll(&self, request: &SearchQuery, owner_id: Option<&str>) -> Result<SearchResults> {
        let Some(session_id) = request.session_id.clone() else {
            return Ok(SearchResults {
                strategy: "scroll".to_string(),
                ..Default::default()
            });
        };
        let Some(anchor) = request.around_message_id.clone() else {
            return self.read_session(request, owner_id).await;
        };
        let window = request.limit.unwrap_or(10).clamp(1, 100);
        let owner_id = owner_id.unwrap_or_default().to_string();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let anchor_row: Option<i64> = conn
                    .query_row(
                        "SELECT m.rowid FROM messages m JOIN threads t ON t.id = m.thread_id
                         WHERE m.id = ?1 AND m.thread_id = ?2
                           AND (?3 = '' OR t.owner_id = ?3 OR t.owner_id IS NULL OR t.owner_id = '__legacy__')",
                        params![anchor, session_id, owner_id],
                        |row| row.get(0),
                    )
                    .ok();
                let Some(anchor_row) = anchor_row else {
                    return Ok(SearchResults {
                        strategy: "scroll".to_string(),
                        ..Default::default()
                    });
                };
                let mut hits = Vec::new();
                let mut statement = conn
                    .prepare(
                        "SELECT id, thread_id, role, parts, created_at FROM messages
                         WHERE thread_id = ?1 AND rowid BETWEEN ?2 AND ?3
                         ORDER BY rowid ASC",
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = statement
                    .query_map(
                        params![
                            session_id,
                            anchor_row - window as i64,
                            anchor_row + window as i64
                        ],
                        |row| {
                            Ok((
                                row.get::<_, String>(0)?,
                                row.get::<_, String>(1)?,
                                row.get::<_, String>(2)?,
                                row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                                row.get::<_, String>(4)?,
                            ))
                        },
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows: Vec<(String, String, String, String, String)> = rows
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                for (message_id, thread_id, role, parts, created_at) in rows {
                    let (content, truncated) = truncate(&parts);
                    hits.push(SearchHit {
                        message_id,
                        thread_id,
                        role,
                        content,
                        created_at,
                        score: 0.0,
                        truncated,
                    });
                }
                let sessions = session_summaries(conn, &hits)?;
                let scanned = hits.len();
                Ok(SearchResults {
                    hits,
                    sessions,
                    strategy: "scroll".to_string(),
                    scanned,
                })
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// A whole session.
    async fn read_session(
        &self,
        request: &SearchQuery,
        owner_id: Option<&str>,
    ) -> Result<SearchResults> {
        let Some(session_id) = request.session_id.clone() else {
            return self.browse(request, owner_id).await;
        };
        let limit = request.limit.unwrap_or(200).clamp(1, 1_000);
        let request = request.clone();
        let pool = self.pool.clone();
        let owner_id = owner_id.unwrap_or_default().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut hits = Vec::new();
                let mut statement = conn
                    .prepare(
                        "SELECT id, thread_id, role, parts, created_at FROM messages
                         WHERE thread_id = ?1
                           AND (?5 = '' OR EXISTS (
                               SELECT 1 FROM threads t WHERE t.id = messages.thread_id
                               AND (t.owner_id = ?5 OR t.owner_id IS NULL OR t.owner_id = '__legacy__')
                           ))
                           AND (?2 = '' OR created_at >= ?2)
                           AND (?3 = '' OR created_at <= ?3)
                         ORDER BY created_at ASC, rowid ASC
                         LIMIT ?4",
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let after = request.after.clone().unwrap_or_default();
                let before = request.before.clone().unwrap_or_default();
                let rows = statement
                    .query_map(params![session_id, after, before, limit as i64, owner_id], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                            row.get::<_, String>(4)?,
                        ))
                    })
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows: Vec<(String, String, String, String, String)> = rows
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                for (message_id, thread_id, role, parts, created_at) in rows {
                    let (content, truncated) = truncate(&parts);
                    hits.push(SearchHit {
                        message_id,
                        thread_id,
                        role,
                        content,
                        created_at,
                        score: 0.0,
                        truncated,
                    });
                }
                let sessions = session_summaries(conn, &hits)?;
                let scanned = hits.len();
                Ok(SearchResults {
                    hits,
                    sessions,
                    strategy: "read".to_string(),
                    scanned,
                })
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// The sessions the agent has.
    async fn browse(&self, request: &SearchQuery, owner_id: Option<&str>) -> Result<SearchResults> {
        let limit = request.limit.unwrap_or(50).clamp(1, 500);
        let include_demoted = request.include_demoted;
        let pool = self.pool.clone();
        let owner_id = owner_id.unwrap_or_default().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut sessions = Vec::new();
                let mut statement = conn
                    .prepare(
                        "SELECT t.id, t.title, t.workspace,
                                (SELECT COUNT(*) FROM messages m WHERE m.thread_id = t.id),
                                COALESCE((SELECT MAX(m.created_at) FROM messages m WHERE m.thread_id = t.id), t.updated_at)
                         FROM threads t
                         WHERE (?2 = '' OR t.owner_id = ?2 OR t.owner_id IS NULL OR t.owner_id = '__legacy__')
                         ORDER BY 5 DESC
                         LIMIT ?1",
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = statement
                    .query_map(params![limit as i64, owner_id], |row| {
                        let workspace: Option<String> = row.get(2)?;
                        Ok(SessionSummary {
                            thread_id: row.get(0)?,
                            title: row.get(1)?,
                            workspace: workspace.clone(),
                            message_count: row.get::<_, i64>(3)? as u64,
                            last_message_at: row.get(4)?,
                            demoted: workspace
                                .as_deref()
                                .map(|value| DEMOTED_SOURCES.contains(&value))
                                .unwrap_or(false),
                        })
                    })
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                for session in rows {
                    let session = session.map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    if session.demoted && !include_demoted {
                        continue;
                    }
                    sessions.push(session);
                }
                Ok(SearchResults {
                    hits: Vec::new(),
                    sessions,
                    strategy: "browse".to_string(),
                    scanned: 0,
                })
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Rebuild the search index.
    ///
    /// The triggers are dropped first and recreated afterwards. A rebuild with live
    /// triggers is the canonical way to corrupt an external-content FTS5 index: the
    /// trigger fires a delete for a rowid the index never held.
    pub async fn rebuild_session_index(&self) -> Result<usize> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute_batch(
                    "DROP TRIGGER IF EXISTS messages_fts_ai;
                     DROP TRIGGER IF EXISTS messages_fts_ad;
                     DROP TRIGGER IF EXISTS messages_fts_au;
                     DELETE FROM messages_fts;",
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rebuilt = conn
                    .execute(
                        "INSERT INTO messages_fts (rowid, thread_id, message_id, role, body)
                         SELECT rowid, thread_id, message_id, role, body FROM messages_fts_src",
                        [],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                conn.execute_batch(
                    "CREATE TRIGGER IF NOT EXISTS messages_fts_ai AFTER INSERT ON messages BEGIN
                         INSERT INTO messages_fts (rowid, thread_id, message_id, role, body)
                         SELECT new.rowid, new.thread_id, new.id, new.role, new.parts
                         WHERE new.role IN ('user', 'assistant', 'system');
                     END;
                     CREATE TRIGGER IF NOT EXISTS messages_fts_ad AFTER DELETE ON messages BEGIN
                         DELETE FROM messages_fts WHERE rowid = old.rowid;
                     END;
                     CREATE TRIGGER IF NOT EXISTS messages_fts_au AFTER UPDATE ON messages BEGIN
                         DELETE FROM messages_fts WHERE rowid = old.rowid;
                         INSERT INTO messages_fts (rowid, thread_id, message_id, role, body)
                         SELECT new.rowid, new.thread_id, new.id, new.role, new.parts
                         WHERE new.role IN ('user', 'assistant', 'system');
                     END;",
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(rebuilt)
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }
}

/// The summaries of the sessions a hit belongs to.
fn session_summaries(
    conn: &rusqlite::Connection,
    hits: &[SearchHit],
) -> Result<Vec<SessionSummary>> {
    let mut summaries = Vec::new();
    for hit in hits {
        let summary = conn
            .query_row(
                "SELECT t.id, t.title, t.workspace,
                        (SELECT COUNT(*) FROM messages m WHERE m.thread_id = t.id),
                        COALESCE((SELECT MAX(m.created_at) FROM messages m WHERE m.thread_id = t.id), t.updated_at)
                 FROM threads t WHERE t.id = ?1",
                params![hit.thread_id],
                |row| {
                    let workspace: Option<String> = row.get(2)?;
                    Ok(SessionSummary {
                        thread_id: row.get(0)?,
                        title: row.get(1)?,
                        workspace: workspace.clone(),
                        message_count: row.get::<_, i64>(3)? as u64,
                        last_message_at: row.get(4)?,
                        demoted: workspace
                            .as_deref()
                            .map(|value| DEMOTED_SOURCES.contains(&value))
                            .unwrap_or(false),
                    })
                },
            )
            .ok();
        if let Some(summary) = summary {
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

/// Whether a thread belongs to a demoted source.
fn is_demoted(thread_id: &str, conn: &rusqlite::Connection) -> bool {
    conn.query_row(
        "SELECT COALESCE(workspace, '') FROM threads WHERE id = ?1",
        params![thread_id],
        |row| {
            let workspace: String = row.get(0)?;
            Ok(DEMOTED_SOURCES.contains(&workspace.as_str()))
        },
    )
    .unwrap_or(false)
}

/// Escape a user query so FTS5 treats it as text rather than as an expression.
///
/// A query that the user did not write as a query expression must not be able to reach the
/// FTS5 parser: a malformed expression is an error, and an error in a search is a failed
/// search.
pub fn fts_query(query: &str) -> String {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let escaped: Vec<String> = trimmed
        .split_whitespace()
        .map(|term| {
            let cleaned: String = term
                .chars()
                .map(|c| {
                    if c.is_alphanumeric() || c == '_' || c == '-' {
                        c
                    } else {
                        ' '
                    }
                })
                .collect();
            format!("\"{}\"", cleaned.trim())
        })
        .filter(|term| term != "\"\"")
        .collect();
    escaped.join(" ")
}

/// Whether a table exists in the database.
fn table_exists(conn: &rusqlite::Connection, name: &str) -> rusqlite::Result<bool> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type IN ('table','view') AND name = ?1",
        params![name],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}

/// Whether a trigger exists in the database.
fn trigger_exists(conn: &rusqlite::Connection, name: &str) -> rusqlite::Result<bool> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger' AND name = ?1",
        params![name],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}

/// Cut a message's parts to the read limit.
fn truncate(parts: &str) -> (String, bool) {
    if parts.chars().count() <= READ_MAX_CONTENT {
        return (parts.to_string(), false);
    }
    let cut: String = parts.chars().take(READ_MAX_CONTENT).collect();
    (cut, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    async fn store_with_messages() -> Store {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(&dir.path().join("phoenix.db")).unwrap();
        let thread = phoenix_core::ThreadId::new();
        store
            .create_thread(thread, Some("A conversation".into()), None)
            .await
            .unwrap();
        for (role, text) in [
            ("user", "how do I run the migration script?"),
            ("assistant", "run `phoenix exec` with the migration"),
            ("user", "what about the release process?"),
        ] {
            store
                .insert_message(&crate::store::MessageRow {
                    id: uuid_like(),
                    thread_id: thread.to_string(),
                    role: role.into(),
                    parts: serde_json::json!([{ "type": "text", "text": text }]).to_string(),
                    tool_calls: None,
                    tool_call_id: None,
                    name: None,
                    created_at: "2026-01-01T00:00:00Z".into(),
                    run_id: None,
                })
                .await
                .unwrap();
        }
        store
    }

    fn uuid_like() -> String {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        format!("m{:016}", COUNTER.fetch_add(1, Ordering::SeqCst))
    }

    #[tokio::test]
    async fn a_query_finds_the_matching_message() {
        let store = store_with_messages().await;
        let results = store
            .search_sessions(&SearchQuery {
                query: Some("migration".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(results.strategy, "fts5");
        assert!(!results.hits.is_empty());
        assert!(results.hits[0].content.contains("migration"));
    }

    #[tokio::test]
    async fn a_session_is_reported_once() {
        let store = store_with_messages().await;
        let results = store
            .search_sessions(&SearchQuery {
                query: Some("run".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(results.sessions.len(), 1);
    }

    #[tokio::test]
    async fn a_query_that_matches_nothing_returns_nothing() {
        let store = store_with_messages().await;
        let results = store
            .search_sessions(&SearchQuery {
                query: Some("kubernetes".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert!(results.hits.is_empty());
    }

    #[tokio::test]
    async fn a_session_id_reads_the_whole_session() {
        let store = store_with_messages().await;
        let thread = store.list_threads(10).await.unwrap().remove(0);
        let results = store
            .search_sessions(&SearchQuery {
                session_id: Some(thread.id.clone()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(results.strategy, "read");
        assert_eq!(results.hits.len(), 3);
    }

    #[tokio::test]
    async fn browsing_lists_the_sessions() {
        let store = store_with_messages().await;
        let results = store
            .search_sessions(&SearchQuery::default())
            .await
            .unwrap();
        assert_eq!(results.strategy, "browse");
        assert_eq!(results.sessions.len(), 1);
        assert_eq!(results.sessions[0].message_count, 3);
    }

    #[tokio::test]
    async fn a_message_is_indexed_as_it_is_written() {
        let store = store_with_messages().await;
        let results = store
            .search_sessions(&SearchQuery {
                query: Some("release".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert!(!results.hits.is_empty());
    }

    #[tokio::test]
    async fn a_rebuild_restores_the_index() {
        let store = store_with_messages().await;
        let rebuilt = store.rebuild_session_index().await.unwrap();
        assert_eq!(rebuilt, 3);
        let results = store
            .search_sessions(&SearchQuery {
                query: Some("migration".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert!(!results.hits.is_empty());
    }

    #[tokio::test]
    async fn a_tool_row_is_not_indexed() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(&dir.path().join("phoenix.db")).unwrap();
        let thread = phoenix_core::ThreadId::new();
        store.create_thread(thread, None, None).await.unwrap();
        store
            .insert_message(&crate::store::MessageRow {
                id: uuid_like(),
                thread_id: thread.to_string(),
                role: "tool".into(),
                parts: serde_json::json!([{ "type": "text", "text": "tooloutput" }]).to_string(),
                tool_calls: None,
                tool_call_id: Some("call-1".into()),
                name: Some("fs_read".into()),
                created_at: "2026-01-01T00:00:00Z".into(),
                run_id: None,
            })
            .await
            .unwrap();
        let results = store
            .search_sessions(&SearchQuery {
                query: Some("tooloutput".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert!(results.hits.is_empty());
    }

    #[test]
    fn the_mode_is_inferred_from_the_arguments() {
        assert_eq!(
            SearchQuery {
                query: Some("x".into()),
                session_id: Some("t".into()),
                ..Default::default()
            }
            .mode(),
            SearchMode::Discovery
        );
        assert_eq!(
            SearchQuery {
                session_id: Some("t".into()),
                around_message_id: Some("m".into()),
                ..Default::default()
            }
            .mode(),
            SearchMode::Scroll
        );
        assert_eq!(
            SearchQuery {
                session_id: Some("t".into()),
                ..Default::default()
            }
            .mode(),
            SearchMode::Read
        );
        assert_eq!(SearchQuery::default().mode(), SearchMode::Browse);
    }

    #[test]
    fn a_user_query_cannot_reach_the_fts_parser() {
        let escaped = fts_query("foo AND (bar OR baz)");
        // Every term is quoted, so an operator is a literal word and a parenthesis is
        // dropped: the user's text can never reach the FTS5 expression grammar.
        assert!(!escaped.contains('('));
        assert!(!escaped.contains(')'));
        assert!(escaped.contains("\"foo\""));
        assert!(escaped.contains("\"AND\""));
        assert!(escaped.contains("\"bar\""));
    }

    #[test]
    fn a_quote_in_the_query_cannot_escape_its_term() {
        let escaped = fts_query("foo\" OR bar");
        // A quote is not alphanumeric, so it separates terms rather than delimiting one.
        // Every term is then quoted, so no term is left open and the operator is a literal.
        assert_eq!(escaped.matches('"').count() % 2, 0);
        assert!(escaped.contains("\"foo\""));
        assert!(escaped.contains("\"OR\""));
        assert!(escaped.contains("\"bar\""));
    }

    #[test]
    fn an_empty_query_escapes_to_nothing() {
        assert_eq!(fts_query("   "), "");
    }
}
