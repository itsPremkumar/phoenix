//! SurrealDB storage adapter for Projects.
//!
//! A project is a `phoenix_project` row, owned by the storage's typed project
//! repository — the same rows the host's `/api/projects` surface reads. The
//! plugin used to keep its projects, members, decisions, events and locks in
//! five JSON blobs in the key/value area, beside the real table and invisible
//! to it.
//!
//! The satellites live in the project's own domain tables
//! (`phoenix_project_crew`, `phoenix_project_decision`, `phoenix_project_event`,
//! `phoenix_project_lock`), which is where the rest of the product already
//! looks for them. The old blobs are migrated once and left in place, so a
//! downgrade still reads them.

use async_trait::async_trait;
use phoenix_core::Result;
use phoenix_storage_surrealdb::{ProjectRepository, ProjectRow, Store};
use std::sync::Arc;

use super::repository::ProjectPluginRepository;
use crate::domain::{Project, ProjectDecision, ProjectEvent, ProjectLock, ProjectMember};

pub struct SurrealProjectStore {
    store: Store,
    projects: Arc<dyn ProjectRepository>,
    migrated: std::sync::atomic::AtomicBool,
    migrate_lock: tokio::sync::Mutex<()>,
}

impl SurrealProjectStore {
    const PROJECTS_KEY: &'static str = "plugin.projects.projects.v1";
    const MEMBERS_KEY: &'static str = "plugin.projects.members.v1";
    const DECISIONS_KEY: &'static str = "plugin.projects.decisions.v1";
    const EVENTS_KEY: &'static str = "plugin.projects.events.v1";
    const LOCKS_KEY: &'static str = "plugin.projects.locks.v1";
    const MIGRATED_KEY: &'static str = "plugin.projects.migrated.v2";

    pub fn new(store: Store) -> Self {
        let projects = store.repositories().projects.clone();
        Self {
            store,
            projects,
            migrated: std::sync::atomic::AtomicBool::new(false),
            migrate_lock: tokio::sync::Mutex::new(()),
        }
    }

    /// The project directory as the given owner sees it.
    ///
    /// The plugin's API carries the owner; the storage's repository is
    /// owner-scoped. Scoping the repository to the caller keeps a project's
    /// owner a fact of the project, not of whichever store opened it.
    fn projects_for(&self, owner_id: &str) -> Arc<dyn ProjectRepository> {
        if owner_id == self.store.owner_id() {
            self.projects.clone()
        } else {
            self.store.scoped_to(owner_id).repositories().projects.clone()
        }
    }
    /// Move the old key/value projects into the typed tables, once.
    ///
    /// The blobs are kept and marked migrated: a downgrade still reads them,
    /// and a second start does not copy the same rows twice.
    pub async fn hydrate(&self) -> Result<()> {
        use std::sync::atomic::Ordering;
        if self.migrated.load(Ordering::Acquire) {
            return Ok(());
        }
        let _guard = self.migrate_lock.lock().await;
        if self.migrated.load(Ordering::Acquire) {
            return Ok(());
        }
        if self
            .store
            .kv_get(Self::MIGRATED_KEY)
            .await
            .ok()
            .flatten()
            .is_none()
        {
            let mut projects: Vec<Project> = Vec::new();
            if let Ok(Some(raw)) = self.store.kv_get(Self::PROJECTS_KEY).await {
                if let Ok(parsed) = serde_json::from_str::<Vec<Project>>(&raw) {
                    projects = parsed;
                }
            }
            for project in &projects {
                let _ = self.projects.upsert_project(&Self::row(project)).await;
            }
            if let Ok(Some(raw)) = self.store.kv_get(Self::MEMBERS_KEY).await {
                if let Ok(parsed) = serde_json::from_str::<Vec<ProjectMember>>(&raw) {
                    for member in &parsed {
                        let _ = self
                            .projects
                            .put_domain_row("crew", Self::member_json(member))
                            .await;
                    }
                }
            }
            if let Ok(Some(raw)) = self.store.kv_get(Self::DECISIONS_KEY).await {
                if let Ok(parsed) = serde_json::from_str::<Vec<ProjectDecision>>(&raw) {
                    for decision in &parsed {
                        if let Ok(value) = serde_json::to_value(decision) {
                            let _ = self.projects.put_domain_row("decisions", value).await;
                        }
                    }
                }
            }
            if let Ok(Some(raw)) = self.store.kv_get(Self::EVENTS_KEY).await {
                if let Ok(parsed) = serde_json::from_str::<Vec<ProjectEvent>>(&raw) {
                    for event in parsed.iter().rev() {
                        if let Ok(value) = serde_json::to_value(event) {
                            let _ = self.projects.put_domain_row("events", value).await;
                        }
                    }
                }
            }
            if let Ok(Some(raw)) = self.store.kv_get(Self::LOCKS_KEY).await {
                if let Ok(parsed) = serde_json::from_str::<Vec<ProjectLock>>(&raw) {
                    for lock in &parsed {
                        if let Ok(value) = serde_json::to_value(lock) {
                            let _ = self.projects.put_domain_row("locks", value).await;
                        }
                    }
                }
            }
            let _ = self.store.kv_set(Self::MIGRATED_KEY, "1").await;
        }
        self.migrated.store(true, Ordering::Release);
        Ok(())
    }

    /// Seed starter projects if the directory is empty.
    pub async fn ensure_seed_projects(&self, owner_id: &str) -> Result<()> {
        self.hydrate().await?;
        if !self.projects.list_projects(1).await?.is_empty() {
            return Ok(());
        }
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

        self.projects.upsert_project(&Self::row(&p1)).await?;
        self.projects.upsert_project(&Self::row(&p2)).await?;

        for member in [
            ProjectMember::new("proj-core-os", "phoenix", "lead"),
            ProjectMember::new("proj-core-os", "coder", "worker"),
            ProjectMember::new("proj-kanban-sync", "coder", "lead"),
            ProjectMember::new("proj-kanban-sync", "reviewer", "reviewer"),
        ] {
            self.projects
                .put_domain_row("crew", Self::member_json(&member))
                .await?;
        }
        Ok(())
    }

    /// A project, as the storage's row.
    fn row(project: &Project) -> ProjectRow {
        ProjectRow {
            id: project.id.clone(),
            name: project.name.clone(),
            description: if project.instructions.is_empty() {
                None
            } else {
                Some(project.instructions.clone())
            },
            constitution: "{}".to_string(),
            phase: "executing".to_string(),
            state: project.status.as_str().to_string(),
            owner_id: Some(project.owner_id.clone()),
            created_at: project.created_at.to_rfc3339(),
            updated_at: Some(project.updated_at.to_rfc3339()),
            archived_at: match project.status {
                crate::domain::ProjectStatus::Archived => Some(project.updated_at.to_rfc3339()),
                crate::domain::ProjectStatus::Active => None,
            },
            company_id: project.company_id.clone(),
            folder: project.folder.clone(),
            presentation: if project.presentation.is_null() {
                None
            } else {
                Some(project.presentation.to_string())
            },
        }
    }

    /// The storage's row, as a project.
    fn project(row: ProjectRow) -> Project {
        let presentation = row
            .presentation
            .as_deref()
            .and_then(|raw| serde_json::from_str(raw).ok())
            .unwrap_or_else(|| serde_json::json!({}));
        Project {
            id: row.id,
            name: row.name,
            instructions: row.description.unwrap_or_default(),
            presentation,
            status: if row.archived_at.is_some() {
                crate::domain::ProjectStatus::Archived
            } else {
                crate::domain::ProjectStatus::parse(&row.state)
            },
            owner_id: row.owner_id.unwrap_or_default(),
            created_at: chrono::DateTime::parse_from_rfc3339(&row.created_at)
                .map(|value| value.with_timezone(&chrono::Utc))
                .unwrap_or_else(|_| chrono::Utc::now()),
            updated_at: row
                .updated_at
                .as_deref()
                .and_then(|raw| chrono::DateTime::parse_from_rfc3339(raw).ok())
                .map(|value| value.with_timezone(&chrono::Utc))
                .unwrap_or_else(chrono::Utc::now),
            company_id: row.company_id,
            folder: row.folder,
        }
    }

    /// A member, as the crew row the project's other tables read.
    fn member_json(member: &ProjectMember) -> serde_json::Value {
        serde_json::json!({
            "id": member.bot_name,
            "agent": member.bot_name,
            "project_id": member.project_id,
            "role": member.role_in_project,
            "state": member.status.as_str(),
            "status": member.status,
            "current_task_id": member.current_task_id,
            "blocked_reason": member.blocked_reason,
            "joined_at": member.joined_at.to_rfc3339(),
            "last_heartbeat_at": member.last_heartbeat_at.to_rfc3339(),
            "created_at": member.joined_at.to_rfc3339(),
        })
    }

    /// The crew row, as a member.
    fn member(value: serde_json::Value) -> Option<ProjectMember> {
        let project_id = value.get("project_id")?.as_str()?.to_string();
        let bot_name = value
            .get("agent")
            .or_else(|| value.get("id"))
            .and_then(serde_json::Value::as_str)?
            .to_string();
        let status = value
            .get("status")
            .and_then(|status| serde_json::from_value(status.clone()).ok())
            .unwrap_or_default();
        Some(ProjectMember {
            project_id,
            bot_name,
            role_in_project: value
                .get("role")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("worker")
                .to_string(),
            status,
            current_task_id: value
                .get("current_task_id")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string),
            blocked_reason: value
                .get("blocked_reason")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string),
            joined_at: value
                .get("joined_at")
                .or_else(|| value.get("created_at"))
                .and_then(serde_json::Value::as_str)
                .and_then(|raw| chrono::DateTime::parse_from_rfc3339(raw).ok())
                .map(|value| value.with_timezone(&chrono::Utc))
                .unwrap_or_else(chrono::Utc::now),
            last_heartbeat_at: value
                .get("last_heartbeat_at")
                .and_then(serde_json::Value::as_str)
                .and_then(|raw| chrono::DateTime::parse_from_rfc3339(raw).ok())
                .map(|value| value.with_timezone(&chrono::Utc))
                .unwrap_or_else(chrono::Utc::now),
        })
    }
}

#[async_trait]
impl ProjectPluginRepository for SurrealProjectStore {
    async fn list_projects(&self, owner_id: &str, status: Option<&str>) -> Result<Vec<Project>> {
        self.ensure_seed_projects(owner_id).await?;
        let rows = self.projects_for(owner_id).list_projects(10_000).await?;
        Ok(rows
            .into_iter()
            .map(Self::project)
            .filter(|project| {
                if let Some(wanted) = status {
                    project.status.as_str() == wanted
                } else {
                    true
                }
            })
            .collect())
    }

    async fn get_project(&self, owner_id: &str, project_id: &str) -> Result<Option<Project>> {
        self.ensure_seed_projects(owner_id).await?;
        Ok(self
            .projects_for(owner_id)
            .get_project(project_id)
            .await?
            .map(Self::project))
    }

    async fn save_project(&self, project: &Project) -> Result<()> {
        self.hydrate().await?;
        self.projects_for(&project.owner_id)
            .upsert_project(&Self::row(project))
            .await
    }

    async fn delete_project(&self, owner_id: &str, project_id: &str) -> Result<bool> {
        self.ensure_seed_projects(owner_id).await?;
        self.projects_for(owner_id).remove_project(project_id).await
    }

    async fn list_members(&self, project_id: &str) -> Result<Vec<ProjectMember>> {
        let rows = self.projects.list_domain_rows("crew", project_id).await?;
        Ok(rows.into_iter().filter_map(Self::member).collect())
    }

    async fn get_member(&self, project_id: &str, bot_name: &str) -> Result<Option<ProjectMember>> {
        Ok(self
            .list_members(project_id)
            .await?
            .into_iter()
            .find(|member| member.bot_name == bot_name))
    }

    async fn save_member(&self, member: &ProjectMember) -> Result<()> {
        self.hydrate().await?;
        self.projects
            .put_domain_row("crew", Self::member_json(member))
            .await
    }

    async fn remove_member(&self, project_id: &str, bot_name: &str) -> Result<bool> {
        self.hydrate().await?;
        let existed = self.get_member(project_id, bot_name).await?.is_some();
        self.projects
            .remove_domain_row("crew", project_id, bot_name)
            .await?;
        Ok(existed)
    }

    async fn list_decisions(&self, project_id: &str) -> Result<Vec<ProjectDecision>> {
        let rows = self.projects.list_domain_rows("decisions", project_id).await?;
        Ok(rows
            .into_iter()
            .filter_map(|value| serde_json::from_value(value).ok())
            .collect())
    }

    async fn save_decision(&self, decision: &ProjectDecision) -> Result<()> {
        self.hydrate().await?;
        let value =
            serde_json::to_value(decision).map_err(|error| phoenix_core::PhoenixError::Storage(error.to_string()))?;
        self.projects.put_domain_row("decisions", value).await
    }

    async fn log_event(&self, event: &ProjectEvent) -> Result<()> {
        self.hydrate().await?;
        let value =
            serde_json::to_value(event).map_err(|error| phoenix_core::PhoenixError::Storage(error.to_string()))?;
        self.projects.put_domain_row("events", value).await
    }

    async fn list_events(&self, project_id: &str, limit: usize) -> Result<Vec<ProjectEvent>> {
        let rows = self.projects.list_domain_rows("events", project_id).await?;
        let mut events: Vec<ProjectEvent> = rows
            .into_iter()
            .filter_map(|value| serde_json::from_value(value).ok())
            .collect();
        events.reverse();
        events.truncate(limit);
        Ok(events)
    }

    async fn list_locks(&self, project_id: &str) -> Result<Vec<ProjectLock>> {
        let rows = self.projects.list_domain_rows("locks", project_id).await?;
        Ok(rows
            .into_iter()
            .filter_map(|value| serde_json::from_value(value).ok())
            .collect())
    }

    async fn acquire_lock(&self, lock: &ProjectLock) -> Result<()> {
        self.hydrate().await?;
        // One lock per resource: holding it again replaces the holder's record.
        for existing in self.list_locks(&lock.project_id).await? {
            if existing.resource == lock.resource {
                let _ = self
                    .projects
                    .remove_domain_row("locks", &lock.project_id, &existing.id)
                    .await;
            }
        }
        let value =
            serde_json::to_value(lock).map_err(|error| phoenix_core::PhoenixError::Storage(error.to_string()))?;
        self.projects.put_domain_row("locks", value).await
    }

    async fn release_lock(&self, project_id: &str, lock_id: &str) -> Result<bool> {
        self.hydrate().await?;
        self.projects
            .remove_domain_row("locks", project_id, lock_id)
            .await
    }
}
