//! Owner-scoped operator notifications and delivery preferences repository.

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
