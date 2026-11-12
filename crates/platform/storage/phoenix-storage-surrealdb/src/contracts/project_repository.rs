//! Owner-scoped project directory and validated domain-record repository contract.

use crate::ProjectRow;
use async_trait::async_trait;
use phoenix_core::Result;
use serde_json::Value;
use std::sync::Arc;

#[async_trait]
pub trait ProjectRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ProjectRepository>;
    async fn create_project(&self, project: &ProjectRow) -> Result<()>;
    /// Write a project row, replacing an existing one.
    async fn upsert_project(&self, project: &ProjectRow) -> Result<()>;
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
    /// Remove a project row and its satellites.
    async fn remove_project(&self, id: &str) -> Result<bool>;
    async fn list_domain_rows(&self, kind: &str, project_id: &str) -> Result<Vec<Value>>;
    async fn put_domain_row(&self, kind: &str, row: Value) -> Result<()>;
    async fn update_domain_row(
        &self,
        kind: &str,
        project_id: &str,
        id: &str,
        patch: Value,
    ) -> Result<bool>;
    async fn remove_domain_row(&self, kind: &str, project_id: &str, id: &str) -> Result<bool>;
}
