//! Owner-scoped file-write reservations, conflicts, and reconciliation contract.

use async_trait::async_trait;
use phoenix_core::{Result, RunId, ThreadId};
use std::sync::Arc;

#[derive(Debug, Clone, serde :: Serialize)]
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
    async fn begin_file_write(
        &self,
        thread_id: Option<ThreadId>,
        run_id: Option<RunId>,
        path: &str,
        operation: &str,
        tool: &str,
    ) -> Result<String>;
    async fn finish_file_write(&self, intent_id: &str, succeeded: bool) -> Result<bool>;
    async fn renew_file_write(&self, intent_id: &str) -> Result<bool>;
    async fn list_file_write_intents(
        &self,
        active_only: bool,
        limit: usize,
    ) -> Result<Vec<FileWriteIntentRow>>;
    async fn reconcile_file_write_intent(
        &self,
        intent_id: &str,
        succeeded: bool,
        actor: &str,
        reason: &str,
    ) -> Result<bool>;
}
