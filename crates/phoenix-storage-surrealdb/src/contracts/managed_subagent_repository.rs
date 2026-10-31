//! Owner-scoped managed subagent checkpoints and results repository contract.

use crate::ManagedSubagentRow;
use async_trait::async_trait;
use phoenix_core::Result;
use std::sync::Arc;

#[async_trait]
pub trait ManagedSubagentRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ManagedSubagentRepository>;
    async fn upsert(&self, row: &ManagedSubagentRow) -> Result<()>;
    async fn get(&self, name: &str) -> Result<Option<ManagedSubagentRow>>;
    async fn list(&self) -> Result<Vec<ManagedSubagentRow>>;
    async fn set_state(&self, name: &str, state: &str) -> Result<bool>;
    async fn set_checkpoint(&self, name: &str, checkpoint: &str) -> Result<bool>;
    async fn set_result(&self, name: &str, result: &str) -> Result<bool>;
}
