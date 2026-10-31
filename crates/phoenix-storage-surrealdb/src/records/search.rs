//! Transcript search modes, bounded query options, and result provenance types.

use serde::{Deserialize, Serialize};

pub const HIDDEN_SOURCES: &[&str] = &["kanban", "subagent", "tool"];

pub const DEMOTED_SOURCES: &[&str] = &["cron"];

pub const READ_MAX_CONTENT: usize = 2_000;

pub const DISCOVER_SCAN_LIMIT: usize = 300;

pub const DISCOVER_MAX_RESULTS: usize = 50;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SearchHit {
    pub message_id: String,
    pub thread_id: String,
    pub role: String,
    pub content: String,
    pub created_at: String,
    pub score: f64,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionSummary {
    pub thread_id: String,
    pub title: Option<String>,
    pub workspace: Option<String>,
    pub message_count: u64,
    pub last_message_at: String,
    pub demoted: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SearchResults {
    pub hits: Vec<SearchHit>,
    pub sessions: Vec<SessionSummary>,
    pub strategy: String,
    pub scanned: usize,
}

#[derive(Debug, Clone, Default)]
pub struct SearchQuery {
    pub query: Option<String>,
    pub session_id: Option<String>,
    pub around_message_id: Option<String>,
    pub limit: Option<usize>,
    pub after: Option<String>,
    pub before: Option<String>,
    pub include_demoted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchMode {
    Discovery,
    Scroll,
    Read,
    Browse,
}

impl SearchQuery {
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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IndexFacts {
    pub index_exists: bool,
    pub insert_trigger: bool,
    pub delete_trigger: bool,
    pub update_trigger: bool,
    pub finds_new_rows: bool,
    pub forgets_deleted_rows: bool,
}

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
