//! Owner-scoped project persistence contract used by the project CRUD API.

use async_trait::async_trait;
use phoenix_core::Result;
use std::sync::Arc;

use crate::{ProjectRow, Store};

#[async_trait]
pub trait ProjectRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ProjectRepository>;
    async fn create_project(&self, project: &ProjectRow) -> Result<()>;
    async fn get_project(&self, id: &str) -> Result<Option<ProjectRow>>;
    async fn get_project_by_name(&self, name: &str) -> Result<Option<ProjectRow>>;
    async fn list_projects(&self, limit: usize) -> Result<Vec<ProjectRow>>;
    async fn update_project(
        &self,
        id: &str,
        name: Option<&str>,
        description: Option<&str>,
        constitution: Option<&str>,
        phase: Option<&str>,
        state: Option<&str>,
    ) -> Result<bool>;
    async fn set_project_archived(&self, id: &str, archived: bool) -> Result<bool>;
}

#[async_trait]
impl ProjectRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ProjectRepository> {
        Arc::new(ScopedSqliteProjectRepository {
            store: self.clone(),
            owner_id: owner_id.to_owned(),
        })
    }
    async fn create_project(&self, project: &ProjectRow) -> Result<()> {
        self.insert_project(project).await
    }
    async fn get_project(&self, id: &str) -> Result<Option<ProjectRow>> {
        Store::get_project(self, id).await
    }
    async fn get_project_by_name(&self, name: &str) -> Result<Option<ProjectRow>> {
        Store::get_project_by_name(self, name).await
    }
    async fn list_projects(&self, limit: usize) -> Result<Vec<ProjectRow>> {
        Store::list_projects(self, limit).await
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
        Store::update_project(self, id, name, description, constitution, phase, state).await
    }
    async fn set_project_archived(&self, id: &str, archived: bool) -> Result<bool> {
        Store::set_project_archived(self, id, archived).await
    }
}

struct ScopedSqliteProjectRepository {
    store: Store,
    owner_id: String,
}

impl ScopedSqliteProjectRepository {
    fn can_access(&self, project: &ProjectRow) -> bool {
        project.owner_id.as_deref() == Some(self.owner_id.as_str())
            || (project.owner_id.is_none() && self.owner_id == "local-user")
    }
}

#[async_trait]
impl ProjectRepository for ScopedSqliteProjectRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ProjectRepository> {
        Arc::new(Self {
            store: self.store.clone(),
            owner_id: owner_id.to_owned(),
        })
    }
    async fn create_project(&self, project: &ProjectRow) -> Result<()> {
        let mut project = project.clone();
        project.owner_id = Some(self.owner_id.clone());
        self.store.insert_project(&project).await
    }
    async fn get_project(&self, id: &str) -> Result<Option<ProjectRow>> {
        Ok(self
            .store
            .get_project(id)
            .await?
            .filter(|row| self.can_access(row)))
    }
    async fn get_project_by_name(&self, name: &str) -> Result<Option<ProjectRow>> {
        Ok(self
            .store
            .get_project_by_name(name)
            .await?
            .filter(|row| self.can_access(row)))
    }
    async fn list_projects(&self, limit: usize) -> Result<Vec<ProjectRow>> {
        let mut projects = self
            .store
            .list_projects(10_000)
            .await?
            .into_iter()
            .filter(|row| self.can_access(row))
            .collect::<Vec<_>>();
        projects.truncate(limit);
        Ok(projects)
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
        if self.get_project(id).await?.is_none() {
            return Ok(false);
        }
        self.store
            .update_project(id, name, description, constitution, phase, state)
            .await
    }
    async fn set_project_archived(&self, id: &str, archived: bool) -> Result<bool> {
        if self.get_project(id).await?.is_none() {
            return Ok(false);
        }
        self.store.set_project_archived(id, archived).await
    }
}
