//! Owner-scoped notification and notification-preference storage contract.

use async_trait::async_trait;
use phoenix_core::Result;
use std::sync::Arc;

use crate::{NotificationPreferenceRow, NotificationRow, Store};

/// Persistence contract for an operator's notification inbox and preferences.
#[async_trait]
pub trait NotificationRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn NotificationRepository>;

    async fn insert_notification(&self, row: &NotificationRow) -> Result<()>;
    async fn list_notifications(
        &self,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<NotificationRow>>;
    async fn read_notification(&self, id: &str) -> Result<bool>;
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

/// Compatibility adapter for the legacy single-operator SQLite store.
///
/// SQLite's existing notification tables have no owner column, so this adapter
/// intentionally preserves their legacy global behavior. New SurrealDB storage
/// enforces the owner attached through `scoped_to`.
#[async_trait]
impl NotificationRepository for Store {
    fn scoped_to(&self, _owner_id: &str) -> Arc<dyn NotificationRepository> {
        Arc::new(self.clone())
    }

    async fn insert_notification(&self, row: &NotificationRow) -> Result<()> {
        Store::insert_notification(self, row).await
    }

    async fn list_notifications(
        &self,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<NotificationRow>> {
        Store::list_notifications(self, state, limit).await
    }

    async fn read_notification(&self, id: &str) -> Result<bool> {
        Store::read_notification(self, id).await
    }

    async fn read_all_notifications(&self) -> Result<usize> {
        Store::read_all_notifications(self).await
    }

    async fn count_unread_notifications(&self) -> Result<usize> {
        Store::count_unread_notifications(self).await
    }

    async fn list_notification_preferences(&self) -> Result<Vec<NotificationPreferenceRow>> {
        Store::list_notification_preferences(self).await
    }

    async fn set_notification_preference(
        &self,
        kind: &str,
        enabled: bool,
        channel: &str,
    ) -> Result<()> {
        Store::set_notification_preference(self, kind, enabled, channel).await
    }
}
