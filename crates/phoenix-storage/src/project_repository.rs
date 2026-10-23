//! Backend-neutral persistence contract for projects.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use std::sync::Arc;

use crate::{ProjectRow, ProjectDecisionRow, ProjectLockRow, ProjectLockRequestRow, ProjectHandoffRow, ProjectConflictRow, ProjectCheckpointRow, ProjectCrewRow, ProjectPresenceRow, ProjectJournalRow, ProjectTrajectoryRow, Store};

#[async_trait]
pub trait ProjectRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ProjectRepository>;

    // Projects
    async fn create_project(&self, project: &ProjectRow) -> Result<()>;
    async fn get_project(&self, id: &str) -> Result<Option<ProjectRow>>;
    async fn get_project_by_name(&self, name: &str) -> Result<Option<ProjectRow>>;
    async fn list_projects(&self, limit: usize) -> Result<Vec<ProjectRow>>;
    async fn update_project(&self, id: &str, patch: &crate::ProjectPatch) -> Result<()>;

    // Decisions
    async fn create_decision(&self, decision: &ProjectDecisionRow) -> Result<()>;
    async fn list_decisions(&self, project_id: &str, limit: usize) -> Result<Vec<ProjectDecisionRow>>;

    // Locks
    async fn create_lock(&self, lock: &ProjectLockRow) -> Result<()>;
    async fn get_lock(&self, project_id: &str, resource: &str) -> Result<Option<ProjectLockRow>>;
    async fn list_locks(&self, project_id: &str) -> Result<Vec<ProjectLockRow>>;
    async fn create_lock_request(&self, request: &ProjectLockRequestRow) -> Result<()>;
    async fn list_lock_requests(&self, project_id: &str) -> Result<Vec<ProjectLockRequestRow>>;

    // Handoffs
    async fn create_handoff(&self, handoff: &ProjectHandoffRow) -> Result<()>;
    async fn list_handoffs(&self, project_id: &str, limit: usize) -> Result<Vec<ProjectHandoffRow>>;

    // Conflicts
    async fn create_conflict(&self, conflict: &ProjectConflictRow) -> Result<()>;
    async fn list_conflicts(&self, project_id: &str, limit: usize) -> Result<Vec<ProjectConflictRow>>;

    // Checkpoints
    async fn create_checkpoint(&self, checkpoint: &ProjectCheckpointRow) -> Result<()>;
    async fn list_checkpoints(&self, project_id: &str, limit: usize) -> Result<Vec<ProjectCheckpointRow>>;

    // Crew
    async fn add_crew_member(&self, crew: &ProjectCrewRow) -> Result<()>;
    async fn list_crew(&self, project_id: &str) -> Result<Vec<ProjectCrewRow>>;

    // Presence
    async fn upsert_presence(&self, presence: &ProjectPresenceRow) -> Result<()>;
    async fn list_presence(&self, project_id: &str) -> Result<Vec<ProjectPresenceRow>>;

    // Journal
    async fn append_journal(&self, entry: &ProjectJournalRow) -> Result<()>;
    async fn list_journal(&self, project_id: &str, limit: usize) -> Result<Vec<ProjectJournalRow>>;

    // Trajectories
    async fn create_trajectory(&self, trajectory: &ProjectTrajectoryRow) -> Result<()>;
    async fn list_trajectories(&self, project_id: &str, limit: usize) -> Result<Vec<ProjectTrajectoryRow>>;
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
        Store::create_project(self, project).await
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

    async fn update_project(&self, id: &str, patch: &crate::ProjectPatch) -> Result<()> {
        Store::update_project(self, id, patch).await
    }

    async fn create_decision(&self, decision: &ProjectDecisionRow) -> Result<()> {
        Store::create_decision(self, decision).await
    }

    async fn list_decisions(&self, project_id: &str, limit: usize) -> Result<Vec<ProjectDecisionRow>> {
        Store::list_decisions(self, project_id, limit).await
    }

    async fn create_lock(&self, lock: &ProjectLockRow) -> Result<()> {
        Store::create_lock(self, lock).await
    }

    async fn get_lock(&self, project_id: &str, resource: &str) -> Result<Option<ProjectLockRow>> {
        Store::get_lock(self, project_id, resource).await
    }

    async fn list_locks(&self, project_id: &str) -> Result<Vec<ProjectLockRow>> {
        Store::list_locks(self, project_id).await
    }

    async fn create_lock_request(&self, request: &ProjectLockRequestRow) -> Result<()> {
        Store::create_lock_request(self, request).await
    }

    async fn list_lock_requests(&self, project_id: &str) -> Result<Vec<ProjectLockRequestRow>> {
        Store::list_lock_requests(self, project_id).await
    }

    async fn create_handoff(&self, handoff: &ProjectHandoffRow) -> Result<()> {
        Store::create_handoff(self, handoff).await
    }

    async fn list_handoffs(&self, project_id: &str, limit: usize) -> Result<Vec<ProjectHandoffRow>> {
        Store::list_handoffs(self, project_id, limit).await
    }

    async fn create_conflict(&self, conflict: &ProjectConflictRow) -> Result<()> {
        Store::create_conflict(self, conflict).await
    }

    async fn list_conflicts(&self, project_id: &str, limit: usize) -> Result<Vec<ProjectConflictRow>> {
        Store::list_conflicts(self, project_id, limit).await
    }

    async fn create_checkpoint(&self, checkpoint: &ProjectCheckpointRow) -> Result<()> {
        Store::create_checkpoint(self, checkpoint).await
    }

    async fn list_checkpoints(&self, project_id: &str, limit: usize) -> Result<Vec<ProjectCheckpointRow>> {
        Store::list_checkpoints(self, project_id, limit).await
    }

    async fn add_crew_member(&self, crew: &ProjectCrewRow) -> Result<()> {
        Store::add_crew_member(self, crew).await
    }

    async fn list_crew(&self, project_id: &str) -> Result<Vec<ProjectCrewRow>> {
        Store::list_crew(self, project_id).await
    }

    async fn upsert_presence(&self, presence: &ProjectPresenceRow) -> Result<()> {
        Store::upsert_presence(self, presence).await
    }

    async fn list_presence(&self, project_id: &str) -> Result<Vec<ProjectPresenceRow>> {
        Store::list_presence(self, project_id).await
    }

    async fn append_journal(&self, entry: &ProjectJournalRow) -> Result<()> {
        Store::append_journal(self, entry).await
    }

    async fn list_journal(&self, project_id: &str, limit: usize) -> Result<Vec<ProjectJournalRow>> {
        Store::list_journal(self, project_id, limit).await
    }

    async fn create_trajectory(&self, trajectory: &ProjectTrajectoryRow) -> Result<()> {
        Store::create_trajectory(self, trajectory).await
    }

    async fn list_trajectories(&self, project_id: &str, limit: usize) -> Result<Vec<ProjectTrajectoryRow>> {
        Store::list_trajectories(self, project_id, limit).await
    }
}

struct ScopedSqliteProjectRepository {
    store: Store,
    owner_id: String,
}

impl ScopedSqliteProjectRepository {
    async fn ensure_owned(&self, id: &str) -> Result<()> {
        match self.store.resource_owner(crate::OwnedResource::Projects, id).await? {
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
        self.store.create_project(project).await?;
        if !self.store.set_resource_owner(crate::OwnedResource::Projects, &project.id, &self.owner_id).await? {
            return Err(PhoenixError::NotFound {
                entity: "project",
                id: project.id.clone(),
            });
        }
        Ok(())
    }

    async fn get_project(&self, id: &str) -> Result<Option<ProjectRow>> {
        match self.store.resource_owner(crate::OwnedResource::Projects, id).await? {
            Some(owner) if owner == crate::LEGACY_OWNER || owner == self.owner_id => {
                self.store.get_project(id).await
            }
            Some(_) | None => Ok(None),
        }
    }

    async fn get_project_by_name(&self, name: &str) -> Result<Option<ProjectRow>> {
        let project = self.store.get_project_by_name(name).await?;
        if let Some(ref p) = project {
            match self.store.resource_owner(crate::OwnedResource::Projects, &p.id).await? {
                Some(owner) if owner == crate::LEGACY_OWNER || owner == self.owner_id => Ok(project),
                _ => Ok(None),
            }
        } else {
            Ok(None)
        }
    }

    async fn list_projects(&self, limit: usize) -> Result<Vec<ProjectRow>> {
        let ids = self.store.list_owned_ids(crate::OwnedResource::Projects, &self.owner_id, limit).await?;
        let allowed = ids.into_iter().collect::<std::collections::HashSet<_>>();
        Ok(self.store.list_projects(limit).await?
            .into_iter()
            .filter(|row| allowed.contains(&row.id))
            .collect())
    }

    async fn update_project(&self, id: &str, patch: &crate::ProjectPatch) -> Result<()> {
        self.ensure_owned(id).await?;
        self.store.update_project(id, patch).await
    }

    async fn create_decision(&self, decision: &ProjectDecisionRow) -> Result<()> {
        self.ensure_owned(&decision.project_id).await?;
        self.store.create_decision(decision).await
    }

    async fn list_decisions(&self, project_id: &str, limit: usize) -> Result<Vec<ProjectDecisionRow>> {
        self.ensure_owned(project_id).await?;
        self.store.list_decisions(project_id, limit).await
    }

    async fn create_lock(&self, lock: &ProjectLockRow) -> Result<()> {
        self.ensure_owned(&lock.project_id).await?;
        self.store.create_lock(lock).await
    }

    async fn get_lock(&self, project_id: &str, resource: &str) -> Result<Option<ProjectLockRow>> {
        self.ensure_owned(project_id).await?;
        self.store.get_lock(project_id, resource).await
    }

    async fn list_locks(&self, project_id: &str) -> Result<Vec<ProjectLockRow>> {
        self.ensure_owned(project_id).await?;
        self.store.list_locks(project_id).await
    }

    async fn create_lock_request(&self, request: &ProjectLockRequestRow) -> Result<()> {
        self.ensure_owned(&request.project_id).await?;
        self.store.create_lock_request(request).await
    }

    async fn list_lock_requests(&self, project_id: &str) -> Result<Vec<ProjectLockRequestRow>> {
        self.ensure_owned(project_id).await?;
        self.store.list_lock_requests(project_id).await
    }

    async fn create_handoff(&self, handoff: &ProjectHandoffRow) -> Result<()> {
        self.ensure_owned(&handoff.project_id).await?;
        self.store.create_handoff(handoff).await
    }

    async fn list_handoffs(&self, project_id: &str, limit: usize) -> Result<Vec<ProjectHandoffRow>> {
        self.ensure_owned(project_id).await?;
        self.store.list_handoffs(project_id, limit).await
    }

    async fn create_conflict(&self, conflict: &ProjectConflictRow) -> Result<()> {
        self.ensure_owned(&conflict.project_id).await?;
        self.store.create_conflict(conflict).await
    }

    async fn list_conflicts(&self, project_id: &str, limit: usize) -> Result<Vec<ProjectConflictRow>> {
        self.ensure_owned(project_id).await?;
        self.store.list_conflicts(project_id, limit).await
    }

    async fn create_checkpoint(&self, checkpoint: &ProjectCheckpointRow) -> Result<()> {
        self.ensure_owned(&checkpoint.project_id).await?;
        self.store.create_checkpoint(checkpoint).await
    }

    async fn list_checkpoints(&self, project_id: &str, limit: usize) -> Result<Vec<ProjectCheckpointRow>> {
        self.ensure_owned(project_id).await?;
        self.store.list_checkpoints(project_id, limit).await
    }

    async fn add_crew_member(&self, crew: &ProjectCrewRow) -> Result<()> {
        self.ensure_owned(&crew.project_id).await?;
        self.store.add_crew_member(crew).await
    }

    async fn list_crew(&self, project_id: &str) -> Result<Vec<ProjectCrewRow>> {
        self.ensure_owned(project_id).await?;
        self.store.list_crew(project_id).await
    }

    async fn upsert_presence(&self, presence: &ProjectPresenceRow) -> Result<()> {
        self.ensure_owned(&presence.project_id).await?;
        self.store.upsert_presence(presence).await
    }

    async fn list_presence(&self, project_id: &str) -> Result<Vec<ProjectPresenceRow>> {
        self.ensure_owned(project_id).await?;
        self.store.list_presence(project_id).await
    }

    async fn append_journal(&self, entry: &ProjectJournalRow) -> Result<()> {
        self.ensure_owned(&entry.project_id).await?;
        self.store.append_journal(entry).await
    }

    async fn list_journal(&self, project_id: &str, limit: usize) -> Result<Vec<ProjectJournalRow>> {
        self.ensure_owned(project_id).await?;
        self.store.list_journal(project_id, limit).await
    }

    async fn create_trajectory(&self, trajectory: &ProjectTrajectoryRow) -> Result<()> {
        self.ensure_owned(&trajectory.project_id).await?;
        self.store.create_trajectory(trajectory).await
    }

    async fn list_trajectories(&self, project_id: &str, limit: usize) -> Result<Vec<ProjectTrajectoryRow>> {
        self.ensure_owned(project_id).await?;
        self.store.list_trajectories(project_id, limit).await
    }
}