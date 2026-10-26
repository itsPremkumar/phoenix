//! Backend-neutral persistence for adopted and managed subagents.

use crate::{ManagedSubagentRow, Store};
use async_trait::async_trait;
use phoenix_core::Result;

#[async_trait]
pub trait ManagedSubagentRepository: Send + Sync {
    async fn upsert(&self, row: &ManagedSubagentRow) -> Result<()>;
    async fn get(&self, name: &str) -> Result<Option<ManagedSubagentRow>>;
    async fn list(&self) -> Result<Vec<ManagedSubagentRow>>;
    async fn set_state(&self, name: &str, state: &str) -> Result<bool>;
    async fn set_checkpoint(&self, name: &str, checkpoint: &str) -> Result<bool>;
    async fn set_result(&self, name: &str, result: &str) -> Result<bool>;
}

#[async_trait]
impl ManagedSubagentRepository for Store {
    async fn upsert(&self, row: &ManagedSubagentRow) -> Result<()> {
        Store::upsert_managed_subagent(self, row).await
    }
    async fn get(&self, name: &str) -> Result<Option<ManagedSubagentRow>> {
        Store::get_managed_subagent(self, name).await
    }
    async fn list(&self) -> Result<Vec<ManagedSubagentRow>> {
        Store::list_managed_subagents(self).await
    }
    async fn set_state(&self, name: &str, state: &str) -> Result<bool> {
        Store::set_managed_subagent_state(self, name, state).await
    }
    async fn set_checkpoint(&self, name: &str, checkpoint: &str) -> Result<bool> {
        Store::set_managed_subagent_checkpoint(self, name, checkpoint).await
    }
    async fn set_result(&self, name: &str, result: &str) -> Result<bool> {
        Store::set_managed_subagent_result(self, name, result).await
    }
}
