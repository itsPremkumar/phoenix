//! Installation audit append, cursor replay, and operator read contract.

use crate::AuditRow;
use async_trait::async_trait;
use phoenix_core::{AuditEvent, AuditKind, Result};

#[async_trait]
pub trait AuditReadRepository: Send + Sync {
    async fn append(&self, owner_id: &str, event: &AuditEvent) -> Result<i64>;
    async fn list_after(
        &self,
        after: i64,
        limit: usize,
        kind: Option<AuditKind>,
    ) -> Result<Vec<AuditRow>>;
    async fn list_recent(&self, limit: usize) -> Result<Vec<AuditRow>>;
    async fn latest_cursor(&self) -> Result<i64>;
    async fn get(&self, id: &str) -> Result<Option<AuditRow>>;
}
