//! Durable write intents used to detect concurrent agent edits.

use async_trait::async_trait;
use phoenix_core::{Result, RunId, ThreadId};
use std::sync::Arc;

#[derive(Debug, Clone, serde::Serialize)]
pub struct FileWriteIntentRow {
    pub id: String,
    pub thread_id: Option<String>,
    pub run_id: Option<String>,
    pub path: String,
    pub scope_prefix: Option<String>,
    pub recursive: bool,
    pub operation: String,
    pub tool: String,
    pub state: String,
    pub created_at: String,
    pub heartbeat_at: Option<String>,
    pub finished_at: Option<String>,
    pub reconciled_by: Option<String>,
    pub resolution_reason: Option<String>,
}

#[async_trait]
pub trait FileIntentRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn FileIntentRepository>;

    /// Reserve a path before mutation. An active competing intent returns a conflict error.
    async fn begin_file_write(
        &self,
        thread_id: Option<ThreadId>,
        run_id: Option<RunId>,
        path: &str,
        operation: &str,
        tool: &str,
    ) -> Result<String>;

    /// Close a reservation after the filesystem operation reaches a terminal result.
    async fn finish_file_write(&self, intent_id: &str, succeeded: bool) -> Result<bool>;

    /// Renew a running shell session's lease while it is polled.
    async fn renew_file_write(&self, intent_id: &str) -> Result<bool>;

    /// List the current owner's recent intents, optionally restricted to active ones.
    async fn list_file_write_intents(
        &self,
        active_only: bool,
        limit: usize,
    ) -> Result<Vec<FileWriteIntentRow>>;

    /// Resolve an expired ambiguous intent and retain the operator decision in durable audit.
    async fn reconcile_file_write_intent(
        &self,
        intent_id: &str,
        succeeded: bool,
        actor: &str,
        reason: &str,
    ) -> Result<bool>;
}
