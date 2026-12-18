use crate::ManagedSubagentRow;
use async_trait::async_trait;
use phoenix_core::Result;
use std::sync::Arc;

/// Managed subagents, addressed either by the owner+name record key or by the
/// canonical `subagent_id` every row carries.
///
/// `upsert` keys a row by owner and name, and the name-keyed methods remain the
/// alias path for callers that hold the name. A caller that only holds the id
/// the control routes hand out uses the `_by_id` methods: they filter the
/// stored `subagent_id` column, which is a scan of one owner's small subagent
/// table rather than a record lookup, because the record key is name-based.
#[async_trait]
pub trait ManagedSubagentRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ManagedSubagentRepository>;
    async fn upsert(&self, row: &ManagedSubagentRow) -> Result<()>;
    async fn get(&self, name: &str) -> Result<Option<ManagedSubagentRow>>;
    /// Read the row whose canonical `subagent_id` is `id`.
    async fn get_by_id(&self, id: &str) -> Result<Option<ManagedSubagentRow>>;
    async fn list(&self) -> Result<Vec<ManagedSubagentRow>>;
    async fn set_state(&self, name: &str, state: &str) -> Result<bool>;
    /// Set the state of the row whose canonical `subagent_id` is `id`.
    async fn set_state_by_id(&self, id: &str, state: &str) -> Result<bool>;
    async fn set_checkpoint(&self, name: &str, checkpoint: &str) -> Result<bool>;
    /// Set the checkpoint (and heartbeat) of the row whose canonical
    /// `subagent_id` is `id`.
    async fn set_checkpoint_by_id(&self, id: &str, checkpoint: &str) -> Result<bool>;
    async fn set_result(&self, name: &str, result: &str) -> Result<bool>;
    /// Store the result and mark completed the row whose canonical
    /// `subagent_id` is `id`.
    async fn set_result_by_id(&self, id: &str, result: &str) -> Result<bool>;
}
