use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::domain::{
    HomeProject, HomeProjectResolution, Project, ProjectDecision, ProjectEvent, ProjectLock,
    ProjectMember,
};
use crate::storage::ProjectPluginRepository;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectPatch {
    pub name: Option<String>,
    pub instructions: Option<String>,
    pub presentation: Option<serde_json::Value>,
    pub company_id: Option<Option<String>>,
    pub folder: Option<Option<String>>,
}

pub type EventBroadcaster = Arc<dyn Fn(&str, &str, &str) + Send + Sync>;

pub struct ProjectService {
    repository: Arc<dyn ProjectPluginRepository>,
    broadcaster: Option<EventBroadcaster>,
}

impl ProjectService {
    pub fn new(repository: Arc<dyn ProjectPluginRepository>) -> Self {
        Self {
            repository,
            broadcaster: None,
        }
    }

    pub fn with_broadcaster(mut self, broadcaster: EventBroadcaster) -> Self {
        self.broadcaster = Some(broadcaster);
        self
    }

    pub async fn list_projects(
        &self,
        owner_id: &str,
        status: Option<&str>,
    ) -> Result<Vec<Project>> {
        self.repository.list_projects(owner_id, status).await
    }

    pub async fn get_project(&self, owner_id: &str, project_id: &str) -> Result<Project> {
        self.repository
            .get_project(owner_id, project_id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "Project".into(),
                id: project_id.to_string(),
            })
    }

    pub async fn create_project(
        &self,
        owner_id: &str,
        name: &str,
        instructions: &str,
        presentation: Option<serde_json::Value>,
    ) -> Result<Project> {
        self.create_project_in(owner_id, name, instructions, presentation, None, None)
            .await
    }

    pub async fn create_project_in(
        &self,
        owner_id: &str,
        name: &str,
        instructions: &str,
        presentation: Option<serde_json::Value>,
        company_id: Option<&str>,
        folder: Option<&str>,
    ) -> Result<Project> {
        let id = format!("proj-{}", uuid::Uuid::new_v4());
        let mut project = Project::new(&id, name, owner_id);
        project.instructions = instructions.to_string();
        if let Some(pres) = presentation {
            project.presentation = pres;
        }
        if let Some(company_id) = company_id {
            project = project.for_company(company_id);
        }
        if let Some(folder) = folder {
            project = project.in_folder(folder);
        }

        self.repository.save_project(&project).await?;

        let event = ProjectEvent::new(
            &id,
            "project_created",
            owner_id,
            serde_json::json!({"name": name}),
        );
        let _ = self.repository.log_event(&event).await;

        if let Some(broadcaster) = &self.broadcaster {
            broadcaster(
                "general",
                owner_id,
                &format!("📁 [Projects] New project session created: '{name}'"),
            );
        }

        Ok(project)
    }

    pub async fn patch_project(
        &self,
        owner_id: &str,
        project_id: &str,
        patch: ProjectPatch,
    ) -> Result<Project> {
        let mut project = self.get_project(owner_id, project_id).await?;
        if let Some(name) = patch.name {
            project.name = name;
        }
        if let Some(instructions) = patch.instructions {
            project.instructions = instructions;
        }
        if let Some(pres) = patch.presentation {
            project.presentation = pres;
        }
        if let Some(company_id) = patch.company_id {
            project.company_id = company_id;
        }
        if let Some(folder) = patch.folder {
            project.folder = folder;
        }
        project.updated_at = chrono::Utc::now();

        self.repository.save_project(&project).await?;

        let event = ProjectEvent::new(
            project_id,
            "project_updated",
            owner_id,
            serde_json::json!({"project_id": project_id}),
        );
        let _ = self.repository.log_event(&event).await;

        if let Some(broadcaster) = &self.broadcaster {
            broadcaster(
                "general",
                owner_id,
                &format!("📁 [Projects] Project '{}' updated", project.name),
            );
        }

        Ok(project)
    }

    pub async fn archive_project(&self, owner_id: &str, project_id: &str) -> Result<Project> {
        let mut project = self.get_project(owner_id, project_id).await?;
        project.archive();
        self.repository.save_project(&project).await?;

        let event = ProjectEvent::new(
            project_id,
            "project_archived",
            owner_id,
            serde_json::json!({}),
        );
        let _ = self.repository.log_event(&event).await;

        if let Some(broadcaster) = &self.broadcaster {
            broadcaster(
                "general",
                owner_id,
                &format!("📦 [Projects] Project '{}' archived", project.name),
            );
        }

        Ok(project)
    }

    pub async fn restore_project(&self, owner_id: &str, project_id: &str) -> Result<Project> {
        let mut project = self.get_project(owner_id, project_id).await?;
        project.restore();
        self.repository.save_project(&project).await?;

        let event = ProjectEvent::new(
            project_id,
            "project_restored",
            owner_id,
            serde_json::json!({}),
        );
        let _ = self.repository.log_event(&event).await;

        if let Some(broadcaster) = &self.broadcaster {
            broadcaster(
                "general",
                owner_id,
                &format!("♻️ [Projects] Project '{}' restored", project.name),
            );
        }

        Ok(project)
    }

    pub async fn delete_project(&self, owner_id: &str, project_id: &str) -> Result<bool> {
        self.repository.delete_project(owner_id, project_id).await
    }

    pub async fn join(
        &self,
        owner_id: &str,
        project_id: &str,
        bot_name: &str,
        role: &str,
    ) -> Result<ProjectMember> {
        self.get_project(owner_id, project_id).await?;
        let member = ProjectMember::new(project_id, bot_name, role);
        self.repository.save_member(&member).await?;

        let event = ProjectEvent::new(
            project_id,
            "agent_joined",
            bot_name,
            serde_json::json!({"role": role}),
        );
        let _ = self.repository.log_event(&event).await;

        Ok(member)
    }

    pub async fn leave(&self, project_id: &str, bot_name: &str) -> Result<bool> {
        let ok = self.repository.remove_member(project_id, bot_name).await?;
        if ok {
            let event =
                ProjectEvent::new(project_id, "agent_left", bot_name, serde_json::json!({}));
            let _ = self.repository.log_event(&event).await;
        }
        Ok(ok)
    }

    pub async fn heartbeat(
        &self,
        project_id: &str,
        bot_name: &str,
        status: Option<&str>,
        current_task_id: Option<String>,
        blocked_reason: Option<String>,
    ) -> Result<ProjectMember> {
        let mut member = self
            .repository
            .get_member(project_id, bot_name)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "ProjectMember".into(),
                id: format!("{project_id}::{bot_name}"),
            })?;

        member.heartbeat(status, current_task_id, blocked_reason);
        self.repository.save_member(&member).await?;
        Ok(member)
    }

    pub async fn list_members(&self, project_id: &str) -> Result<Vec<ProjectMember>> {
        self.repository.list_members(project_id).await
    }

    pub async fn create_decision(
        &self,
        project_id: &str,
        title: &str,
        decision_text: &str,
        proposed_by: &str,
    ) -> Result<ProjectDecision> {
        let id = format!("dec-{}", uuid::Uuid::new_v4());
        let decision = ProjectDecision::new(&id, project_id, title, decision_text, proposed_by);
        self.repository.save_decision(&decision).await?;

        let event = ProjectEvent::new(
            project_id,
            "decision_made",
            proposed_by,
            serde_json::json!({"title": title}),
        );
        let _ = self.repository.log_event(&event).await;

        Ok(decision)
    }

    pub async fn list_decisions(&self, project_id: &str) -> Result<Vec<ProjectDecision>> {
        self.repository.list_decisions(project_id).await
    }

    pub async fn list_events(&self, project_id: &str, limit: usize) -> Result<Vec<ProjectEvent>> {
        self.repository.list_events(project_id, limit).await
    }

    pub async fn list_locks(&self, project_id: &str) -> Result<Vec<ProjectLock>> {
        self.repository.list_locks(project_id).await
    }

    pub async fn acquire_lock(
        &self,
        project_id: &str,
        resource: &str,
        holder: &str,
    ) -> Result<ProjectLock> {
        let id = format!("lock-{}", uuid::Uuid::new_v4());
        let lock = ProjectLock::new(&id, project_id, resource, holder);
        self.repository.acquire_lock(&lock).await?;

        let event = ProjectEvent::new(
            project_id,
            "lock_acquired",
            holder,
            serde_json::json!({"resource": resource}),
        );
        let _ = self.repository.log_event(&event).await;

        Ok(lock)
    }

    pub async fn release_lock(&self, project_id: &str, lock_id: &str, actor: &str) -> Result<bool> {
        let ok = self.repository.release_lock(project_id, lock_id).await?;
        if ok {
            let event = ProjectEvent::new(
                project_id,
                "lock_released",
                actor,
                serde_json::json!({"lock_id": lock_id}),
            );
            let _ = self.repository.log_event(&event).await;
        }
        Ok(ok)
    }

    /// Assign or reassign a bot's home project.
    ///
    /// The project must exist under the caller's owner before it can become a
    /// home project, so an assignment never dangles from the start. Reassigning
    /// is the same explicit call with another project id; no other bot's
    /// assignment is touched.
    pub async fn assign_home_project(
        &self,
        owner_id: &str,
        bot_id: &str,
        project_id: &str,
    ) -> Result<HomeProject> {
        let project = self.get_project(owner_id, project_id).await?;
        self.repository.set_home_project(bot_id, project_id).await?;
        Ok(HomeProject {
            bot_id: bot_id.to_string(),
            project_id: project.id,
            folder: project.folder,
            instructions: project.instructions,
        })
    }

    /// Resolve a bot's home project, exact-keyed by the bot id.
    ///
    /// An unassigned bot gets [`HomeProjectResolution::NoHomeProject`], and a
    /// bot whose assigned project no longer exists gets the same typed answer:
    /// another bot's project is never substituted.
    pub async fn resolve_home_project(
        &self,
        owner_id: &str,
        bot_id: &str,
    ) -> Result<HomeProjectResolution> {
        let Some(project_id) = self.repository.get_home_project(bot_id).await? else {
            return Ok(HomeProjectResolution::NoHomeProject {
                bot_id: bot_id.to_string(),
            });
        };
        match self.repository.get_project(owner_id, &project_id).await? {
            Some(project) => Ok(HomeProjectResolution::Assigned(HomeProject {
                bot_id: bot_id.to_string(),
                project_id: project.id,
                folder: project.folder,
                instructions: project.instructions,
            })),
            None => Ok(HomeProjectResolution::NoHomeProject {
                bot_id: bot_id.to_string(),
            }),
        }
    }

    /// Clear a bot's home project. Returns whether an assignment existed.
    pub async fn clear_home_project(&self, bot_id: &str) -> Result<bool> {
        self.repository.clear_home_project(bot_id).await
    }
}
