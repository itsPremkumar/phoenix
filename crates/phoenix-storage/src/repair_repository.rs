//! Recovered backend-neutral contracts; no database implementation.

use crate::{RepairAttempt, RepairHandoff};
use async_trait::async_trait;
use phoenix_core::Result;

#[async_trait]
pub trait RepairRepository: Send + Sync {
    async fn record_attempt(
        &self,
        loop_id: &str,
        iteration: i64,
        command: &str,
        outcome: &str,
        failure_class: Option<&str>,
        detail: &str,
    ) -> Result<RepairAttempt>;
    async fn list_attempts(&self, loop_id: &str, limit: usize) -> Result<Vec<RepairAttempt>>;
    async fn open_handoff(
        &self,
        loop_id: &str,
        reason: &str,
        summary: &str,
        attempts: i64,
    ) -> Result<RepairHandoff>;
    async fn list_handoffs(
        &self,
        state_filter: Option<&str>,
        limit: usize,
    ) -> Result<Vec<RepairHandoff>>;
    async fn resolve_handoff(
        &self,
        id: &str,
        owner_id: &str,
        resolution: &str,
    ) -> Result<Option<RepairHandoff>>;
}
