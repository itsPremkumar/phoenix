//! The persistent project instructions.
//!
//! A project carries instructions that every turn of every attached thread reads. The
//! instructions are read owner-scoped: an instruction that names an owner is read only
//! for that owner's threads, and an instruction that names none is read for every
//! thread of the project.
//!
//! The instructions are guidance and not policy. They ride the request and carry no
//! tools and no permissions, so nothing written here can widen what the agent may do.

use phoenix_core::{PhoenixError, Result};
use rusqlite::{Row, params};

const INSTRUCTION_COLUMNS: &str = "id, project_id, owner_id, body, created_at, updated_at";

const THREAD_COLUMNS: &str = "project_id, thread_id, owner_id, created_at";

/// One instruction of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectInstructionRow {
    /// The instruction's identifier.
    pub id: String,
    /// The project the instruction belongs to.
    pub project_id: String,
    /// The owner the instruction is scoped to, when it is scoped to one.
    pub owner_id: Option<String>,
    /// The instruction itself.
    pub body: String,
    /// When it was written.
    pub created_at: String,
    /// When it was last changed.
    pub updated_at: Option<String>,
}

/// One thread a project is attached to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectThreadRow {
    /// The project.
    pub project_id: String,
    /// The thread.
    pub thread_id: String,
    /// The owner of the thread, recorded when it was attached.
    pub owner_id: Option<String>,
    /// When it was attached.
    pub created_at: String,
}

/// Read one instruction.
fn instruction_row(row: &Row<'_>) -> rusqlite::Result<ProjectInstructionRow> {
    Ok(ProjectInstructionRow {
        id: row.get(0)?,
        project_id: row.get(1)?,
        owner_id: row.get(2)?,
        body: row.get(3)?,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
    })
}

/// Read one attached thread.
fn thread_row(row: &Row<'_>) -> rusqlite::Result<ProjectThreadRow> {
    Ok(ProjectThreadRow {
        project_id: row.get(0)?,
        thread_id: row.get(1)?,
        owner_id: row.get(2)?,
        created_at: row.get(3)?,
    })
}

impl crate::Store {
    /// Write an instruction of a project.
    ///
    /// The instruction with the same identifier is replaced rather than accumulated: an
    /// instruction that is edited should not leave the old text behind.
    pub async fn upsert_project_instruction(
        &self,
        id: &str,
        project_id: &str,
        owner_id: Option<&str>,
        body: &str,
    ) -> Result<ProjectInstructionRow> {
        if id.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "a project instruction needs an identifier".into(),
            ));
        }
        if project_id.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "a project instruction needs a project".into(),
            ));
        }
        if body.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "a project instruction needs a body: an empty one says nothing".into(),
            ));
        }
        if body.len() > 16 * 1024 {
            return Err(PhoenixError::Invalid(
                "a project instruction must be at most 16 KiB".into(),
            ));
        }
        let created_at = chrono::Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        let stored_id = id.trim().to_string();
        let stored_project = project_id.trim().to_string();
        let stored_owner = owner_id.map(|value| value.trim().to_string());
        let stored_body = body.trim().to_string();
        let stored_created_at = created_at.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO project_instructions (id, project_id, owner_id, body, created_at) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT(id) DO UPDATE SET project_id = excluded.project_id, owner_id = excluded.owner_id, body = excluded.body, updated_at = excluded.created_at",
                        params![
                            stored_id,
                            stored_project,
                            stored_owner,
                            stored_body,
                            stored_created_at,
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(ProjectInstructionRow {
            id: id.trim().to_string(),
            project_id: project_id.trim().to_string(),
            owner_id: owner_id.map(|value| value.trim().to_string()),
            body: body.trim().to_string(),
            created_at,
            updated_at: None,
        })
    }

    /// The instructions of a project that an owner may read.
    ///
    /// An instruction with no owner is read for everyone; an instruction with an owner is
    /// read only for that owner.
    pub async fn list_project_instructions(
        &self,
        project_id: &str,
        owner_id: Option<&str>,
    ) -> Result<Vec<ProjectInstructionRow>> {
        let pool = self.pool.clone();
        let project_id = project_id.trim().to_string();
        let owner_id = owner_id.map(|value| value.trim().to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {INSTRUCTION_COLUMNS} FROM project_instructions WHERE project_id = ?1 AND (owner_id IS NULL OR owner_id = ?2) ORDER BY created_at ASC, rowid ASC"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![project_id, owner_id], instruction_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Remove an instruction.
    pub async fn remove_project_instruction(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let removed = connection
                    .execute(
                        "DELETE FROM project_instructions WHERE id = ?1",
                        params![id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(removed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Attach a thread to a project.
    pub async fn attach_project_thread(
        &self,
        project_id: &str,
        thread_id: &str,
        owner_id: Option<&str>,
    ) -> Result<ProjectThreadRow> {
        if project_id.trim().is_empty() || thread_id.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "attaching a thread needs a project and a thread".into(),
            ));
        }
        let created_at = chrono::Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        let stored_project = project_id.trim().to_string();
        let stored_thread = thread_id.trim().to_string();
        let stored_owner = owner_id.map(|value| value.trim().to_string());
        let stored_created_at = created_at.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO project_threads (project_id, thread_id, owner_id, created_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(project_id, thread_id) DO UPDATE SET owner_id = excluded.owner_id",
                        params![
                            stored_project,
                            stored_thread,
                            stored_owner,
                            stored_created_at,
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(ProjectThreadRow {
            project_id: project_id.trim().to_string(),
            thread_id: thread_id.trim().to_string(),
            owner_id: owner_id.map(|value| value.trim().to_string()),
            created_at,
        })
    }

    /// Detach a thread from a project.
    pub async fn detach_project_thread(&self, project_id: &str, thread_id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let project_id = project_id.trim().to_string();
        let thread_id = thread_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let removed = connection
                    .execute(
                        "DELETE FROM project_threads WHERE project_id = ?1 AND thread_id = ?2",
                        params![project_id, thread_id],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(removed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The threads a project is attached to.
    pub async fn list_project_threads(&self, project_id: &str) -> Result<Vec<ProjectThreadRow>> {
        let pool = self.pool.clone();
        let project_id = project_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {THREAD_COLUMNS} FROM project_threads WHERE project_id = ?1 ORDER BY created_at ASC, rowid ASC"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![project_id], thread_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The project a thread is attached to.
    pub async fn project_for_thread(&self, thread_id: &str) -> Result<Option<ProjectThreadRow>> {
        let pool = self.pool.clone();
        let thread_id = thread_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {THREAD_COLUMNS} FROM project_threads WHERE thread_id = ?1 ORDER BY created_at ASC LIMIT 1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut rows = statement
                    .query(params![thread_id])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                match rows
                    .next()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                {
                    Some(row) => Ok(Some(
                        thread_row(row).map_err(|error| PhoenixError::Storage(error.to_string()))?,
                    )),
                    None => Ok(None),
                }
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
    async fn an_instruction_is_read_only_by_its_owner() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("pi.db")).unwrap();
        store
            .upsert_project_instruction("i1", "p1", None, "the shared rule")
            .await
            .unwrap();
        store
            .upsert_project_instruction("i2", "p1", Some("alice"), "alice's rule")
            .await
            .unwrap();
        let for_alice = store
            .list_project_instructions("p1", Some("alice"))
            .await
            .unwrap();
        assert_eq!(for_alice.len(), 2);
        let for_bob = store
            .list_project_instructions("p1", Some("bob"))
            .await
            .unwrap();
        assert_eq!(for_bob.len(), 1);
        assert_eq!(for_bob[0].id, "i1");
    }

    #[tokio::test]
    async fn a_thread_is_attached_to_a_project() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("pi.db")).unwrap();
        store
            .attach_project_thread("p1", "t1", Some("alice"))
            .await
            .unwrap();
        let project = store.project_for_thread("t1").await.unwrap().unwrap();
        assert_eq!(project.project_id, "p1");
        assert_eq!(store.list_project_threads("p1").await.unwrap().len(), 1);
        assert!(store.detach_project_thread("p1", "t1").await.unwrap());
        assert!(store.project_for_thread("t1").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn an_empty_instruction_is_refused() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("pi.db")).unwrap();
        assert!(
            store
                .upsert_project_instruction("i1", "p1", None, "   ")
                .await
                .is_err()
        );
    }
}
