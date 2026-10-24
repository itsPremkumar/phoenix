//! Backend-neutral persistence for repair attempts and operator handoffs.

use async_trait::async_trait;
use phoenix_core::Result;

use crate::{RepairAttempt, RepairHandoff, Store};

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

#[async_trait]
impl RepairRepository for Store {
    async fn record_attempt(
        &self,
        loop_id: &str,
        iteration: i64,
        command: &str,
        outcome: &str,
        failure_class: Option<&str>,
        detail: &str,
    ) -> Result<RepairAttempt> {
        Store::record_repair_attempt(
            self,
            loop_id,
            iteration,
            command,
            outcome,
            failure_class,
            detail,
        )
        .await
    }

    async fn list_attempts(&self, loop_id: &str, limit: usize) -> Result<Vec<RepairAttempt>> {
        Store::list_repair_attempts(self, loop_id, limit).await
    }

    async fn open_handoff(
        &self,
        loop_id: &str,
        reason: &str,
        summary: &str,
        attempts: i64,
    ) -> Result<RepairHandoff> {
        Store::open_repair_handoff(self, loop_id, reason, summary, attempts).await
    }

    async fn list_handoffs(
        &self,
        state_filter: Option<&str>,
        limit: usize,
    ) -> Result<Vec<RepairHandoff>> {
        Store::list_repair_handoffs(self, state_filter, limit).await
    }

    async fn resolve_handoff(
        &self,
        id: &str,
        owner_id: &str,
        resolution: &str,
    ) -> Result<Option<RepairHandoff>> {
        Store::resolve_repair_handoff(self, id, owner_id, resolution).await
    }
}
