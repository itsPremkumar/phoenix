//! The per-user capability overrides.
//!
//! An override says what *this user* is allowed to do with a capability. It is stored
//! per owner and per capability, so there is exactly one override per pair and a second
//! write replaces the first.
//!
//! The override can only ever **narrow**. The operator's gate matrix is the ceiling; an
//! override may forbid a capability for one user, or grant one the operator has
//! already allowed, but it can never permit something the operator forbids. That
//! property is enforced at the point of use rather than at the point of write, because
//! the operator's policy can change under an override that was written earlier.

use phoenix_core::{PhoenixError, Result};
use rusqlite::{OptionalExtension, Row, params};

/// One stored override.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolPermissionRow {
    /// The stable identifier.
    pub id: String,
    /// The user the override belongs to.
    pub owner_id: String,
    /// The capability the override covers.
    pub capability: String,
    /// The requirement the user installs.
    pub requirement: String,
    /// The exact call the override covers, when it covers one.
    pub fingerprint: Option<String>,
    /// When the override was made.
    pub created_at: String,
    /// When the override was last changed.
    pub updated_at: String,
}

const TOOL_PERMISSION_COLUMNS: &str =
    "id, owner_id, capability, requirement, fingerprint, created_at, updated_at";

fn tool_permission_row(row: &Row<'_>) -> rusqlite::Result<ToolPermissionRow> {
    Ok(ToolPermissionRow {
        id: row.get(0)?,
        owner_id: row.get(1)?,
        capability: row.get(2)?,
        requirement: row.get(3)?,
        fingerprint: row.get(4)?,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
    })
}

impl crate::Store {
    /// Record an override, replacing any previous one for the same owner and capability.
    pub async fn set_tool_permission(&self, row: &ToolPermissionRow) -> Result<()> {
        let pool = self.pool.clone();
        let row = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO tool_permission_overrides(id, owner_id, capability, requirement, fingerprint, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT(owner_id, capability) DO UPDATE SET id = excluded.id, requirement = excluded.requirement, fingerprint = excluded.fingerprint, updated_at = excluded.updated_at",
                        params![
                            row.id,
                            row.owner_id,
                            row.capability,
                            row.requirement,
                            row.fingerprint,
                            row.created_at,
                            row.updated_at,
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// One override.
    pub async fn get_tool_permission(
        &self,
        owner_id: &str,
        capability: &str,
    ) -> Result<Option<ToolPermissionRow>> {
        let pool = self.pool.clone();
        let owner_id = owner_id.to_string();
        let capability = capability.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .query_row(
                        &format!(
                            "SELECT {TOOL_PERMISSION_COLUMNS} FROM tool_permission_overrides \
                             WHERE owner_id = ?1 AND capability = ?2"
                        ),
                        params![owner_id, capability],
                        tool_permission_row,
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Every override for one user.
    pub async fn list_tool_permissions(&self, owner_id: &str) -> Result<Vec<ToolPermissionRow>> {
        let pool = self.pool.clone();
        let owner_id = owner_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {TOOL_PERMISSION_COLUMNS} FROM tool_permission_overrides \
                         WHERE owner_id = ?1 ORDER BY capability"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![owner_id], tool_permission_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Remove one override.
    pub async fn remove_tool_permission(&self, owner_id: &str, capability: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let owner_id = owner_id.to_string();
        let capability = capability.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let removed = connection
                    .execute(
                        "DELETE FROM tool_permission_overrides WHERE owner_id = ?1 AND capability = ?2",
                        params![owner_id, capability],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(removed > 0)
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

    fn row(owner: &str, capability: &str) -> ToolPermissionRow {
        ToolPermissionRow {
            id: format!("tpo_{owner}_{capability}"),
            owner_id: owner.to_string(),
            capability: capability.to_string(),
            requirement: "forbidden".to_string(),
            fingerprint: None,
            created_at: "2026-10-20T00:00:00Z".to_string(),
            updated_at: "2026-10-20T00:00:00Z".to_string(),
        }
    }

    #[tokio::test]
    async fn an_override_is_stored_and_read_back() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("p.db")).unwrap();
        store
            .set_tool_permission(&row("user-1", "shell_exec"))
            .await
            .unwrap();
        let stored = store
            .get_tool_permission("user-1", "shell_exec")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.requirement, "forbidden");
        assert_eq!(stored.owner_id, "user-1");
    }

    #[tokio::test]
    async fn a_second_override_replaces_the_first() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("p.db")).unwrap();
        store
            .set_tool_permission(&row("user-1", "shell_exec"))
            .await
            .unwrap();
        let mut second = row("user-1", "shell_exec");
        second.requirement = "ask".to_string();
        store.set_tool_permission(&second).await.unwrap();
        let stored = store
            .get_tool_permission("user-1", "shell_exec")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.requirement, "ask");
        assert_eq!(
            store.list_tool_permissions("user-1").await.unwrap().len(),
            1
        );
    }

    #[tokio::test]
    async fn an_override_belongs_to_one_user_only() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("p.db")).unwrap();
        store
            .set_tool_permission(&row("user-1", "shell_exec"))
            .await
            .unwrap();
        assert!(
            store
                .get_tool_permission("user-2", "shell_exec")
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            store.list_tool_permissions("user-2").await.unwrap().len(),
            0
        );
    }

    #[tokio::test]
    async fn an_override_is_removable() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("p.db")).unwrap();
        store
            .set_tool_permission(&row("user-1", "shell_exec"))
            .await
            .unwrap();
        assert!(
            store
                .remove_tool_permission("user-1", "shell_exec")
                .await
                .unwrap()
        );
        assert!(
            !store
                .remove_tool_permission("user-1", "shell_exec")
                .await
                .unwrap()
        );
    }
}
