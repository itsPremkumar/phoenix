use crate::{NotificationPreferenceRow, NotificationRow};
use async_trait::async_trait;
use phoenix_core::Result;
use std::sync::Arc;

#[async_trait]
pub trait NotificationRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn NotificationRepository>;
    async fn insert_notification(&self, row: &NotificationRow) -> Result<()>;
    async fn list_notifications(
        &self,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<NotificationRow>>;
    /// Mark one notification read. Returns `false` only when no such
    /// notification exists; an already-read row is a successful no-op that
    /// keeps its first `read_at`, so callers can retry safely.
    async fn read_notification(&self, id: &str) -> Result<bool>;
    /// Remove one notification. Returns `false` only when no such
    /// notification exists.
    async fn delete_notification(&self, id: &str) -> Result<bool>;
    async fn read_all_notifications(&self) -> Result<usize>;
    async fn count_unread_notifications(&self) -> Result<usize>;
    async fn list_notification_preferences(&self) -> Result<Vec<NotificationPreferenceRow>>;
    async fn set_notification_preference(
        &self,
        kind: &str,
        enabled: bool,
        channel: &str,
    ) -> Result<()>;
}
