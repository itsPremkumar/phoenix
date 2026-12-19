use async_trait::async_trait;
use phoenix_core::Result;

use crate::domain::{Project, ProjectDecision, ProjectEvent, ProjectLock, ProjectMember};

#[async_trait]
pub trait ProjectPluginRepository: Send + Sync {
    async fn list_projects(&self, owner_id: &str, status: Option<&str>) -> Result<Vec<Project>>;
    async fn get_project(&self, owner_id: &str, project_id: &str) -> Result<Option<Project>>;
    async fn save_project(&self, project: &Project) -> Result<()>;
    async fn delete_project(&self, owner_id: &str, project_id: &str) -> Result<bool>;

    async fn list_members(&self, project_id: &str) -> Result<Vec<ProjectMember>>;
    async fn get_member(&self, project_id: &str, bot_name: &str) -> Result<Option<ProjectMember>>;
    async fn save_member(&self, member: &ProjectMember) -> Result<()>;
    async fn remove_member(&self, project_id: &str, bot_name: &str) -> Result<bool>;

    async fn list_decisions(&self, project_id: &str) -> Result<Vec<ProjectDecision>>;
    async fn save_decision(&self, decision: &ProjectDecision) -> Result<()>;

    async fn log_event(&self, event: &ProjectEvent) -> Result<()>;
    async fn list_events(&self, project_id: &str, limit: usize) -> Result<Vec<ProjectEvent>>;

    async fn list_locks(&self, project_id: &str) -> Result<Vec<ProjectLock>>;
    async fn acquire_lock(&self, lock: &ProjectLock) -> Result<()>;
    async fn release_lock(&self, project_id: &str, lock_id: &str) -> Result<bool>;

    /// The project id assigned as this bot's home project, if any.
    ///
    /// The bot id is the whole key: a lookup can only ever read the
    /// assignment of the bot it names.
    async fn get_home_project(&self, bot_id: &str) -> Result<Option<String>>;
    /// Assign or reassign this bot's home project. An assignment is
    /// per bot, so other bots keep theirs.
    async fn set_home_project(&self, bot_id: &str, project_id: &str) -> Result<()>;
    /// Clear this bot's home project. Returns whether an assignment existed.
    async fn clear_home_project(&self, bot_id: &str) -> Result<bool>;
}
