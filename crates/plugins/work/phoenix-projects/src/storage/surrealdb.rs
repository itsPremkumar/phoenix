use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage_surrealdb::{ProjectRepository, ProjectRow, Store};
use std::sync::Arc;

use super::repository::ProjectPluginRepository;
use crate::domain::{Project, ProjectDecision, ProjectEvent, ProjectLock, ProjectMember};

pub struct SurrealProjectStore {
    store: Store,
    projects: Arc<dyn ProjectRepository>,
    /// Owner every row of a project aggregate is stored under; see
    /// [`Self::aggregate_projects`].
    aggregate_owner: String,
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
    /// KV prefix for per-bot home project assignments.
    ///
    /// The bot id completes the key. Bot ids are Surreal record keys
    /// (`record_id` on the bot row), unique per table, so one key names one
    /// bot and a lookup can never read another bot's assignment. The prefix
    /// is plugin-owned, like the migration keys above.
    const HOME_PROJECT_KEY_PREFIX: &'static str = "plugin.projects.home.v1.";

    pub fn new(store: Store) -> Self {
        let projects = store.repositories().projects.clone();
        Self {
            store,
            aggregate_owner: phoenix_storage_surrealdb::configured_owner(),
            projects,
            migrated: std::sync::atomic::AtomicBool::new(false),
            migrate_lock: tokio::sync::Mutex::new(()),
        }
    }

    fn projects_for(&self, owner_id: &str) -> Arc<dyn ProjectRepository> {
        if owner_id == self.store.owner_id() {
            self.projects.clone()
        } else {
            self.store
                .scoped_to(owner_id)
                .repositories()
                .projects
                .clone()
        }
    }

    /// The one owner every row of a project aggregate is stored under.
    ///
    /// Project rows are read and written through the caller's owner (the HTTP
    /// handlers resolve the install owner with `configured_owner()`), while
    /// crew, decision, event and lock rows have no owner argument of their
    /// own. Resolving those through the store's construction scope instead
    /// split one aggregate across two owners whenever the process scope
    /// differed from the configured owner: the project existed but its crew
    /// could not be found under it.
    fn aggregate_projects(&self) -> Arc<dyn ProjectRepository> {
        self.projects_for(&self.aggregate_owner)
    }

    fn home_project_key(bot_id: &str) -> String {
        format!("{}{bot_id}", Self::HOME_PROJECT_KEY_PREFIX)
    }

    pub async fn hydrate(&self) -> Result<()> {
        use std::sync::atomic::Ordering;
        if self.migrated.load(Ordering::Acquire) {
            return Ok(());
        }
        let _guard = self.migrate_lock.lock().await;
        if self.migrated.load(Ordering::Acquire) {
            return Ok(());
        }
        if self.store.kv_get(Self::MIGRATED_KEY).await?.is_none() {
            let projects: Vec<Project> = match self.store.kv_get(Self::PROJECTS_KEY).await? {
                Some(raw) => Self::decode(Self::PROJECTS_KEY, &raw)?,
                None => Vec::new(),
            };
            for project in &projects {
                self.aggregate_projects()
                    .upsert_project(&Self::row(project))
                    .await?;
            }
            if let Some(raw) = self.store.kv_get(Self::MEMBERS_KEY).await? {
                let members = Self::decode::<Vec<ProjectMember>>(Self::MEMBERS_KEY, &raw)?;
                for member in &members {
                    self.aggregate_projects()
                        .put_domain_row("crew", Self::member_json(member))
                        .await?;
                }
            }
            if let Some(raw) = self.store.kv_get(Self::DECISIONS_KEY).await? {
                let decisions = Self::decode::<Vec<ProjectDecision>>(Self::DECISIONS_KEY, &raw)?;
                for decision in &decisions {
                    let value = serde_json::to_value(decision)
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    self.aggregate_projects()
                        .put_domain_row("decisions", value)
                        .await?;
                }
            }
            if let Some(raw) = self.store.kv_get(Self::EVENTS_KEY).await? {
                let events = Self::decode::<Vec<ProjectEvent>>(Self::EVENTS_KEY, &raw)?;
                // Event rows are created (not upserted) with a sequence number,
                // and the table is unique per (owner, project, record id). A
                // retry after a partial migration must therefore skip the ids
                // the failed attempt already wrote instead of re-creating them.
                let project_ids: std::collections::BTreeSet<&str> = events
                    .iter()
                    .map(|event| event.project_id.as_str())
                    .collect();
                let mut migrated: std::collections::HashMap<
                    String,
                    std::collections::HashSet<String>,
                > = std::collections::HashMap::new();
                for project_id in project_ids {
                    let ids = self
                        .aggregate_projects()
                        .list_domain_rows("events", project_id)
                        .await?
                        .iter()
                        .filter_map(|row| {
                            row.get("id")
                                .and_then(serde_json::Value::as_str)
                                .map(str::to_owned)
                        })
                        .collect();
                    migrated.insert(project_id.to_string(), ids);
                }
                for event in events.iter().rev() {
                    if migrated
                        .get(&event.project_id)
                        .is_some_and(|ids| ids.contains(&event.id))
                    {
                        continue;
                    }
                    let value = serde_json::to_value(event)
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    self.aggregate_projects()
                        .put_domain_row("events", value)
                        .await?;
                    if let Some(ids) = migrated.get_mut(&event.project_id) {
                        ids.insert(event.id.clone());
                    }
                }
            }
            if let Some(raw) = self.store.kv_get(Self::LOCKS_KEY).await? {
                let locks = Self::decode::<Vec<ProjectLock>>(Self::LOCKS_KEY, &raw)?;
                for lock in &locks {
                    let value = serde_json::to_value(lock)
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    self.aggregate_projects()
                        .put_domain_row("locks", value)
                        .await?;
                }
            }
            self.store.kv_set(Self::MIGRATED_KEY, "1").await?;
        }
        // Only a fully migrated store is marked: a failure above leaves the
        // flag clear so the next hydrate retries the migration.
        self.migrated.store(true, Ordering::Release);
        Ok(())
    }

    fn decode<T: serde::de::DeserializeOwned>(key: &str, raw: &str) -> Result<T> {
        serde_json::from_str(raw)
            .map_err(|error| PhoenixError::Storage(format!("{key} could not be decoded: {error}")))
    }

    fn row(project: &Project) -> ProjectRow {
        ProjectRow {
            id: project.id.clone(),
            name: project.name.clone(),
            description: if project.instructions.is_empty() {
                None
            } else {
                Some(project.instructions.clone())
            },
            constitution: project.constitution.clone(),
            phase: project.phase.clone(),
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
            constitution: row.constitution,
            phase: row.phase,
        }
    }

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
        self.projects_for(owner_id).remove_project(project_id).await
    }

    async fn list_members(&self, project_id: &str) -> Result<Vec<ProjectMember>> {
        let rows = self
            .aggregate_projects()
            .list_domain_rows("crew", project_id)
            .await?;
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
        self.aggregate_projects()
            .put_domain_row("crew", Self::member_json(member))
            .await
    }

    async fn remove_member(&self, project_id: &str, bot_name: &str) -> Result<bool> {
        self.hydrate().await?;
        let existed = self.get_member(project_id, bot_name).await?.is_some();
        self.aggregate_projects()
            .remove_domain_row("crew", project_id, bot_name)
            .await?;
        Ok(existed)
    }

    async fn list_decisions(&self, project_id: &str) -> Result<Vec<ProjectDecision>> {
        let rows = self
            .aggregate_projects()
            .list_domain_rows("decisions", project_id)
            .await?;
        Ok(rows
            .into_iter()
            .filter_map(|value| serde_json::from_value(value).ok())
            .collect())
    }

    async fn save_decision(&self, decision: &ProjectDecision) -> Result<()> {
        self.hydrate().await?;
        let value = serde_json::to_value(decision)
            .map_err(|error| phoenix_core::PhoenixError::Storage(error.to_string()))?;
        self.aggregate_projects()
            .put_domain_row("decisions", value)
            .await
    }

    async fn log_event(&self, event: &ProjectEvent) -> Result<()> {
        self.hydrate().await?;
        let value = serde_json::to_value(event)
            .map_err(|error| phoenix_core::PhoenixError::Storage(error.to_string()))?;
        self.aggregate_projects()
            .put_domain_row("events", value)
            .await
    }

    async fn list_events(&self, project_id: &str, limit: usize) -> Result<Vec<ProjectEvent>> {
        let rows = self
            .aggregate_projects()
            .list_domain_rows("events", project_id)
            .await?;
        let mut events: Vec<ProjectEvent> = rows
            .into_iter()
            .filter_map(|value| serde_json::from_value(value).ok())
            .collect();
        events.reverse();
        events.truncate(limit);
        Ok(events)
    }

    async fn list_locks(&self, project_id: &str) -> Result<Vec<ProjectLock>> {
        let rows = self
            .aggregate_projects()
            .list_domain_rows("locks", project_id)
            .await?;
        Ok(rows
            .into_iter()
            .filter_map(|value| serde_json::from_value(value).ok())
            .collect())
    }

    async fn acquire_lock(&self, lock: &ProjectLock) -> Result<()> {
        self.hydrate().await?;
        // A resource lock is exclusive. A second acquisition is a conflict
        // that names the current holder; the held lock is never deleted and
        // replaced behind the first holder's back.
        if let Some(held) = self
            .list_locks(&lock.project_id)
            .await?
            .into_iter()
            .find(|held| held.resource == lock.resource)
        {
            return Err(PhoenixError::Conflict(format!(
                "resource '{}' is already locked by '{}' (lock {}); release it before acquiring",
                held.resource, held.holder_agent, held.id
            )));
        }
        let value = serde_json::to_value(lock)
            .map_err(|error| phoenix_core::PhoenixError::Storage(error.to_string()))?;
        self.aggregate_projects()
            .put_domain_row("locks", value)
            .await
    }

    async fn release_lock(&self, project_id: &str, lock_id: &str) -> Result<bool> {
        self.hydrate().await?;
        self.aggregate_projects()
            .remove_domain_row("locks", project_id, lock_id)
            .await
    }

    async fn get_home_project(&self, bot_id: &str) -> Result<Option<String>> {
        self.store.kv_get(&Self::home_project_key(bot_id)).await
    }

    async fn set_home_project(&self, bot_id: &str, project_id: &str) -> Result<()> {
        self.store
            .kv_set(&Self::home_project_key(bot_id), project_id)
            .await
    }

    async fn clear_home_project(&self, bot_id: &str) -> Result<bool> {
        self.store.kv_del(&Self::home_project_key(bot_id)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::HomeProjectResolution;
    use crate::services::ProjectService;

    fn home_project_service() -> (ProjectService, String) {
        let store = Store::new(std::path::Path::new(":memory:")).expect("isolated store opens");
        let plugin = SurrealProjectStore::new(store);
        let owner = plugin.aggregate_owner.clone();
        (ProjectService::new(Arc::new(plugin)), owner)
    }

    async fn create_home_project_fixture(
        service: &ProjectService,
        owner: &str,
        name: &str,
        folder: &str,
    ) -> Project {
        service
            .create_project_in(owner, name, "Shared instructions", None, None, Some(folder))
            .await
            .expect("fixture project creates")
    }

    async fn resolved_project_id(service: &ProjectService, owner: &str, bot_id: &str) -> String {
        match service
            .resolve_home_project(owner, bot_id)
            .await
            .expect("home project resolves")
        {
            HomeProjectResolution::Assigned(home) => home.project_id,
            HomeProjectResolution::NoHomeProject { bot_id } => {
                panic!("expected a home project for '{bot_id}', found none")
            }
        }
    }

    async fn crew_of(service: &ProjectService, project_id: &str) -> Vec<(String, String)> {
        let mut crew: Vec<(String, String)> = service
            .list_members(project_id)
            .await
            .expect("crew lists")
            .into_iter()
            .map(|member| (member.bot_name, member.role_in_project))
            .collect();
        crew.sort();
        crew
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn home_project_is_exact_per_bot() {
        let (service, owner) = home_project_service();
        let project =
            create_home_project_fixture(&service, &owner, "Shared project", "C:/work/shared").await;

        let assigned = service
            .assign_home_project(&owner, "bot-a", &project.id)
            .await
            .expect("bot A's home project assigns");
        assert_eq!(assigned.bot_id, "bot-a");
        assert_eq!(assigned.project_id, project.id);
        assert_eq!(assigned.folder.as_deref(), Some("C:/work/shared"));
        assert_eq!(assigned.instructions, "Shared instructions");

        assert_eq!(
            resolved_project_id(&service, &owner, "bot-a").await,
            project.id,
            "bot A resolves the project it was assigned"
        );
        assert_eq!(
            service
                .resolve_home_project(&owner, "bot-b")
                .await
                .expect("bot B resolves"),
            HomeProjectResolution::NoHomeProject {
                bot_id: "bot-b".to_string()
            },
            "an unassigned bot gets a typed no-home answer, never another bot's project"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn reassigning_a_home_project_leaves_other_bots_untouched() {
        let (service, owner) = home_project_service();
        let first =
            create_home_project_fixture(&service, &owner, "First project", "C:/work/first").await;
        let second =
            create_home_project_fixture(&service, &owner, "Second project", "C:/work/second").await;
        let third =
            create_home_project_fixture(&service, &owner, "Third project", "C:/work/third").await;

        service
            .assign_home_project(&owner, "bot-a", &first.id)
            .await
            .expect("bot A assigns the first project");
        service
            .assign_home_project(&owner, "bot-b", &second.id)
            .await
            .expect("bot B assigns the second project");

        service
            .assign_home_project(&owner, "bot-a", &third.id)
            .await
            .expect("bot A reassigns the third project");

        assert_eq!(
            resolved_project_id(&service, &owner, "bot-a").await,
            third.id
        );
        assert_eq!(
            resolved_project_id(&service, &owner, "bot-b").await,
            second.id,
            "reassigning bot A must leave bot B's home project untouched"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn clearing_a_home_project_cannot_resurrect_the_old_assignment() {
        let (service, owner) = home_project_service();
        let project =
            create_home_project_fixture(&service, &owner, "Cleared project", "C:/work/cleared")
                .await;

        service
            .assign_home_project(&owner, "bot-a", &project.id)
            .await
            .expect("the home project assigns");
        assert!(
            service
                .clear_home_project("bot-a")
                .await
                .expect("the home project clears"),
            "clearing an existing assignment reports the removal"
        );
        assert_eq!(
            service
                .resolve_home_project(&owner, "bot-a")
                .await
                .expect("the cleared bot resolves"),
            HomeProjectResolution::NoHomeProject {
                bot_id: "bot-a".to_string()
            },
            "a cleared assignment must not come back on the next lookup"
        );
        assert!(
            !service
                .clear_home_project("bot-a")
                .await
                .expect("a second clear runs"),
            "a cleared assignment is gone, not a tombstone that can be re-cleared"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn assigning_a_home_project_keeps_shared_project_crew() {
        let (service, owner) = home_project_service();
        let project =
            create_home_project_fixture(&service, &owner, "Shared crew", "C:/work/crew").await;
        service
            .join(&owner, &project.id, "bot-a", "lead")
            .await
            .expect("bot A joins");
        service
            .join(&owner, &project.id, "bot-b", "worker")
            .await
            .expect("bot B joins");

        let crew_before = crew_of(&service, &project.id).await;
        assert_eq!(
            crew_before,
            vec![
                ("bot-a".to_string(), "lead".to_string()),
                ("bot-b".to_string(), "worker".to_string())
            ]
        );

        service
            .assign_home_project(&owner, "bot-a", &project.id)
            .await
            .expect("bot A's home project assigns");

        assert_eq!(
            crew_of(&service, &project.id).await,
            crew_before,
            "assigning a home project must not change the shared project's crew"
        );

        service
            .clear_home_project("bot-a")
            .await
            .expect("bot A's home project clears");
        assert_eq!(
            crew_of(&service, &project.id).await,
            crew_before,
            "clearing a home project must not change the shared project's crew"
        );
    }

    #[test]
    fn constitution_and_phase_survive_a_domain_row_round_trip() {
        let mut project = Project::new("p1", "Demo", "owner-a").with_instructions("do the work");
        project.constitution = "{\"rules\":[\"be careful\"]}".to_string();
        project.phase = "verifying".to_string();

        let row = SurrealProjectStore::row(&project);
        assert_eq!(row.constitution, project.constitution);
        assert_eq!(row.phase, project.phase);

        let restored = SurrealProjectStore::project(row);
        assert_eq!(restored.constitution, project.constitution);
        assert_eq!(restored.phase, project.phase);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn partial_project_migration_is_retried_on_the_next_hydrate() {
        use std::sync::atomic::Ordering;

        let store = Store::new(std::path::Path::new(":memory:")).expect("isolated store opens");
        let plugin = {
            let _guard = crate::api::handlers::tests::OWNER_ENV_LOCK
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            SurrealProjectStore::new(store.clone())
        };
        // Migration rows land in the same owner scope as every other aggregate
        // row, which is not necessarily the store's construction scope.
        let aggregate = plugin.aggregate_projects();

        let migrated = Project::new("project-migrated", "Shared Name", "owner-a");
        let blocked = Project::new("project-blocked", "Conflicting Name", "owner-a");
        let legacy =
            serde_json::to_string(&vec![migrated, blocked]).expect("legacy projects serialize");
        store
            .kv_set(SurrealProjectStore::PROJECTS_KEY, &legacy)
            .await
            .expect("legacy projects seed");

        // A row in the aggregate scope already holds the second project's
        // unique (owner, name) key, so its migration write fails halfway.
        let conflicting = SurrealProjectStore::row(&Project::new(
            "project-conflict",
            "Conflicting Name",
            "owner-a",
        ));
        aggregate
            .upsert_project(&conflicting)
            .await
            .expect("conflicting row seeds");

        assert!(
            plugin.hydrate().await.is_err(),
            "a failed migration write must surface as an error"
        );
        assert!(
            !plugin.migrated.load(Ordering::Acquire),
            "a partial migration must not mark the store migrated"
        );
        assert!(
            store
                .kv_get(SurrealProjectStore::MIGRATED_KEY)
                .await
                .expect("migration marker read")
                .is_none(),
            "the marker is only written after every row migrates"
        );

        aggregate
            .remove_project("project-conflict")
            .await
            .expect("conflicting row removed");
        plugin
            .hydrate()
            .await
            .expect("the retry completes the migration");

        assert_eq!(
            store
                .kv_get(SurrealProjectStore::MIGRATED_KEY)
                .await
                .expect("migration marker read")
                .as_deref(),
            Some("1")
        );
        assert!(aggregate
            .get_project("project-migrated")
            .await
            .expect("migrated project read")
            .is_some());
        assert!(aggregate
            .get_project("project-blocked")
            .await
            .expect("migrated project read")
            .is_some());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn crew_rows_follow_the_owner_of_the_project_row() {
        let store = Store::new(std::path::Path::new(":memory:")).expect("isolated store opens");
        // The plugin is opened for a scope that is not the configured owner,
        // exactly like a process whose store scope and owner config disagree.
        let unconfigured_scope = format!("owner-unconfigured-{}", uuid::Uuid::now_v7().simple());
        let (plugin, owner) = {
            let _guard = crate::api::handlers::tests::OWNER_ENV_LOCK
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let owner = phoenix_storage_surrealdb::configured_owner();
            (
                SurrealProjectStore::new(store.scoped_to(&unconfigured_scope)),
                owner,
            )
        };

        let project = Project::new("project-owner-split", "Split project", owner.as_str());
        plugin
            .save_project(&project)
            .await
            .expect("the project row saves under its owner");
        plugin
            .save_member(&ProjectMember::new(project.id.as_str(), "scout", "worker"))
            .await
            .expect("the crew row must live under the project's owner, not the store scope");

        let members = plugin.list_members(&project.id).await.expect("crew read");
        assert_eq!(members.len(), 1, "the project and its crew share one owner");
        assert_eq!(members[0].bot_name, "scout");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn acquiring_a_held_lock_conflicts_instead_of_replacing_it() {
        let store = Store::new(std::path::Path::new(":memory:")).expect("isolated store opens");
        let plugin = SurrealProjectStore::new(store);
        let owner = plugin.aggregate_owner.clone();
        let project = Project::new("project-lock", "Locked project", owner.as_str());
        plugin
            .save_project(&project)
            .await
            .expect("the project row saves");

        let first = ProjectLock::new("lock-first", project.id.as_str(), "src/main.rs", "alice");
        plugin
            .acquire_lock(&first)
            .await
            .expect("the first holder acquires the lock");

        let second = ProjectLock::new("lock-second", project.id.as_str(), "src/main.rs", "bob");
        let error = plugin
            .acquire_lock(&second)
            .await
            .expect_err("a held lock must conflict, not be handed over");
        assert!(
            matches!(error, PhoenixError::Conflict(_)),
            "a held lock is a conflict, got: {error}"
        );

        let locks = plugin.list_locks(&project.id).await.expect("lock read");
        assert_eq!(locks.len(), 1, "the second acquisition adds no lock");
        assert_eq!(locks[0].id, "lock-first");
        assert_eq!(locks[0].holder_agent, "alice");
    }

    #[test]
    fn older_project_json_uses_the_historical_defaults() {
        let raw = r#"{"id":"p2","name":"Legacy","instructions":"","presentation":{},
            "status":"active","owner_id":"owner-a","created_at":"2026-01-01T00:00:00Z",
            "updated_at":"2026-01-01T00:00:00Z"}"#;
        let project: Project = serde_json::from_str(raw).expect("legacy project parses");
        assert_eq!(project.constitution, "{}");
        assert_eq!(project.phase, "executing");
        let row = SurrealProjectStore::row(&project);
        assert_eq!(row.constitution, "{}");
        assert_eq!(row.phase, "executing");
    }
}
