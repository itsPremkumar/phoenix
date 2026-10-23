//! Backend-neutral persistence contract for projects.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use std::sync::Arc;

use crate::{
    ProjectCheckpointRow, ProjectConflictRow, ProjectCrewRow, ProjectDecisionRow, ProjectEventRow,
    ProjectHandoffRow, ProjectLockRequestRow, ProjectLockRow, ProjectPatch, ProjectPresenceRow,
    ProjectRow, ProjectTrajectoryRow, Store,
};

#[async_trait]
pub trait ProjectRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ProjectRepository>;

    // Projects
    async fn create_project(&self, project: &ProjectRow) -> Result<()>;
    async fn get_project(&self, id: &str) -> Result<Option<ProjectRow>>;
    async fn get_project_by_name(&self, name: &str) -> Result<Option<ProjectRow>>;
    async fn list_projects(&self, limit: usize) -> Result<Vec<ProjectRow>>;
    async fn update_project(&self, id: &str, patch: &ProjectPatch) -> Result<()>;

    // Decisions
    async fn create_decision(&self, decision: &ProjectDecisionRow) -> Result<()>;
    async fn list_decisions(
        &self,
        project_id: &str,
        limit: usize,
    ) -> Result<Vec<ProjectDecisionRow>>;

    // Locks
    async fn create_lock(&self, lock: &ProjectLockRow) -> Result<()>;
    async fn get_lock(&self, project_id: &str, resource: &str) -> Result<Option<ProjectLockRow>>;
    async fn list_locks(&self, project_id: &str) -> Result<Vec<ProjectLockRow>>;
    async fn create_lock_request(&self, request: &ProjectLockRequestRow) -> Result<()>;
    async fn list_lock_requests(&self, project_id: &str) -> Result<Vec<ProjectLockRequestRow>>;

    // Handoffs
    async fn create_handoff(&self, handoff: &ProjectHandoffRow) -> Result<()>;
    async fn list_handoffs(
        &self,
        project_id: &str,
        limit: usize,
    ) -> Result<Vec<ProjectHandoffRow>>;

    // Conflicts
    async fn create_conflict(&self, conflict: &ProjectConflictRow) -> Result<()>;
    async fn list_conflicts(
        &self,
        project_id: &str,
        limit: usize,
    ) -> Result<Vec<ProjectConflictRow>>;

    // Checkpoints
    async fn create_checkpoint(&self, checkpoint: &ProjectCheckpointRow) -> Result<()>;
    async fn list_checkpoints(
        &self,
        project_id: &str,
        limit: usize,
    ) -> Result<Vec<ProjectCheckpointRow>>;

    // Crew
    async fn add_crew_member(&self, crew: &ProjectCrewRow) -> Result<()>;
    async fn list_crew(&self, project_id: &str) -> Result<Vec<ProjectCrewRow>>;

    // Presence
    async fn upsert_presence(&self, presence: &ProjectPresenceRow) -> Result<()>;
    async fn list_presence(&self, project_id: &str) -> Result<Vec<ProjectPresenceRow>>;

    // Journal (the project event stream)
    async fn append_journal(&self, entry: &ProjectEventRow) -> Result<()>;
    async fn list_journal(
        &self,
        project_id: &str,
        limit: usize,
    ) -> Result<Vec<ProjectEventRow>>;

    // Trajectories
    async fn create_trajectory(&self, trajectory: &ProjectTrajectoryRow) -> Result<()>;
    async fn list_trajectories(
        &self,
        project_id: &str,
        goal_id: &str,
        limit: usize,
    ) -> Result<Vec<ProjectTrajectoryRow>>;
}

#[async_trait]
impl ProjectRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ProjectRepository> {
        Arc::new(ScopedSqliteProjectRepository {
            store: self.clone(),
            owner_id: owner_id.to_string(),
        })
    }

    async fn create_project(&self, project: &ProjectRow) -> Result<()> {
        Store::insert_project(self, project).await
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

    async fn update_project(&self, id: &str, patch: &ProjectPatch) -> Result<()> {
        let changed = Store::update_project(
            self,
            id,
            patch.name.as_deref(),
            patch.description.as_deref(),
            patch.constitution.as_deref(),
            patch.phase.as_deref(),
            patch.state.as_deref(),
        )
        .await?;
        if !changed {
            return Err(PhoenixError::NotFound {
                entity: "project",
                id: id.to_string(),
            });
        }
        Ok(())
    }

    async fn create_decision(&self, decision: &ProjectDecisionRow) -> Result<()> {
        Store::insert_project_decision(self, decision).await
    }

    async fn list_decisions(
        &self,
        project_id: &str,
        limit: usize,
    ) -> Result<Vec<ProjectDecisionRow>> {
        Store::list_project_decisions(self, project_id).await
    }

    async fn create_lock(&self, lock: &ProjectLockRow) -> Result<()> {
        Store::insert_project_lock(self, lock).await
    }

    async fn get_lock(&self, project_id: &str, resource: &str) -> Result<Option<ProjectLockRow>> {
        Ok(Store::list_project_locks(self, project_id)
            .await?
            .into_iter()
            .find(|lock| lock.resource == resource && lock.state == "held"))
    }

    async fn list_locks(&self, project_id: &str) -> Result<Vec<ProjectLockRow>> {
        Store::list_project_locks(self, project_id).await
    }

    async fn create_lock_request(&self, request: &ProjectLockRequestRow) -> Result<()> {
        Store::insert_project_lock_request(self, request).await
    }

    async fn list_lock_requests(&self, project_id: &str) -> Result<Vec<ProjectLockRequestRow>> {
        Store::list_project_lock_requests(self, project_id).await
    }

    async fn create_handoff(&self, handoff: &ProjectHandoffRow) -> Result<()> {
        Store::insert_project_handoff(self, handoff).await
    }

    async fn list_handoffs(
        &self,
        project_id: &str,
        limit: usize,
    ) -> Result<Vec<ProjectHandoffRow>> {
        Store::list_project_handoffs(self, project_id).await
    }

    async fn create_conflict(&self, conflict: &ProjectConflictRow) -> Result<()> {
        Store::insert_project_conflict(self, conflict).await
    }

    async fn list_conflicts(
        &self,
        project_id: &str,
        limit: usize,
    ) -> Result<Vec<ProjectConflictRow>> {
        Store::list_project_conflicts(self, project_id).await
    }

    async fn create_checkpoint(&self, checkpoint: &ProjectCheckpointRow) -> Result<()> {
        Store::insert_project_checkpoint(self, checkpoint).await
    }

    async fn list_checkpoints(
        &self,
        project_id: &str,
        limit: usize,
    ) -> Result<Vec<ProjectCheckpointRow>> {
        Store::list_project_checkpoints(self, project_id).await
    }

    async fn add_crew_member(&self, crew: &ProjectCrewRow) -> Result<()> {
        Store::add_project_crew(self, &crew.project_id, &crew.agent, crew.role.as_deref())
            .await
    }

    async fn list_crew(&self, project_id: &str) -> Result<Vec<ProjectCrewRow>> {
        Store::list_project_crew(self, project_id).await
    }

    async fn upsert_presence(&self, presence: &ProjectPresenceRow) -> Result<()> {
        Store::set_project_presence(
            self,
            &presence.project_id,
            &presence.agent,
            &presence.status,
        )
        .await
    }

    async fn list_presence(&self, project_id: &str) -> Result<Vec<ProjectPresenceRow>> {
        Store::list_project_presence(self, project_id).await
    }

    async fn append_journal(&self, entry: &ProjectEventRow) -> Result<()> {
        Store::append_project_event(self, entry)
            .await
            .map(|_| ())
    }

    async fn list_journal(
        &self,
        project_id: &str,
        limit: usize,
    ) -> Result<Vec<ProjectEventRow>> {
        Store::list_project_events(self, project_id, limit).await
    }

    async fn create_trajectory(&self, trajectory: &ProjectTrajectoryRow) -> Result<()> {
        Store::insert_project_trajectory(self, trajectory).await
    }

    async fn list_trajectories(
        &self,
        project_id: &str,
        goal_id: &str,
        limit: usize,
    ) -> Result<Vec<ProjectTrajectoryRow>> {
        Ok(Store::list_project_trajectories(self, project_id, goal_id)
            .await?
            .into_iter()
            .take(limit)
            .collect())
    }
}

struct ScopedSqliteProjectRepository {
    store: Store,
    owner_id: String,
}

impl ScopedSqliteProjectRepository {
    async fn ensure_owned(&self, id: &str) -> Result<()> {
        match self
            .store
            .resource_owner(crate::OwnedResource::Projects, id)
            .await?
        {
            Some(owner) if owner == crate::LEGACY_OWNER || owner == self.owner_id => Ok(()),
            Some(_) | None => Err(PhoenixError::NotFound {
                entity: "project",
                id: id.to_string(),
            }),
        }
    }
}

#[async_trait]
impl ProjectRepository for ScopedSqliteProjectRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ProjectRepository> {
        Arc::new(Self {
            store: self.store.clone(),
            owner_id: owner_id.to_string(),
        })
    }

    async fn create_project(&self, project: &ProjectRow) -> Result<()> {
        self.store.insert_project(project).await?;
        if !self
            .store
            .set_resource_owner(crate::OwnedResource::Projects, &project.id, &self.owner_id)
            .await?
        {
            return Err(PhoenixError::NotFound {
                entity: "project",
                id: project.id.clone(),
            });
        }
        Ok(())
    }

    async fn get_project(&self, id: &str) -> Result<Option<ProjectRow>> {
        match self
            .store
            .resource_owner(crate::OwnedResource::Projects, id)
            .await?
        {
            Some(owner) if owner == crate::LEGACY_OWNER || owner == self.owner_id => {
                self.store.get_project(id).await
            }
            Some(_) | None => Ok(None),
        }
    }

    async fn get_project_by_name(&self, name: &str) -> Result<Option<ProjectRow>> {
        let project = self.store.get_project_by_name(name).await?;
        if let Some(ref project) = project {
            match self
                .store
                .resource_owner(crate::OwnedResource::Projects, &project.id)
                .await?
            {
                Some(owner) if owner == crate::LEGACY_OWNER || owner == self.owner_id => {
                    Ok(Some(project.clone()))
                }
                _ => Ok(None),
            }
        } else {
            Ok(None)
        }
    }

    async fn list_projects(&self, limit: usize) -> Result<Vec<ProjectRow>> {
        let ids = self
            .store
            .list_owned_ids(crate::OwnedResource::Projects, &self.owner_id, limit)
            .await?;
        let allowed = ids.into_iter().collect::<std::collections::HashSet<_>>();
        Ok(self
            .store
            .list_projects(limit)
            .await?
            .into_iter()
            .filter(|row| allowed.contains(&row.id))
            .collect())
    }

    async fn update_project(&self, id: &str, patch: &ProjectPatch) -> Result<()> {
        self.ensure_owned(id).await?;
        ProjectRepository::update_project(&self.store, id, patch).await
    }

    async fn create_decision(&self, decision: &ProjectDecisionRow) -> Result<()> {
        self.ensure_owned(&decision.project_id).await?;
        self.store.insert_project_decision(decision).await
    }

    async fn list_decisions(
        &self,
        project_id: &str,
        limit: usize,
    ) -> Result<Vec<ProjectDecisionRow>> {
        self.ensure_owned(project_id).await?;
        self.store.list_project_decisions(project_id).await
    }

    async fn create_lock(&self, lock: &ProjectLockRow) -> Result<()> {
        self.ensure_owned(&lock.project_id).await?;
        self.store.insert_project_lock(lock).await
    }

    async fn get_lock(&self, project_id: &str, resource: &str) -> Result<Option<ProjectLockRow>> {
        self.ensure_owned(project_id).await?;
        ProjectRepository::get_lock(&self.store, project_id, resource).await
    }

    async fn list_locks(&self, project_id: &str) -> Result<Vec<ProjectLockRow>> {
        self.ensure_owned(project_id).await?;
        self.store.list_project_locks(project_id).await
    }

    async fn create_lock_request(&self, request: &ProjectLockRequestRow) -> Result<()> {
        self.ensure_owned(&request.project_id).await?;
        self.store.insert_project_lock_request(request).await
    }

    async fn list_lock_requests(&self, project_id: &str) -> Result<Vec<ProjectLockRequestRow>> {
        self.ensure_owned(project_id).await?;
        self.store.list_project_lock_requests(project_id).await
    }

    async fn create_handoff(&self, handoff: &ProjectHandoffRow) -> Result<()> {
        self.ensure_owned(&handoff.project_id).await?;
        self.store.insert_project_handoff(handoff).await
    }

    async fn list_handoffs(
        &self,
        project_id: &str,
        limit: usize,
    ) -> Result<Vec<ProjectHandoffRow>> {
        self.ensure_owned(project_id).await?;
        self.store.list_project_handoffs(project_id).await
    }

    async fn create_conflict(&self, conflict: &ProjectConflictRow) -> Result<()> {
        self.ensure_owned(&conflict.project_id).await?;
        self.store.insert_project_conflict(conflict).await
    }

    async fn list_conflicts(
        &self,
        project_id: &str,
        limit: usize,
    ) -> Result<Vec<ProjectConflictRow>> {
        self.ensure_owned(project_id).await?;
        self.store.list_project_conflicts(project_id).await
    }

    async fn create_checkpoint(&self, checkpoint: &ProjectCheckpointRow) -> Result<()> {
        self.ensure_owned(&checkpoint.project_id).await?;
        self.store.insert_project_checkpoint(checkpoint).await
    }

    async fn list_checkpoints(
        &self,
        project_id: &str,
        limit: usize,
    ) -> Result<Vec<ProjectCheckpointRow>> {
        self.ensure_owned(project_id).await?;
        self.store.list_project_checkpoints(project_id).await
    }

    async fn add_crew_member(&self, crew: &ProjectCrewRow) -> Result<()> {
        self.ensure_owned(&crew.project_id).await?;
        self.store
            .add_project_crew(&crew.project_id, &crew.agent, crew.role.as_deref())
            .await
    }

    async fn list_crew(&self, project_id: &str) -> Result<Vec<ProjectCrewRow>> {
        self.ensure_owned(project_id).await?;
        self.store.list_project_crew(project_id).await
    }

    async fn upsert_presence(&self, presence: &ProjectPresenceRow) -> Result<()> {
        self.ensure_owned(&presence.project_id).await?;
        self.store
            .set_project_presence(&presence.project_id, &presence.agent, &presence.status)
            .await
    }

    async fn list_presence(&self, project_id: &str) -> Result<Vec<ProjectPresenceRow>> {
        self.ensure_owned(project_id).await?;
        self.store.list_project_presence(project_id).await
    }

    async fn append_journal(&self, entry: &ProjectEventRow) -> Result<()> {
        self.ensure_owned(&entry.project_id).await?;
        self.store.append_project_event(entry).await.map(|_| ())
    }

    async fn list_journal(
        &self,
        project_id: &str,
        limit: usize,
    ) -> Result<Vec<ProjectEventRow>> {
        self.ensure_owned(project_id).await?;
        self.store.list_project_events(project_id, limit).await
    }

    async fn create_trajectory(&self, trajectory: &ProjectTrajectoryRow) -> Result<()> {
        self.ensure_owned(&trajectory.project_id).await?;
        self.store.insert_project_trajectory(trajectory).await
    }

    async fn list_trajectories(
        &self,
        project_id: &str,
        goal_id: &str,
        limit: usize,
    ) -> Result<Vec<ProjectTrajectoryRow>> {
        self.ensure_owned(project_id).await?;
        Ok(self
            .store
            .list_project_trajectories(project_id, goal_id)
            .await?
            .into_iter()
            .take(limit)
            .collect())
    }
}
