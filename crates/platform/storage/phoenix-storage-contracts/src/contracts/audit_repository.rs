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

    /// Owner-scoped variants are REQUIRED: a default that forwards to an
    /// unscoped method would silently reintroduce cross-tenant reads.
    /// Every implementor must filter by `owner_id`.
    async fn list_after_for_owner(
        &self,
        owner_id: &str,
        after: i64,
        limit: usize,
        kind: Option<AuditKind>,
    ) -> Result<Vec<AuditRow>>;
    async fn list_recent_for_owner(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> Result<Vec<AuditRow>>;
    async fn latest_cursor_for_owner(&self, owner_id: &str) -> Result<i64>;
    async fn get_for_owner(&self, owner_id: &str, id: &str) -> Result<Option<AuditRow>>;
}
