//! Conversation context windows, message provenance, and repository contract.

use async_trait::async_trait;
use phoenix_core::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowReason {
    Compaction,
    Overflow,
    Manual,
}

impl WindowReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            WindowReason::Compaction => "compaction",
            WindowReason::Overflow => "overflow",
            WindowReason::Manual => "manual",
        }
    }
    pub fn from_str(value: &str) -> Self {
        match value {
            "compaction" => WindowReason::Compaction,
            "overflow" => WindowReason::Overflow,
            _ => WindowReason::Manual,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextWindowRow {
    pub id: String,
    pub thread_id: String,
    pub run_id: Option<String>,
    pub seq: i64,
    pub reason: String,
    pub message_count: i64,
    pub truncated: bool,
    pub original_message_count: i64,
    pub thread_message_count: i64,
    pub bytes: i64,
    pub tokens: i64,
    pub prompt: String,
    pub summary: String,
    pub first_message_id: String,
    pub last_message_id: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextWindowMessageRow {
    pub id: String,
    pub window_id: String,
    pub window_seq: i64,
    pub thread_id: String,
    pub position: i64,
    pub message_id: String,
    pub role: String,
    pub name: Option<String>,
    pub content: String,
    pub bytes: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextWindowHit {
    pub window_id: String,
    pub window_seq: i64,
    pub message_id: String,
    pub role: String,
    pub position: i64,
    pub content: String,
    pub bytes: i64,
}

#[async_trait]
pub trait ContextWindowRepository: Send + Sync {
    async fn next_context_window_seq(&self, thread_id: &str) -> Result<i64>;
    async fn count_thread_messages(&self, thread_id: &str) -> Result<i64>;
    async fn insert_context_window(
        &self,
        window: &ContextWindowRow,
        messages: &[ContextWindowMessageRow],
    ) -> Result<()>;
    async fn list_context_windows(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> Result<Vec<ContextWindowRow>>;
    async fn get_context_window(&self, id: &str) -> Result<Option<ContextWindowRow>>;
    async fn get_context_window_at(
        &self,
        thread_id: &str,
        seq: i64,
    ) -> Result<Option<ContextWindowRow>>;
    async fn list_context_window_messages(
        &self,
        window_id: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<ContextWindowMessageRow>>;
    async fn count_context_window_messages(&self, window_id: &str) -> Result<i64>;
    async fn search_context_window_messages(
        &self,
        thread_id: Option<&str>,
        query: &str,
        limit: usize,
    ) -> Result<(Vec<ContextWindowHit>, &'static str)>;
    async fn prune_context_windows(&self, thread_id: &str, keep: usize) -> Result<usize>;
}
