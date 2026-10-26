//! Owner-scoped project persistence contract used by the project CRUD API.

use async_trait::async_trait;
use phoenix_core::Result;
use std::sync::Arc;

use crate::{ProjectRow, Store};
use serde_json::Value;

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

    /// Project-owned domain row operations. `kind` is a closed, validated table family.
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
    async fn list_domain_rows(&self, kind: &str, project_id: &str) -> Result<Vec<Value>> {
        list_sqlite_domain_rows(self, kind, project_id).await
    }
    async fn put_domain_row(&self, kind: &str, row: Value) -> Result<()> {
        put_sqlite_domain_row(self, kind, row).await
    }
    async fn update_domain_row(
        &self,
        kind: &str,
        project_id: &str,
        id: &str,
        patch: Value,
    ) -> Result<bool> {
        update_sqlite_domain_row(self, kind, project_id, id, patch).await
    }
    async fn remove_domain_row(&self, kind: &str, project_id: &str, id: &str) -> Result<bool> {
        remove_sqlite_domain_row(self, kind, project_id, id).await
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

    async fn list_domain_rows(&self, kind: &str, project_id: &str) -> Result<Vec<Value>> {
        if self.get_project(project_id).await?.is_none() {
            return Ok(Vec::new());
        }
        list_sqlite_domain_rows(&self.store, kind, project_id).await
    }
    async fn put_domain_row(&self, kind: &str, mut row: Value) -> Result<()> {
        let project_id = row
            .get("project_id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if self.get_project(&project_id).await?.is_none() {
            return Err(phoenix_core::PhoenixError::NotFound {
                entity: "project",
                id: project_id,
            });
        }
        row["owner_id"] = Value::String(self.owner_id.clone());
        put_sqlite_domain_row(&self.store, kind, row).await
    }
    async fn update_domain_row(
        &self,
        kind: &str,
        project_id: &str,
        id: &str,
        patch: Value,
    ) -> Result<bool> {
        if self.get_project(project_id).await?.is_none() {
            return Ok(false);
        }
        let rows = list_sqlite_domain_rows(&self.store, kind, project_id).await?;
        if !rows.iter().any(|row| {
            row.get("id").and_then(Value::as_str) == Some(id)
                || (kind == "crew" && row.get("agent").and_then(Value::as_str) == Some(id))
        }) {
            return Ok(false);
        }
        update_sqlite_domain_row(&self.store, kind, project_id, id, patch).await
    }
    async fn remove_domain_row(&self, kind: &str, project_id: &str, id: &str) -> Result<bool> {
        if self.get_project(project_id).await?.is_none() {
            return Ok(false);
        }
        remove_sqlite_domain_row(&self.store, kind, project_id, id).await
    }
}

async fn list_sqlite_domain_rows(
    store: &Store,
    kind: &str,
    project_id: &str,
) -> Result<Vec<Value>> {
    use crate::*;
    macro_rules! rows {
        ($call:expr) => {
            $call
                .await?
                .into_iter()
                .map(|v| serde_json::to_value(v).unwrap_or(Value::Null))
                .collect()
        };
    }
    Ok(match kind {
        "decisions" => rows!(store.list_project_decisions(project_id)),
        "locks" => rows!(store.list_project_locks(project_id)),
        "lock_requests" => rows!(store.list_project_lock_requests(project_id)),
        "handoffs" => rows!(store.list_project_handoffs(project_id)),
        "conflicts" => rows!(store.list_project_conflicts(project_id)),
        "checkpoints" => rows!(store.list_project_checkpoints(project_id)),
        "claims" => rows!(store.list_project_claims(project_id)),
        "evidence" => {
            let claims = store.list_project_claims(project_id).await?;
            let mut evidence = Vec::new();
            for claim in claims {
                evidence.extend(store.list_project_evidence(&claim.id).await?);
            }
            evidence
                .into_iter()
                .map(|v| serde_json::to_value(v).unwrap_or(Value::Null))
                .collect()
        }
        "approvals" => rows!(store.list_project_approvals(project_id)),
        "crew" => rows!(store.list_project_crew(project_id)),
        "presence" => rows!(store.list_project_presence(project_id)),
        "events" => rows!(store.list_project_events(project_id, 10_000)),
        "goals" => rows!(store.list_project_goals(project_id)),
        "trajectories" => {
            let goals = store.list_project_goals(project_id).await?;
            let mut steps = Vec::new();
            for goal in goals {
                steps.extend(
                    store
                        .list_project_trajectories(project_id, &goal.id)
                        .await?,
                );
            }
            steps
                .into_iter()
                .map(|v| serde_json::to_value(v).unwrap_or(Value::Null))
                .collect()
        }
        _ => {
            return Err(phoenix_core::PhoenixError::Invalid(format!(
                "unknown project row family: {kind}"
            )));
        }
    })
}

async fn put_sqlite_domain_row(store: &Store, kind: &str, row: Value) -> Result<()> {
    use crate::*;
    macro_rules! decode {
        ($ty:ty) => {
            serde_json::from_value::<$ty>(row)
                .map_err(|e| phoenix_core::PhoenixError::Invalid(e.to_string()))?
        };
    }
    match kind {
        "decisions" => {
            store
                .insert_project_decision(&decode!(ProjectDecisionRow))
                .await
        }
        "locks" => store.insert_project_lock(&decode!(ProjectLockRow)).await,
        "lock_requests" => {
            store
                .insert_project_lock_request(&decode!(ProjectLockRequestRow))
                .await
        }
        "handoffs" => {
            store
                .insert_project_handoff(&decode!(ProjectHandoffRow))
                .await
        }
        "conflicts" => {
            store
                .insert_project_conflict(&decode!(ProjectConflictRow))
                .await
        }
        "checkpoints" => {
            store
                .insert_project_checkpoint(&decode!(ProjectCheckpointRow))
                .await
        }
        "claims" => store.insert_project_claim(&decode!(ProjectClaimRow)).await,
        "evidence" => {
            store
                .insert_project_evidence(&decode!(ProjectEvidenceRow))
                .await
        }
        "approvals" => {
            store
                .insert_project_approval(&decode!(ProjectApprovalRow))
                .await
        }
        "goals" => store.insert_project_goal(&decode!(ProjectGoalRow)).await,
        "trajectories" => {
            store
                .insert_project_trajectory(&decode!(ProjectTrajectoryRow))
                .await
        }
        "crew" => {
            let row = decode!(ProjectCrewRow);
            store
                .add_project_crew(&row.project_id, &row.agent, row.role.as_deref())
                .await
        }
        "presence" => {
            let row = decode!(ProjectPresenceRow);
            store
                .set_project_presence(&row.project_id, &row.agent, &row.status)
                .await
        }
        "events" => {
            let row = decode!(ProjectEventRow);
            store.append_project_event(&row).await.map(|_| ())
        }
        _ => Err(phoenix_core::PhoenixError::Invalid(format!(
            "unknown project row family: {kind}"
        ))),
    }
}

async fn update_sqlite_domain_row(
    store: &Store,
    kind: &str,
    _project_id: &str,
    id: &str,
    patch: Value,
) -> Result<bool> {
    match kind {
        "decisions" => {
            store
                .decide_project_decision(id, patch["state"].as_str().unwrap_or("decided"))
                .await
        }
        "locks" => store.release_project_lock(id).await,
        "lock_requests" => {
            store
                .resolve_project_lock_request(id, patch["state"].as_str().unwrap_or("resolved"))
                .await
        }
        "handoffs" => store.accept_project_handoff(id).await,
        "conflicts" => {
            store
                .resolve_project_conflict(id, patch["resolution"].as_str().unwrap_or_default())
                .await
        }
        "approvals" => {
            store
                .resolve_project_approval(
                    id,
                    patch["decision"].as_str().unwrap_or_default(),
                    patch["decided_by"].as_str().unwrap_or("operator"),
                )
                .await
        }
        "goals" => {
            store
                .update_project_goal_state(id, patch["state"].as_str().unwrap_or("active"))
                .await
        }
        _ => Err(phoenix_core::PhoenixError::Invalid(format!(
            "project row family cannot be updated: {kind}"
        ))),
    }
}

async fn remove_sqlite_domain_row(
    store: &Store,
    kind: &str,
    project_id: &str,
    id: &str,
) -> Result<bool> {
    match kind {
        "crew" => store.remove_project_crew(project_id, id).await,
        _ => Err(phoenix_core::PhoenixError::Invalid(format!(
            "project row family cannot be removed: {kind}"
        ))),
    }
}
