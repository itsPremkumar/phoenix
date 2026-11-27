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

    /// Owner-scoped variants. The defaults forward to the historical
    /// unscoped methods so out-of-tree callers keep compiling, but typed
    /// repositories filter by `owner_id`. Callers that serve a tenant must
    /// use these methods so a cursor cannot jump into another owner's rows.
    async fn list_after_for_owner(
        &self,
        owner_id: &str,
        after: i64,
        limit: usize,
        kind: Option<AuditKind>,
    ) -> Result<Vec<AuditRow>> {
        let _ = owner_id;
        self.list_after(after, limit, kind).await
    }
    async fn list_recent_for_owner(&self, owner_id: &str, limit: usize) -> Result<Vec<AuditRow>> {
        let _ = owner_id;
        self.list_recent(limit).await
    }
    async fn latest_cursor_for_owner(&self, owner_id: &str) -> Result<i64> {
        let _ = owner_id;
        self.latest_cursor().await
    }
    async fn get_for_owner(&self, owner_id: &str, id: &str) -> Result<Option<AuditRow>> {
        let _ = owner_id;
        self.get(id).await
    }
}
