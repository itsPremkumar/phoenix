//! Project repository over `brain_project`.

use surrealdb::types::SurrealValue;
use uuid::Uuid;

use crate::shim::db::models::{Project, Session};
use crate::shim::db::repository::session::SessionRow;
use crate::shim::db::repository::{encode_time, parse_time};
use crate::shim::db::store::{optional, value, BrainStore};

/// The engine row for one project (string timestamps).
#[derive(SurrealValue)]
struct ProjectRow {
    record_id: String,
    name: String,
    description: Option<String>,
    repo_remote: Option<String>,
    created_at: String,
    updated_at: String,
}

impl ProjectRow {
    fn into_model(self) -> Project {
        Project {
            id: Uuid::parse_str(&self.record_id).unwrap_or_else(|_| Uuid::new_v4()),
            name: self.name,
            description: self.description,
            repo_remote: self.repo_remote,
            created_at: parse_time(&self.created_at),
            updated_at: parse_time(&self.updated_at),
        }
    }
}

/// Reads and writes for `brain_project` and the session→project assignment.
pub struct ProjectRepository {
    pool: BrainStore,
}

impl ProjectRepository {
    pub fn new(pool: BrainStore) -> Self {
        Self { pool }
    }

    /// Insert a project row.
    pub async fn create(&self, project: &Project) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "UPSERT type::record('brain_project', $record_id) CONTENT \
                 { record_id: $record_id, name: $name, description: $description, \
                 repo_remote: $repo_remote, created_at: $created_at, \
                 updated_at: $updated_at };",
            )
            .bind(("record_id", value(project.id.to_string())))
            .bind(("name", value(project.name.clone())))
            .bind(("description", optional(project.description.clone())))
            .bind(("repo_remote", optional(project.repo_remote.clone())))
            .bind(("created_at", value(encode_time(project.created_at))))
            .bind(("updated_at", value(encode_time(project.updated_at))))
            .await
            .map_err(|e| format!("project create failed: {e}"))?
            .check()
            .map_err(|e| format!("project create failed: {e}"))?;
        Ok(())
    }

    /// One project by id, if present.
    pub async fn find_by_id(&self, id: Uuid) -> Result<Option<Project>, String> {
        let mut response = self
            .pool
            .db()
            .query("SELECT * FROM brain_project WHERE record_id = $id LIMIT 1;")
            .bind(("id", value(id.to_string())))
            .await
            .map_err(|e| format!("project query failed: {e}"))?
            .check()
            .map_err(|e| format!("project query failed: {e}"))?;
        let rows: Vec<ProjectRow> = response
            .take(0)
            .map_err(|e| format!("project decode failed: {e}"))?;
        Ok(rows.into_iter().map(ProjectRow::into_model).next())
    }

    /// The project with exactly this name, if any.
    pub async fn find_by_name(&self, name: &str) -> Result<Option<Project>, String> {
        let mut response = self
            .pool
            .db()
            .query("SELECT * FROM brain_project WHERE name = $name LIMIT 1;")
            .bind(("name", value(name.to_string())))
            .await
            .map_err(|e| format!("project query failed: {e}"))?
            .check()
            .map_err(|e| format!("project query failed: {e}"))?;
        let rows: Vec<ProjectRow> = response
            .take(0)
            .map_err(|e| format!("project decode failed: {e}"))?;
        Ok(rows.into_iter().map(ProjectRow::into_model).next())
    }

    /// Every project, newest first.
    pub async fn list_all(&self) -> Result<Vec<Project>, String> {
        let mut response = self
            .pool
            .db()
            .query("SELECT * FROM brain_project ORDER BY created_at DESC;")
            .await
            .map_err(|e| format!("project query failed: {e}"))?
            .check()
            .map_err(|e| format!("project query failed: {e}"))?;
        let rows: Vec<ProjectRow> = response
            .take(0)
            .map_err(|e| format!("project decode failed: {e}"))?;
        Ok(rows.into_iter().map(ProjectRow::into_model).collect())
    }

    /// Persist every field of the given project.
    pub async fn update(&self, project: &Project) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "UPDATE type::record('brain_project', $record_id) SET \
                 name: $name, description: $description, repo_remote: $repo_remote, \
                 updated_at: $updated_at;",
            )
            .bind(("record_id", value(project.id.to_string())))
            .bind(("name", value(project.name.clone())))
            .bind(("description", optional(project.description.clone())))
            .bind(("repo_remote", optional(project.repo_remote.clone())))
            .bind(("updated_at", value(encode_time(project.updated_at))))
            .await
            .map_err(|e| format!("project update failed: {e}"))?
            .check()
            .map_err(|e| format!("project update failed: {e}"))?;
        Ok(())
    }

    /// Delete the project row. Sessions keep their `project_id` — history
    /// is not silently reassigned by a deletion.
    pub async fn delete(&self, id: Uuid) -> Result<(), String> {
        self.pool
            .db()
            .query("DELETE FROM brain_project WHERE record_id = $id;")
            .bind(("id", value(id.to_string())))
            .await
            .map_err(|e| format!("project delete failed: {e}"))?
            .check()
            .map_err(|e| format!("project delete failed: {e}"))?;
        Ok(())
    }

    /// Assign a session to a project.
    pub async fn assign_session(
        &self,
        session_id: Uuid,
        project_id: Uuid,
    ) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "UPDATE brain_session SET project_id = $project, updated_at = $now \
                 WHERE record_id = $id;",
            )
            .bind(("id", value(session_id.to_string())))
            .bind(("project", value(project_id.to_string())))
            .bind(("now", value(encode_time(chrono::Utc::now()))))
            .await
            .map_err(|e| format!("session assignment failed: {e}"))?
            .check()
            .map_err(|e| format!("session assignment failed: {e}"))?;
        Ok(())
    }

    /// Clear a session's project assignment.
    pub async fn unassign_session(&self, session_id: Uuid) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "UPDATE brain_session SET project_id = NONE, updated_at = $now \
                 WHERE record_id = $id;",
            )
            .bind(("id", value(session_id.to_string())))
            .bind(("now", value(encode_time(chrono::Utc::now()))))
            .await
            .map_err(|e| format!("session assignment failed: {e}"))?
            .check()
            .map_err(|e| format!("session assignment failed: {e}"))?;
        Ok(())
    }

    /// Set the repository remote only when the project has none yet.
    pub async fn set_repo_remote_if_none(
        &self,
        id: Uuid,
        remote: &str,
    ) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "UPDATE brain_project SET repo_remote = $remote, updated_at = $now \
                 WHERE record_id = $id AND repo_remote IS NONE;",
            )
            .bind(("id", value(id.to_string())))
            .bind(("remote", value(remote.to_string())))
            .bind(("now", value(encode_time(chrono::Utc::now()))))
            .await
            .map_err(|e| format!("project remote update failed: {e}"))?
            .check()
            .map_err(|e| format!("project remote update failed: {e}"))?;
        Ok(())
    }

    /// Sessions assigned to a project, newest first.
    pub async fn find_sessions_by_project(
        &self,
        project_id: Uuid,
    ) -> Result<Vec<Session>, String> {
        let mut response = self
            .pool
            .db()
            .query(
                "SELECT * FROM brain_session WHERE project_id = $project \
                 ORDER BY created_at DESC;",
            )
            .bind(("project", value(project_id.to_string())))
            .await
            .map_err(|e| format!("session query failed: {e}"))?
            .check()
            .map_err(|e| format!("session query failed: {e}"))?;
        let rows: Vec<SessionRow> = response
            .take(0)
            .map_err(|e| format!("session decode failed: {e}"))?;
        Ok(rows.into_iter().map(SessionRow::into_model).collect())
    }

    /// Sessions with no project assignment, newest first.
    pub async fn find_unassigned_sessions(&self) -> Result<Vec<Session>, String> {
        let mut response = self
            .pool
            .db()
            .query(
                "SELECT * FROM brain_session WHERE project_id IS NONE \
                 ORDER BY created_at DESC;",
            )
            .await
            .map_err(|e| format!("session query failed: {e}"))?
            .check()
            .map_err(|e| format!("session query failed: {e}"))?;
        let rows: Vec<SessionRow> = response
            .take(0)
            .map_err(|e| format!("session decode failed: {e}"))?;
        Ok(rows.into_iter().map(SessionRow::into_model).collect())
    }

    /// How many sessions belong to the project.
    pub async fn count_sessions(&self, project_id: Uuid) -> Result<i64, String> {
        self.count_related(
            "SELECT count() AS total FROM brain_session WHERE project_id = $id GROUP ALL;",
            project_id,
            "session count",
        )
        .await
    }

    /// How many tracked files the project's sessions hold.
    pub async fn count_files(&self, project_id: Uuid) -> Result<i64, String> {
        self.count_related(
            "SELECT count() AS total FROM brain_file WHERE session_id IN \
             (SELECT record_id FROM brain_session WHERE project_id = $id) GROUP ALL;",
            project_id,
            "file count",
        )
        .await
    }

    async fn count_related(
        &self,
        sql: &str,
        id: Uuid,
        what: &'static str,
    ) -> Result<i64, String> {
        #[derive(SurrealValue)]
        struct Count {
            total: i64,
        }
        let mut response = self
            .pool
            .db()
            .query(sql)
            .bind(("id", value(id.to_string())))
            .await
            .map_err(|e| format!("{what} failed: {e}"))?
            .check()
            .map_err(|e| format!("{what} failed: {e}"))?;
        let rows: Vec<Count> = response
            .take(0)
            .map_err(|e| format!("{what} decode failed: {e}"))?;
        Ok(rows.first().map(|c| c.total).unwrap_or(0))
    }
}
