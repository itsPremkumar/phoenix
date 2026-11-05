//! SurrealDB storage adapter for Projects.

use async_trait::async_trait;
use phoenix_core::Result;
use phoenix_storage_surrealdb::Store;
use std::sync::Arc;
use tokio::sync::RwLock;

use super::repository::ProjectPluginRepository;
use crate::domain::{Project, ProjectDecision, ProjectEvent, ProjectLock, ProjectMember};

pub struct SurrealProjectStore {
    #[allow(dead_code)]
    store: Store,
    projects: Arc<RwLock<Vec<Project>>>,
    members: Arc<RwLock<Vec<ProjectMember>>>,
    decisions: Arc<RwLock<Vec<ProjectDecision>>>,
    events: Arc<RwLock<Vec<ProjectEvent>>>,
    locks: Arc<RwLock<Vec<ProjectLock>>>,
}

impl SurrealProjectStore {
    pub fn new(store: Store) -> Self {
        Self {
            store,
            projects: Arc::new(RwLock::new(Vec::new())),
            members: Arc::new(RwLock::new(Vec::new())),
            decisions: Arc::new(RwLock::new(Vec::new())),
            events: Arc::new(RwLock::new(Vec::new())),
            locks: Arc::new(RwLock::new(Vec::new())),
        }
    }

    /// Seed starter projects if empty so the UI immediately has rich projects.
    pub async fn ensure_seed_projects(&self, owner_id: &str) -> Result<()> {
        let mut list = self.projects.write().await;
        if list.is_empty() {
            let mut p1 = Project::new(
                "proj-core-os",
                "Phoenix Autonomous Operating System",
                owner_id,
            );
            p1.instructions = "Core runtime orchestration, self-healing daemons, and reactive multi-agent supervision.".into();
            p1.presentation = serde_json::json!({
                "color": "#6366f1",
                "icon": "cpu",
                "pinned": true
            });

            let mut p2 = Project::new(
                "proj-kanban-sync",
                "Real-Time Kanban & Collaborative Board",
                owner_id,
            );
            p2.instructions = "Synchronized multi-bot task board, claim resolution, and verified worker handoffs.".into();
            p2.presentation = serde_json::json!({
                "color": "#10b981",
                "icon": "kanban",
                "pinned": true
            });

            list.extend([p1, p2]);

            let mut m_list = self.members.write().await;
            m_list.push(ProjectMember::new("proj-core-os", "phoenix", "lead"));
            m_list.push(ProjectMember::new("proj-core-os", "coder", "worker"));
            m_list.push(ProjectMember::new("proj-kanban-sync", "coder", "lead"));
            m_list.push(ProjectMember::new(
                "proj-kanban-sync",
                "reviewer",
                "reviewer",
            ));
        }
        Ok(())
    }
}

#[async_trait]
impl ProjectPluginRepository for SurrealProjectStore {
    async fn list_projects(&self, owner_id: &str, status: Option<&str>) -> Result<Vec<Project>> {
        self.ensure_seed_projects(owner_id).await?;
        let list = self.projects.read().await;
        let filtered = list
            .iter()
            .filter(|p| {
                if let Some(st) = status {
                    if p.status.as_str() != st {
                        return false;
                    }
                }
                true
            })
            .cloned()
            .collect();
        Ok(filtered)
    }

    async fn get_project(&self, owner_id: &str, project_id: &str) -> Result<Option<Project>> {
        self.ensure_seed_projects(owner_id).await?;
        let list = self.projects.read().await;
        Ok(list.iter().find(|p| p.id == project_id).cloned())
    }

    async fn save_project(&self, project: &Project) -> Result<()> {
        let mut list = self.projects.write().await;
        if let Some(idx) = list.iter().position(|p| p.id == project.id) {
            list[idx] = project.clone();
        } else {
            list.insert(0, project.clone());
        }
        Ok(())
    }

    async fn delete_project(&self, _owner_id: &str, project_id: &str) -> Result<bool> {
        let mut list = self.projects.write().await;
        let prev_len = list.len();
        list.retain(|p| p.id != project_id);
        Ok(list.len() < prev_len)
    }

    async fn list_members(&self, project_id: &str) -> Result<Vec<ProjectMember>> {
        let list = self.members.read().await;
        Ok(list
            .iter()
            .filter(|m| m.project_id == project_id)
            .cloned()
            .collect())
    }

    async fn get_member(&self, project_id: &str, bot_name: &str) -> Result<Option<ProjectMember>> {
        let list = self.members.read().await;
        Ok(list
            .iter()
            .find(|m| m.project_id == project_id && m.bot_name == bot_name)
            .cloned())
    }

    async fn save_member(&self, member: &ProjectMember) -> Result<()> {
        let mut list = self.members.write().await;
        if let Some(idx) = list
            .iter()
            .position(|m| m.project_id == member.project_id && m.bot_name == member.bot_name)
        {
            list[idx] = member.clone();
        } else {
            list.push(member.clone());
        }
        Ok(())
    }

    async fn remove_member(&self, project_id: &str, bot_name: &str) -> Result<bool> {
        let mut list = self.members.write().await;
        let prev_len = list.len();
        list.retain(|m| !(m.project_id == project_id && m.bot_name == bot_name));
        Ok(list.len() < prev_len)
    }

    async fn list_decisions(&self, project_id: &str) -> Result<Vec<ProjectDecision>> {
        let list = self.decisions.read().await;
        Ok(list
            .iter()
            .filter(|d| d.project_id == project_id)
            .cloned()
            .collect())
    }

    async fn save_decision(&self, decision: &ProjectDecision) -> Result<()> {
        let mut list = self.decisions.write().await;
        list.push(decision.clone());
        Ok(())
    }

    async fn log_event(&self, event: &ProjectEvent) -> Result<()> {
        let mut list = self.events.write().await;
        list.insert(0, event.clone());
        if list.len() > 1000 {
            list.truncate(1000);
        }
        Ok(())
    }

    async fn list_events(&self, project_id: &str, limit: usize) -> Result<Vec<ProjectEvent>> {
        let list = self.events.read().await;
        Ok(list
            .iter()
            .filter(|e| e.project_id == project_id)
            .take(limit)
            .cloned()
            .collect())
    }

    async fn list_locks(&self, project_id: &str) -> Result<Vec<ProjectLock>> {
        let list = self.locks.read().await;
        Ok(list
            .iter()
            .filter(|l| l.project_id == project_id)
            .cloned()
            .collect())
    }

    async fn acquire_lock(&self, lock: &ProjectLock) -> Result<()> {
        let mut list = self.locks.write().await;
        list.retain(|l| !(l.project_id == lock.project_id && l.resource == lock.resource));
        list.push(lock.clone());
        Ok(())
    }

    async fn release_lock(&self, project_id: &str, lock_id: &str) -> Result<bool> {
        let mut list = self.locks.write().await;
        let prev_len = list.len();
        list.retain(|l| !(l.project_id == project_id && l.id == lock_id));
        Ok(list.len() < prev_len)
    }
}
