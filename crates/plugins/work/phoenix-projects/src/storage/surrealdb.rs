//! SurrealDB storage adapter for Projects.

use async_trait::async_trait;
use phoenix_core::Result;
use phoenix_storage_surrealdb::Store;
use std::sync::Arc;
use tokio::sync::RwLock;

use super::repository::ProjectPluginRepository;
use crate::domain::{Project, ProjectDecision, ProjectEvent, ProjectLock, ProjectMember};

pub struct SurrealProjectStore {
    store: Store,
    projects: Arc<RwLock<Vec<Project>>>,
    members: Arc<RwLock<Vec<ProjectMember>>>,
    decisions: Arc<RwLock<Vec<ProjectDecision>>>,
    events: Arc<RwLock<Vec<ProjectEvent>>>,
    locks: Arc<RwLock<Vec<ProjectLock>>>,
    hydrated: std::sync::atomic::AtomicBool,
    hydrate_lock: tokio::sync::Mutex<()>,
}

impl SurrealProjectStore {
    const PROJECTS_KEY: &'static str = "plugin.projects.projects.v1";
    const MEMBERS_KEY: &'static str = "plugin.projects.members.v1";
    const DECISIONS_KEY: &'static str = "plugin.projects.decisions.v1";
    const EVENTS_KEY: &'static str = "plugin.projects.events.v1";
    const LOCKS_KEY: &'static str = "plugin.projects.locks.v1";

    pub fn new(store: Store) -> Self {
        Self {
            store,
            projects: Arc::new(RwLock::new(Vec::new())),
            members: Arc::new(RwLock::new(Vec::new())),
            decisions: Arc::new(RwLock::new(Vec::new())),
            events: Arc::new(RwLock::new(Vec::new())),
            locks: Arc::new(RwLock::new(Vec::new())),
            hydrated: std::sync::atomic::AtomicBool::new(false),
            hydrate_lock: tokio::sync::Mutex::new(()),
        }
    }

    /// Load the persisted collections once. The vectors are a cache; the
    /// primary store is the source of truth.
    pub async fn hydrate(&self) -> Result<()> {
        use std::sync::atomic::Ordering;
        if self.hydrated.load(Ordering::Acquire) {
            return Ok(());
        }
        let _guard = self.hydrate_lock.lock().await;
        if self.hydrated.load(Ordering::Acquire) {
            return Ok(());
        }
        if let Ok(Some(raw)) = self.store.kv_get(Self::PROJECTS_KEY).await {
            if let Ok(parsed) = serde_json::from_str::<Vec<Project>>(&raw) {
                *self.projects.write().await = parsed;
            }
        }
        if let Ok(Some(raw)) = self.store.kv_get(Self::MEMBERS_KEY).await {
            if let Ok(parsed) = serde_json::from_str::<Vec<ProjectMember>>(&raw) {
                *self.members.write().await = parsed;
            }
        }
        if let Ok(Some(raw)) = self.store.kv_get(Self::DECISIONS_KEY).await {
            if let Ok(parsed) = serde_json::from_str::<Vec<ProjectDecision>>(&raw) {
                *self.decisions.write().await = parsed;
            }
        }
        if let Ok(Some(raw)) = self.store.kv_get(Self::EVENTS_KEY).await {
            if let Ok(parsed) = serde_json::from_str::<Vec<ProjectEvent>>(&raw) {
                *self.events.write().await = parsed;
            }
        }
        if let Ok(Some(raw)) = self.store.kv_get(Self::LOCKS_KEY).await {
            if let Ok(parsed) = serde_json::from_str::<Vec<ProjectLock>>(&raw) {
                *self.locks.write().await = parsed;
            }
        }
        self.hydrated.store(true, Ordering::Release);
        Ok(())
    }

    async fn flush_projects(&self, projects: &[Project]) {
        if let Ok(serialized) = serde_json::to_string(projects) {
            let _ = self.store.kv_set(Self::PROJECTS_KEY, &serialized).await;
        }
    }

    async fn flush_members(&self, members: &[ProjectMember]) {
        if let Ok(serialized) = serde_json::to_string(members) {
            let _ = self.store.kv_set(Self::MEMBERS_KEY, &serialized).await;
        }
    }

    async fn flush_decisions(&self, decisions: &[ProjectDecision]) {
        if let Ok(serialized) = serde_json::to_string(decisions) {
            let _ = self.store.kv_set(Self::DECISIONS_KEY, &serialized).await;
        }
    }

    async fn flush_events(&self, events: &[ProjectEvent]) {
        if let Ok(serialized) = serde_json::to_string(events) {
            let _ = self.store.kv_set(Self::EVENTS_KEY, &serialized).await;
        }
    }

    async fn flush_locks(&self, locks: &[ProjectLock]) {
        if let Ok(serialized) = serde_json::to_string(locks) {
            let _ = self.store.kv_set(Self::LOCKS_KEY, &serialized).await;
        }
    }

    /// Seed starter projects if empty so the UI immediately has rich projects.
    pub async fn ensure_seed_projects(&self, owner_id: &str) -> Result<()> {
        self.hydrate().await?;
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
        self.hydrate().await?;
        let snapshot = {
            let mut list = self.projects.write().await;
            if let Some(idx) = list.iter().position(|p| p.id == project.id) {
                list[idx] = project.clone();
            } else {
                list.insert(0, project.clone());
            }
            list.clone()
        };
        self.flush_projects(&snapshot).await;
        Ok(())
    }

    async fn delete_project(&self, _owner_id: &str, project_id: &str) -> Result<bool> {
        self.hydrate().await?;
        let (removed, snapshot) = {
            let mut list = self.projects.write().await;
            let prev_len = list.len();
            list.retain(|p| p.id != project_id);
            (list.len() < prev_len, list.clone())
        };
        self.flush_projects(&snapshot).await;
        Ok(removed)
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
        self.hydrate().await?;
        let snapshot = {
            let mut list = self.members.write().await;
            if let Some(idx) = list
                .iter()
                .position(|m| m.project_id == member.project_id && m.bot_name == member.bot_name)
            {
                list[idx] = member.clone();
            } else {
                list.push(member.clone());
            }
            list.clone()
        };
        self.flush_members(&snapshot).await;
        Ok(())
    }

    async fn remove_member(&self, project_id: &str, bot_name: &str) -> Result<bool> {
        self.hydrate().await?;
        let (removed, snapshot) = {
            let mut list = self.members.write().await;
            let prev_len = list.len();
            list.retain(|m| !(m.project_id == project_id && m.bot_name == bot_name));
            (list.len() < prev_len, list.clone())
        };
        self.flush_members(&snapshot).await;
        Ok(removed)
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
        self.hydrate().await?;
        let snapshot = {
            let mut list = self.decisions.write().await;
            list.push(decision.clone());
            list.clone()
        };
        self.flush_decisions(&snapshot).await;
        Ok(())
    }

    async fn log_event(&self, event: &ProjectEvent) -> Result<()> {
        self.hydrate().await?;
        let snapshot = {
            let mut list = self.events.write().await;
            list.insert(0, event.clone());
            if list.len() > 1000 {
                list.truncate(1000);
            }
            list.clone()
        };
        self.flush_events(&snapshot).await;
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
        self.hydrate().await?;
        let snapshot = {
            let mut list = self.locks.write().await;
            list.retain(|l| !(l.project_id == lock.project_id && l.resource == lock.resource));
            list.push(lock.clone());
            list.clone()
        };
        self.flush_locks(&snapshot).await;
        Ok(())
    }

    async fn release_lock(&self, project_id: &str, lock_id: &str) -> Result<bool> {
        self.hydrate().await?;
        let (removed, snapshot) = {
            let mut list = self.locks.write().await;
            let prev_len = list.len();
            list.retain(|l| !(l.project_id == project_id && l.id == lock_id));
            (list.len() < prev_len, list.clone())
        };
        self.flush_locks(&snapshot).await;
        Ok(removed)
    }
}
