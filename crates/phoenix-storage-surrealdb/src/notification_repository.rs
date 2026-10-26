//! Owner-scoped SurrealDB storage for operator notifications and preferences.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage::{NotificationPreferenceRow, NotificationRepository, NotificationRow};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use surrealdb::types::{RecordId, SurrealValue};

use crate::{engine::value, SurrealCoreStore};

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct NotificationRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    kind: String,
    title: String,
    body: Option<String>,
    subject: String,
    state: String,
    read_at: Option<String>,
    created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct NotificationPreferenceRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    kind: String,
    enabled: bool,
    channel: String,
    updated_at: String,
}

#[derive(Clone)]
pub struct SurrealNotificationRepository {
    core: SurrealCoreStore,
    owner_id: String,
}

impl SurrealNotificationRepository {
    pub fn new(core: SurrealCoreStore, owner_id: impl Into<String>) -> Self {
        Self {
            core,
            owner_id: owner_id.into(),
        }
    }

    fn storage(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    fn notification_row(record: NotificationRecord) -> NotificationRow {
        NotificationRow {
            id: record.record_id,
            kind: record.kind,
            title: record.title,
            body: record.body,
            subject: record.subject,
            state: record.state,
            read_at: record.read_at,
            created_at: record.created_at,
        }
    }

    fn preference_row(record: NotificationPreferenceRecord) -> NotificationPreferenceRow {
        NotificationPreferenceRow {
            kind: record.kind,
            enabled: record.enabled,
            channel: record.channel,
            updated_at: record.updated_at,
        }
    }

    fn record_key(owner: &str, key: &str) -> String {
        // The database record id is opaque to the caller. Keeping the owner in the
        // key prevents two tenants with the same client-supplied id from colliding.
        format!("{owner}|{key}")
    }
}

#[async_trait]
impl NotificationRepository for SurrealNotificationRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn NotificationRepository> {
        Arc::new(Self::new(self.core.clone(), owner_id))
    }

    async fn insert_notification(&self, row: &NotificationRow) -> Result<()> {
        let record_key = Self::record_key(&self.owner_id, &row.id);
        let record = NotificationRecord {
            id: RecordId::new("ops_notification", record_key.as_str()),
            record_id: row.id.clone(),
            owner_id: self.owner_id.clone(),
            kind: row.kind.clone(),
            title: row.title.clone(),
            body: row.body.clone(),
            subject: row.subject.clone(),
            state: row.state.clone(),
            read_at: row.read_at.clone(),
            created_at: row.created_at.clone(),
        };
        let _: Option<NotificationRecord> = self
            .core
            .engine()
            .db()
            .create(record.id.clone())
            .content(record)
            .await
            .map_err(Self::storage)?;
        Ok(())
    }

    async fn list_notifications(
        &self,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<NotificationRow>> {
        let (sql, bindings) = if let Some(state) = state {
            (
                "SELECT * FROM ops_notification WHERE owner_id = $owner AND state = $state ORDER BY created_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("state", value(state.to_string())),
                    ("limit", value(limit.clamp(1, 1000) as i64)),
                ],
            )
        } else {
            (
                "SELECT * FROM ops_notification WHERE owner_id = $owner ORDER BY created_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("limit", value(limit.clamp(1, 1000) as i64)),
                ],
            )
        };
        let records: Vec<NotificationRecord> = self
            .core
            .engine()
            .query_with(sql, bindings)
            .await
            .map_err(Self::storage)?;
        Ok(records.into_iter().map(Self::notification_row).collect())
    }

    async fn read_notification(&self, id: &str) -> Result<bool> {
        let records: Vec<NotificationRecord> = self
            .core
            .engine()
            .query_with(
                "UPDATE ops_notification SET state = 'read', read_at = $read_at WHERE owner_id = $owner AND record_id = $record_id AND state = 'unread' RETURN AFTER;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("record_id", value(id.to_string())),
                    ("read_at", value(chrono::Utc::now().to_rfc3339())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(!records.is_empty())
    }

    async fn read_all_notifications(&self) -> Result<usize> {
        let records: Vec<NotificationRecord> = self
            .core
            .engine()
            .query_with(
                "UPDATE ops_notification SET state = 'read', read_at = $read_at WHERE owner_id = $owner AND state = 'unread' RETURN AFTER;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("read_at", value(chrono::Utc::now().to_rfc3339())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(records.len())
    }

    async fn count_unread_notifications(&self) -> Result<usize> {
        let records: Vec<CountRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT count() AS count FROM ops_notification WHERE owner_id = $owner AND state = 'unread' GROUP ALL;",
                vec![("owner", value(self.owner_id.clone()))],
            )
            .await
            .map_err(Self::storage)?;
        Ok(records.first().and_then(|record| record.count).unwrap_or(0) as usize)
    }

    async fn list_notification_preferences(&self) -> Result<Vec<NotificationPreferenceRow>> {
        let records: Vec<NotificationPreferenceRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM ops_notification_preference WHERE owner_id = $owner ORDER BY kind ASC;",
                vec![("owner", value(self.owner_id.clone()))],
            )
            .await
            .map_err(Self::storage)?;
        Ok(records.into_iter().map(Self::preference_row).collect())
    }

    async fn set_notification_preference(
        &self,
        kind: &str,
        enabled: bool,
        channel: &str,
    ) -> Result<()> {
        let record_key = Self::record_key(&self.owner_id, kind);
        let record = NotificationPreferenceRecord {
            id: RecordId::new("ops_notification_preference", record_key.as_str()),
            record_id: kind.to_string(),
            owner_id: self.owner_id.clone(),
            kind: kind.to_string(),
            enabled,
            channel: channel.to_string(),
            updated_at: chrono::Utc::now().to_rfc3339(),
        };
        let _: Option<NotificationPreferenceRecord> = self
            .core
            .engine()
            .db()
            .upsert(record.id.clone())
            .content(record)
            .await
            .map_err(Self::storage)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct CountRecord {
    count: Option<i64>,
}
