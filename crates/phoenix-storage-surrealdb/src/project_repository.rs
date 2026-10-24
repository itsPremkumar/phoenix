//! Owner-scoped project CRUD persistence on SurrealDB.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage::{ProjectRepository, ProjectRow};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use surrealdb::types::{RecordId, SurrealValue};

use crate::{SurrealEngine, engine::value};

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct ProjectRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    name: String,
    description: Option<String>,
    constitution: String,
    phase: String,
    state: String,
    created_at: String,
    updated_at: Option<String>,
    archived_at: Option<String>,
}

impl ProjectRecord {
    fn from_row(row: &ProjectRow, owner_id: &str) -> Self {
        Self {
            id: RecordId::new("phoenix_project", row.id.as_str()),
            record_id: row.id.clone(),
            owner_id: owner_id.to_owned(),
            name: row.name.clone(),
            description: row.description.clone(),
            constitution: row.constitution.clone(),
            phase: row.phase.clone(),
            state: row.state.clone(),
            created_at: row.created_at.clone(),
            updated_at: row.updated_at.clone(),
            archived_at: row.archived_at.clone(),
        }
    }

    fn into_row(self) -> ProjectRow {
        ProjectRow {
            id: self.record_id,
            name: self.name,
            description: self.description,
            constitution: self.constitution,
            phase: self.phase,
            state: self.state,
            owner_id: Some(self.owner_id),
            created_at: self.created_at,
            updated_at: self.updated_at,
            archived_at: self.archived_at,
        }
    }
}

#[derive(Clone)]
pub struct SurrealProjectRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealProjectRepository {
    pub fn new(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self {
            engine,
            owner_id: owner_id.into(),
        }
    }

    fn storage(error: impl std::fmt::Display) -> PhoenixError {
        let message = error.to_string();
        if message.to_ascii_lowercase().contains("unique")
            || message.to_ascii_lowercase().contains("already exists")
        {
            PhoenixError::Invalid("a project with that name already exists".into())
        } else {
            PhoenixError::Storage(message)
        }
    }

    async fn get_record(&self, id: &str) -> Result<Option<ProjectRecord>> {
        let rows = self.engine.query_with(
            "SELECT * FROM phoenix_project WHERE record_id = $id AND owner_id = $owner LIMIT 1;",
            vec![("id", value(id)), ("owner", value(self.owner_id.clone()))],
        ).await.map_err(Self::storage)?;
        Ok(rows.into_iter().next())
    }
}

#[async_trait]
impl ProjectRepository for SurrealProjectRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ProjectRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id))
    }

    async fn create_project(&self, project: &ProjectRow) -> Result<()> {
        let record = ProjectRecord::from_row(project, &self.owner_id);
        let _: Option<ProjectRecord> = self
            .engine
            .db()
            .create(record.id.clone())
            .content(record)
            .await
            .map_err(Self::storage)?;
        Ok(())
    }

    async fn get_project(&self, id: &str) -> Result<Option<ProjectRow>> {
        Ok(self.get_record(id).await?.map(ProjectRecord::into_row))
    }

    async fn get_project_by_name(&self, name: &str) -> Result<Option<ProjectRow>> {
        let rows = self
            .engine
            .query_with(
                "SELECT * FROM phoenix_project WHERE name = $name AND owner_id = $owner LIMIT 1;",
                vec![
                    ("name", value(name)),
                    ("owner", value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().next().map(ProjectRecord::into_row))
    }

    async fn list_projects(&self, limit: usize) -> Result<Vec<ProjectRow>> {
        let limit = limit.min(10_000) as i64;
        let rows = self.engine.query_with(
            "SELECT * FROM phoenix_project WHERE owner_id = $owner ORDER BY created_at ASC LIMIT $limit;",
            vec![("owner", value(self.owner_id.clone())), ("limit", value(limit))],
        ).await.map_err(Self::storage)?;
        Ok(rows.into_iter().map(ProjectRecord::into_row).collect())
    }

    async fn update_project(
        &self,
        id: &str,
        name: Option<&str>,
        description: Option<&str>,
        constitution: Option<&str>,
        phase: Option<&str>,
        state: Option<&str>,
    ) -> Result<bool> {
        let Some(mut record) = self.get_record(id).await? else {
            return Ok(false);
        };
        if let Some(value) = name {
            record.name = value.to_owned();
        }
        if let Some(value) = description {
            record.description = Some(value.to_owned());
        }
        if let Some(value) = constitution {
            record.constitution = value.to_owned();
        }
        if let Some(value) = phase {
            record.phase = value.to_owned();
        }
        if let Some(value) = state {
            record.state = value.to_owned();
        }
        record.updated_at = Some(chrono::Utc::now().to_rfc3339());
        let _: Option<ProjectRecord> = self
            .engine
            .db()
            .upsert(record.id.clone())
            .content(record)
            .await
            .map_err(Self::storage)?;
        Ok(true)
    }

    async fn set_project_archived(&self, id: &str, archived: bool) -> Result<bool> {
        let Some(mut record) = self.get_record(id).await? else {
            return Ok(false);
        };
        record.state = if archived { "archived" } else { "active" }.to_owned();
        record.archived_at = archived.then(|| chrono::Utc::now().to_rfc3339());
        record.updated_at = Some(chrono::Utc::now().to_rfc3339());
        let _: Option<ProjectRecord> = self
            .engine
            .db()
            .upsert(record.id.clone())
            .content(record)
            .await
            .map_err(Self::storage)?;
        Ok(true)
    }
}
