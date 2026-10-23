//! Backend-neutral read contract for the cursor-addressable audit stream.

use async_trait::async_trait;
use phoenix_core::{AuditEvent, AuditKind, Result};

use crate::{AuditRow, Store};

#[async_trait]
pub trait AuditReadRepository: Send + Sync {
    /// Append one complete event for the supplied storage owner. The SQLite
    /// audit table predates owner columns, so that adapter preserves its legacy
    /// globally cursor-addressable behavior; owner-aware backends must persist
    /// and enforce `owner_id`.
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

#[async_trait]
impl AuditReadRepository for Store {
    async fn append(&self, _owner_id: &str, event: &AuditEvent) -> Result<i64> {
        self.append_audit_event(event).await
    }

    async fn list_after(
        &self,
        after: i64,
        limit: usize,
        kind: Option<AuditKind>,
    ) -> Result<Vec<AuditRow>> {
        self.list_audit_events(after, limit, kind).await
    }

    async fn list_recent(&self, limit: usize) -> Result<Vec<AuditRow>> {
        self.list_recent_audit_events(limit).await
    }

    async fn latest_cursor(&self) -> Result<i64> {
        self.latest_audit_cursor().await
    }

    async fn get(&self, id: &str) -> Result<Option<AuditRow>> {
        self.get_audit_event(id).await
    }
}
