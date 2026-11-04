//! Owner-scoped tool approval lifecycle and continuation checkpoint contract.

use crate::ApprovalRow;
use async_trait::async_trait;
use phoenix_core::Result;
use std::sync::Arc;

#[async_trait]
pub trait ApprovalRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ApprovalRepository>;
    async fn create_approval(&self, approval: &ApprovalRow) -> Result<()>;
    async fn get_approval(&self, id: &str) -> Result<Option<ApprovalRow>>;
    async fn get_approval_for_call(
        &self,
        run_id: &str,
        call_id: &str,
    ) -> Result<Option<ApprovalRow>>;
    async fn list_pending_approvals(&self, limit: usize) -> Result<Vec<ApprovalRow>>;
    /// Exact tool-call approvals that still require review or continuation.
    /// A listed decision must still pass expiry, ownership and policy checks at resume.
    async fn list_resumable_approvals(&self, _limit: usize) -> Result<Vec<ApprovalRow>> {
        Err(phoenix_core::PhoenixError::Unavailable(
            "approval continuation inventory is unavailable for this repository".into(),
        ))
    }
    async fn decide_tool_approval(
        &self,
        approval_id: &str,
        allow: bool,
        actor: &str,
        note: Option<&str>,
        scope: Option<&str>,
    ) -> Result<ApprovalRow>;
    async fn consume_tool_approval(&self, approval_id: &str) -> Result<ApprovalRow>;
    async fn expire_tool_approval(&self, approval_id: &str) -> Result<bool>;
    async fn revoke_tool_approval(&self, approval_id: &str, reason: &str) -> Result<()>;
    async fn create_tool_approval(
        &self,
        approval: &ApprovalRow,
        checkpoint_json: &str,
    ) -> Result<()>;
}
