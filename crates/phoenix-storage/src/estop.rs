//! The emergency stop sentinel.
//!
//! Cancelling a run stops the work that is already in flight. The sentinel stops the
//! work that has not started: while one is active, no new run begins. It is stored
//! rather than held in memory, because the moment a sentinel is most needed is the
//! moment somebody is restarting the process.

use phoenix_core::{PhoenixError, Result};
use rusqlite::{Row, params};

/// The scope of a sentinel.
pub const SCOPE_GLOBAL: &str = "global";

/// The scope of a sentinel that pauses one owner.
pub const SCOPE_OWNER: &str = "owner";

/// The state of a sentinel that is holding.
pub const STATE_ACTIVE: &str = "active";

/// The state of a sentinel that was released.
pub const STATE_CLEARED: &str = "cleared";

/// The column list every read uses, so the two cannot drift.
const ESTOP_COLUMNS: &str =
    "id, scope, reason, raised_by, state, created_at, cleared_at, cleared_by, note";

/// One emergency stop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Estop {
    /// The sentinel's identifier.
    pub id: String,
    /// The scope: `global` or `owner`.
    pub scope: String,
    /// Why it was raised.
    pub reason: String,
    /// Who raised it.
    pub raised_by: String,
    /// `active` or `cleared`.
    pub state: String,
    /// When it was raised.
    pub created_at: String,
    /// When it was released.
    pub cleared_at: Option<String>,
    /// Who released it.
    pub cleared_by: Option<String>,
    /// The note left when it was released.
    pub note: Option<String>,
}

impl Estop {
    /// Whether the sentinel is holding.
    pub fn is_active(&self) -> bool {
        self.state == STATE_ACTIVE
    }
}

/// Read one row.
fn estop_row(row: &Row<'_>) -> rusqlite::Result<Estop> {
    Ok(Estop {
        id: row.get(0)?,
        scope: row.get(1)?,
        reason: row.get(2)?,
        raised_by: row.get(3)?,
        state: row.get(4)?,
        created_at: row.get(5)?,
        cleared_at: row.get(6)?,
        cleared_by: row.get(7)?,
        note: row.get(8)?,
    })
}

impl crate::Store {
    /// Raise the sentinel.
    ///
    /// Raising the sentinel twice for the same scope is a refusal, not a second row:
    /// two active global sentinels would make the question "why is the work paused"
    /// have two answers. The existing sentinel is returned so the caller can show it.
    pub async fn raise_estop(&self, scope: &str, reason: &str, raised_by: &str) -> Result<Estop> {
        let scope = scope.trim();
        if scope != SCOPE_GLOBAL && scope != SCOPE_OWNER {
            return Err(PhoenixError::Invalid(format!(
                "an emergency stop scope must be `{SCOPE_GLOBAL}` or `{SCOPE_OWNER}`"
            )));
        }
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(PhoenixError::Invalid(
                "an emergency stop needs a reason: without one nobody can tell whether it is still needed".into(),
            ));
        }
        if reason.len() > 2_000 {
            return Err(PhoenixError::Invalid(
                "an emergency stop reason must be at most 2000 bytes".into(),
            ));
        }
        if let Some(existing) = self.active_estop(scope).await? {
            return Ok(existing);
        }
        let id = phoenix_core::EventId::new().to_string();
        let created_at = chrono::Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        let stored_id = id.clone();
        let stored_scope = scope.to_string();
        let stored_reason = reason.to_string();
        let stored_raised_by = raised_by.trim().to_string();
        let stored_created_at = created_at.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO estops (id, scope, reason, raised_by, state, created_at) VALUES (?1, ?2, ?3, ?4, 'active', ?5)",
                        params![
                            stored_id,
                            stored_scope,
                            stored_reason,
                            stored_raised_by,
                            stored_created_at,
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(Estop {
            id,
            scope: scope.to_string(),
            reason: reason.to_string(),
            raised_by: raised_by.trim().to_string(),
            state: STATE_ACTIVE.to_string(),
            created_at,
            cleared_at: None,
            cleared_by: None,
            note: None,
        })
    }

    /// The sentinel that is holding for a scope, if there is one.
    pub async fn active_estop(&self, scope: &str) -> Result<Option<Estop>> {
        let pool = self.pool.clone();
        let scope = scope.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {ESTOP_COLUMNS} FROM estops WHERE scope = ?1 AND state = 'active' ORDER BY created_at DESC, rowid DESC LIMIT 1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut rows = statement
                    .query(params![scope])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                match rows
                    .next()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                {
                    Some(row) => Ok(Some(
                        estop_row(row).map_err(|error| PhoenixError::Storage(error.to_string()))?,
                    )),
                    None => Ok(None),
                }
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The global sentinel, if one is holding.
    ///
    /// This is the check every run makes before it starts.
    pub async fn global_estop(&self) -> Result<Option<Estop>> {
        self.active_estop(SCOPE_GLOBAL).await
    }

    /// Whether the global sentinel is holding.
    pub async fn is_estopped(&self) -> Result<bool> {
        Ok(self.global_estop().await?.is_some())
    }

    /// Release a sentinel.
    ///
    /// Releasing a sentinel that is not holding is a refusal with nothing to release,
    /// not a silent success: the caller asked for something that is not there.
    pub async fn clear_estop(
        &self,
        id: &str,
        cleared_by: &str,
        note: Option<&str>,
    ) -> Result<Option<Estop>> {
        if let Some(note) = note {
            if note.len() > 2_000 {
                return Err(PhoenixError::Invalid(
                    "the release note must be at most 2000 bytes".into(),
                ));
            }
        }
        let pool = self.pool.clone();
        let id = id.to_string();
        let cleared_by = cleared_by.trim().to_string();
        let note = note.map(|value| value.to_string());
        let cleared_at = chrono::Utc::now().to_rfc3339();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE estops SET state = 'cleared', cleared_at = ?2, cleared_by = ?3, note = ?4 WHERE id = ?1 AND state = 'active'",
                        params![id, cleared_at, cleared_by, note],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if changed == 0 {
                    return Ok(None);
                }
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {ESTOP_COLUMNS} FROM estops WHERE id = ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut rows = statement
                    .query(params![id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                match rows
                    .next()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                {
                    Some(row) => Ok(Some(
                        estop_row(row).map_err(|error| PhoenixError::Storage(error.to_string()))?,
                    )),
                    None => Ok(None),
                }
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The sentinels, newest first.
    pub async fn list_estops(&self, limit: usize) -> Result<Vec<Estop>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {ESTOP_COLUMNS} FROM estops ORDER BY created_at DESC, rowid DESC LIMIT ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![limit.clamp(1, 500) as i64], estop_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn the_sentinel_holds_until_it_is_released() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("estop.db")).unwrap();
        assert!(!store.is_estopped().await.unwrap());
        let raised = store
            .raise_estop(
                SCOPE_GLOBAL,
                "a dependency is writing to the disk",
                "operator",
            )
            .await
            .unwrap();
        assert!(raised.is_active());
        assert!(store.is_estopped().await.unwrap());
        let released = store
            .clear_estop(&raised.id, "operator", Some("the disk is quiet again"))
            .await
            .unwrap()
            .expect("the sentinel is there to release");
        assert_eq!(released.state, STATE_CLEARED);
        assert!(!store.is_estopped().await.unwrap());
    }

    #[tokio::test]
    async fn a_second_raise_returns_the_sentinel_that_is_already_holding() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("estop.db")).unwrap();
        let first = store
            .raise_estop(SCOPE_GLOBAL, "first reason", "operator")
            .await
            .unwrap();
        let second = store
            .raise_estop(SCOPE_GLOBAL, "second reason", "operator")
            .await
            .unwrap();
        assert_eq!(first.id, second.id);
        assert_eq!(second.reason, "first reason");
        assert_eq!(store.list_estops(10).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_sentinel_without_a_reason_is_refused() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("estop.db")).unwrap();
        assert!(
            store
                .raise_estop(SCOPE_GLOBAL, "  ", "operator")
                .await
                .is_err()
        );
    }
}
