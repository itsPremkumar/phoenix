//! Operations storage: notifications, notification preferences, benchmark results and pending
//! credential requests.

use phoenix_core::{PhoenixError, Result};
use rusqlite::{params, OptionalExtension};

use crate::store::Store;

/// A notification in the operator's inbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationRow {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub body: Option<String>,
    pub subject: String,
    /// `unread` or `read`.
    pub state: String,
    pub read_at: Option<String>,
    pub created_at: String,
}

/// A notification preference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationPreferenceRow {
    pub kind: String,
    pub enabled: bool,
    pub channel: String,
    pub updated_at: String,
}

/// A benchmark result.
#[derive(Debug, Clone, PartialEq)]
pub struct BenchmarkResultRow {
    pub id: String,
    pub suite: String,
    pub score: f64,
    pub cases: String,
    pub passed: i64,
    pub failed: i64,
    pub created_at: String,
}

/// A pending credential request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CredentialRequestRow {
    pub id: String,
    pub provider: String,
    pub name: String,
    pub reason: Option<String>,
    /// `pending`, `supplied` or `cleared`.
    pub state: String,
    pub created_at: String,
    pub resolved_at: Option<String>,
}

impl Store {
    /// Insert a notification.
    pub async fn insert_notification(&self, row: &NotificationRow) -> Result<()> {
        let pool = self.pool.clone();
        let row = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO notifications(id, kind, title, body, subject, state, read_at,
                                            created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        row.id,
                        row.kind,
                        row.title,
                        row.body,
                        row.subject,
                        row.state,
                        row.read_at,
                        row.created_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List notifications, newest first.
    pub async fn list_notifications(
        &self,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<NotificationRow>> {
        let pool = self.pool.clone();
        let state = state.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, kind, title, body, subject, state, read_at, created_at
                         FROM notifications
                         WHERE (?1 IS NULL OR state = ?1)
                         ORDER BY created_at DESC LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![state, limit as i64], |row| {
                        Ok(NotificationRow {
                            id: row.get(0)?,
                            kind: row.get(1)?,
                            title: row.get(2)?,
                            body: row.get(3)?,
                            subject: row.get(4)?,
                            state: row.get(5)?,
                            read_at: row.get(6)?,
                            created_at: row.get(7)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Mark a notification read.
    pub async fn read_notification(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE notifications SET state = 'read', read_at = datetime('now')
                         WHERE id = ?1 AND state = 'unread'",
                        params![id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Mark every notification read.
    pub async fn read_all_notifications(&self) -> Result<usize> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE notifications SET state = 'read', read_at = datetime('now')
                         WHERE state = 'unread'",
                        [],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Count the unread notifications.
    pub async fn count_unread_notifications(&self) -> Result<usize> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let count: i64 = conn
                    .query_row(
                        "SELECT COUNT(*) FROM notifications WHERE state = 'unread'",
                        [],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(count as usize)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Read the notification preferences.
    pub async fn list_notification_preferences(
        &self,
    ) -> Result<Vec<NotificationPreferenceRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT kind, enabled, channel, updated_at
                         FROM notification_preferences ORDER BY kind ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map([], |row| {
                        Ok(NotificationPreferenceRow {
                            kind: row.get(0)?,
                            enabled: row.get::<_, i64>(1)? != 0,
                            channel: row.get(2)?,
                            updated_at: row.get(3)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Set a notification preference.
    pub async fn set_notification_preference(
        &self,
        kind: &str,
        enabled: bool,
        channel: &str,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let kind = kind.to_string();
        let channel = channel.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO notification_preferences(kind, enabled, channel, updated_at)
                     VALUES (?1, ?2, ?3, datetime('now'))
                     ON CONFLICT(kind) DO UPDATE SET
                        enabled = excluded.enabled, channel = excluded.channel,
                        updated_at = datetime('now')",
                    params![kind, i64::from(enabled), channel],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record a benchmark result.
    pub async fn insert_benchmark_result(&self, row: &BenchmarkResultRow) -> Result<()> {
        let pool = self.pool.clone();
        let row = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO benchmark_results(id, suite, score, cases, passed, failed,
                                                   created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        row.id,
                        row.suite,
                        row.score,
                        row.cases,
                        row.passed,
                        row.failed,
                        row.created_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List benchmark results, optionally for one suite.
    pub async fn list_benchmark_results(
        &self,
        suite: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BenchmarkResultRow>> {
        let pool = self.pool.clone();
        let suite = suite.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, suite, score, cases, passed, failed, created_at
                         FROM benchmark_results
                         WHERE (?1 IS NULL OR suite = ?1)
                         ORDER BY created_at DESC LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![suite, limit as i64], |row| {
                        Ok(BenchmarkResultRow {
                            id: row.get(0)?,
                            suite: row.get(1)?,
                            score: row.get(2)?,
                            cases: row.get(3)?,
                            passed: row.get(4)?,
                            failed: row.get(5)?,
                            created_at: row.get(6)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Insert a credential request.
    pub async fn insert_credential_request(&self, row: &CredentialRequestRow) -> Result<()> {
        let pool = self.pool.clone();
        let row = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO credential_requests(id, provider, name, reason, state, created_at,
                                                    resolved_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        row.id,
                        row.provider,
                        row.name,
                        row.reason,
                        row.state,
                        row.created_at,
                        row.resolved_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List the credential requests.
    pub async fn list_credential_requests(&self) -> Result<Vec<CredentialRequestRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, provider, name, reason, state, created_at, resolved_at
                         FROM credential_requests ORDER BY created_at ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map([], |row| {
                        Ok(CredentialRequestRow {
                            id: row.get(0)?,
                            provider: row.get(1)?,
                            name: row.get(2)?,
                            reason: row.get(3)?,
                            state: row.get(4)?,
                            created_at: row.get(5)?,
                            resolved_at: row.get(6)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Resolve a credential request.
    pub async fn resolve_credential_request(&self, id: &str, state: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let state = state.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE credential_requests SET state = ?2, resolved_at = datetime('now')
                         WHERE id = ?1 AND state = 'pending'",
                        params![id, state],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}
