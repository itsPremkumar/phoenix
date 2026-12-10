// Fragment of the compat Store facade (split from store.rs; public API unchanged).
// `super::*` re-exposes the parent's items: Store, parse_key, unavailable,
// and the core_records/memory_types re-exports that the original file relied on.
use super::*;
use crate::*;
use phoenix_core::PhoenixError;

impl Store {
    pub async fn assign_project_member(
        &self,
        project_id: &str,
        bot_id: &str,
        role: &str,
        assigned_by: Option<&str>,
    ) -> phoenix_core::Result<crate::bot_led::ProjectMemberRow> {
        let created_at = chrono::Utc::now().to_rfc3339();
        if role == crate::bot_led::ROLE_LEAD {
            for m in self.list_project_members(project_id).await? {
                if m.role == crate::bot_led::ROLE_LEAD && m.bot_id != bot_id {
                    self.repositories
                        .projects
                        .update_domain_row(
                            "crew",
                            project_id,
                            &format!("{project_id}:{}", m.bot_id),
                            serde_json::json!({"role": crate::bot_led::ROLE_ENGINEER}),
                        )
                        .await?;
                }
            }
        }
        self.repositories
            .projects
            .put_domain_row(
                "crew",
                serde_json::json!({
                    "project_id": project_id,
                    "agent": bot_id,
                    "role": role,
                    "state": "active",
                    "assigned_by": assigned_by,
                    "joined_at": created_at,
                }),
            )
            .await?;
        Ok(crate::bot_led::ProjectMemberRow {
            id: format!("{project_id}:{bot_id}"),
            project_id: project_id.to_string(),
            bot_id: bot_id.to_string(),
            role: role.to_string(),
            state: "active".to_string(),
            assigned_by: assigned_by.map(str::to_string),
            created_at,
        })
    }

    pub async fn project_lead(
        &self,
        project_id: &str,
    ) -> phoenix_core::Result<Option<crate::bot_led::ProjectMemberRow>> {
        let members = self.list_project_members(project_id).await?;
        Ok(members
            .into_iter()
            .find(|m| m.role == crate::bot_led::ROLE_LEAD))
    }

    pub async fn list_project_members(
        &self,
        project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::bot_led::ProjectMemberRow>> {
        let rows = self
            .repositories
            .projects
            .list_domain_rows("crew", project_id)
            .await?;
        let text = |v: &serde_json::Value, k: &str| {
            v.get(k)
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        };
        Ok(rows
            .iter()
            .filter(|v| text(v, "state").as_deref() != Some("removed"))
            .filter_map(|v| {
                let bot_id = text(v, "agent")?;
                Some(crate::bot_led::ProjectMemberRow {
                    id: format!("{project_id}:{bot_id}"),
                    project_id: project_id.to_string(),
                    role: text(v, "role").unwrap_or_else(|| crate::bot_led::ROLE_ENGINEER.into()),
                    state: text(v, "state").unwrap_or_else(|| "active".into()),
                    assigned_by: text(v, "assigned_by"),
                    created_at: text(v, "joined_at").unwrap_or_default(),
                    bot_id,
                })
            })
            .collect())
    }

    pub async fn remove_project_member(
        &self,
        project_id: &str,
        bot_id: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .projects
            .remove_domain_row("crew", project_id, bot_id)
            .await
    }

    pub async fn list_groups_by_project(
        &self,
        project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupRow>> {
        self.repositories
            .group_graph
            .list_groups_by_project(project_id)
            .await
    }

    pub async fn set_group_project(
        &self,
        id: &str,
        project_id: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .set_group_project(id, project_id)
            .await
    }

    pub async fn upsert_project_instruction(
        &self,
        _id: &str,
        _project_id: &str,
        _owner_id: Option<&str>,
        _body: &str,
    ) -> phoenix_core::Result<crate::project_instructions::ProjectInstructionRow> {
        unavailable("upsert_project_instruction")
    }

    pub async fn list_project_instructions(
        &self,
        _project_id: &str,
        _owner_id: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::project_instructions::ProjectInstructionRow>> {
        unavailable("list_project_instructions")
    }

    pub async fn remove_project_instruction(&self, _id: &str) -> phoenix_core::Result<bool> {
        unavailable("remove_project_instruction")
    }

    pub async fn attach_project_thread(
        &self,
        _project_id: &str,
        _thread_id: &str,
        _owner_id: Option<&str>,
    ) -> phoenix_core::Result<crate::project_instructions::ProjectThreadRow> {
        unavailable("attach_project_thread")
    }

    pub async fn detach_project_thread(
        &self,
        _project_id: &str,
        _thread_id: &str,
    ) -> phoenix_core::Result<bool> {
        unavailable("detach_project_thread")
    }

    pub async fn list_project_threads(
        &self,
        _project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::project_instructions::ProjectThreadRow>> {
        unavailable("list_project_threads")
    }

    pub async fn project_for_thread(
        &self,
        _thread_id: &str,
    ) -> phoenix_core::Result<Option<crate::project_instructions::ProjectThreadRow>> {
        unavailable("project_for_thread")
    }

    pub async fn insert_project(
        &self,
        project: &crate::projects::ProjectRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.projects.create_project(project).await
    }

    pub async fn get_project(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::projects::ProjectRow>> {
        self.repositories.projects.get_project(id).await
    }

    pub async fn get_project_by_name(
        &self,
        name: &str,
    ) -> phoenix_core::Result<Option<crate::projects::ProjectRow>> {
        self.repositories.projects.get_project_by_name(name).await
    }

    pub async fn list_projects(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectRow>> {
        self.repositories.projects.list_projects(limit).await
    }

    pub async fn update_project(
        &self,
        id: &str,
        name: Option<&str>,
        description: Option<&str>,
        constitution: Option<&str>,
        phase: Option<&str>,
        state: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .projects
            .update_project(id, name, description, constitution, phase, state)
            .await
    }

    pub async fn set_project_archived(
        &self,
        id: &str,
        archived: bool,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .projects
            .set_project_archived(id, archived)
            .await
    }

    pub async fn insert_project_decision(
        &self,
        decision: &crate::projects::ProjectDecisionRow,
    ) -> phoenix_core::Result<()> {
        let val = serde_json::to_value(decision)
            .map_err(|e| phoenix_core::PhoenixError::Storage(e.to_string()))?;
        self.repositories
            .projects
            .put_domain_row("decisions", val)
            .await
    }

    pub async fn list_project_decisions(
        &self,
        project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectDecisionRow>> {
        let rows = self
            .repositories
            .projects
            .list_domain_rows("decisions", project_id)
            .await?;
        rows.into_iter()
            .map(|v| {
                serde_json::from_value(v)
                    .map_err(|e| phoenix_core::PhoenixError::Storage(e.to_string()))
            })
            .collect()
    }

    pub async fn decide_project_decision(
        &self,
        _id: &str,
        _state: &str,
    ) -> phoenix_core::Result<bool> {
        unavailable("decide_project_decision")
    }

    pub async fn insert_project_lock(
        &self,
        _lock: &crate::projects::ProjectLockRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_project_lock")
    }

    pub async fn list_project_locks(
        &self,
        _project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectLockRow>> {
        unavailable("list_project_locks")
    }

    pub async fn release_project_lock(&self, _id: &str) -> phoenix_core::Result<bool> {
        unavailable("release_project_lock")
    }

    pub async fn insert_project_lock_request(
        &self,
        _request: &crate::projects::ProjectLockRequestRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_project_lock_request")
    }

    pub async fn list_project_lock_requests(
        &self,
        _project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectLockRequestRow>> {
        unavailable("list_project_lock_requests")
    }

    pub async fn resolve_project_lock_request(
        &self,
        _id: &str,
        _state: &str,
    ) -> phoenix_core::Result<bool> {
        unavailable("resolve_project_lock_request")
    }

    pub async fn insert_project_handoff(
        &self,
        _handoff: &crate::projects::ProjectHandoffRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_project_handoff")
    }

    pub async fn list_project_handoffs(
        &self,
        _project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectHandoffRow>> {
        unavailable("list_project_handoffs")
    }

    pub async fn accept_project_handoff(&self, _id: &str) -> phoenix_core::Result<bool> {
        unavailable("accept_project_handoff")
    }

    pub async fn insert_project_conflict(
        &self,
        _conflict: &crate::projects::ProjectConflictRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_project_conflict")
    }

    pub async fn list_project_conflicts(
        &self,
        _project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectConflictRow>> {
        unavailable("list_project_conflicts")
    }

    pub async fn resolve_project_conflict(
        &self,
        _id: &str,
        _resolution: &str,
    ) -> phoenix_core::Result<bool> {
        unavailable("resolve_project_conflict")
    }

    pub async fn insert_project_checkpoint(
        &self,
        _checkpoint: &crate::projects::ProjectCheckpointRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_project_checkpoint")
    }

    pub async fn list_project_checkpoints(
        &self,
        _project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectCheckpointRow>> {
        unavailable("list_project_checkpoints")
    }

    pub async fn insert_project_claim(
        &self,
        _claim: &crate::projects::ProjectClaimRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_project_claim")
    }

    pub async fn list_project_claims(
        &self,
        _project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectClaimRow>> {
        unavailable("list_project_claims")
    }

    pub async fn insert_project_evidence(
        &self,
        _evidence: &crate::projects::ProjectEvidenceRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_project_evidence")
    }

    pub async fn list_project_evidence(
        &self,
        _claim_id: &str,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectEvidenceRow>> {
        unavailable("list_project_evidence")
    }

    pub async fn insert_project_approval(
        &self,
        _approval: &crate::projects::ProjectApprovalRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_project_approval")
    }

    pub async fn list_project_approvals(
        &self,
        _project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectApprovalRow>> {
        unavailable("list_project_approvals")
    }

    pub async fn resolve_project_approval(
        &self,
        _id: &str,
        _decision: &str,
        _decided_by: &str,
    ) -> phoenix_core::Result<bool> {
        unavailable("resolve_project_approval")
    }

    pub async fn add_project_crew(
        &self,
        _project_id: &str,
        _agent: &str,
        _role: Option<&str>,
    ) -> phoenix_core::Result<()> {
        unavailable("add_project_crew")
    }

    pub async fn remove_project_crew(
        &self,
        _project_id: &str,
        _agent: &str,
    ) -> phoenix_core::Result<bool> {
        unavailable("remove_project_crew")
    }

    pub async fn list_project_crew(
        &self,
        _project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectCrewRow>> {
        unavailable("list_project_crew")
    }

    pub async fn set_project_presence(
        &self,
        _project_id: &str,
        _agent: &str,
        _status: &str,
    ) -> phoenix_core::Result<()> {
        unavailable("set_project_presence")
    }

    pub async fn list_project_presence(
        &self,
        _project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectPresenceRow>> {
        unavailable("list_project_presence")
    }

    pub async fn append_project_event(
        &self,
        _event: &crate::projects::ProjectEventRow,
    ) -> phoenix_core::Result<i64> {
        unavailable("append_project_event")
    }

    pub async fn list_project_events(
        &self,
        _project_id: &str,
        _limit: usize,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectEventRow>> {
        unavailable("list_project_events")
    }

    pub async fn insert_project_goal(
        &self,
        _goal: &crate::projects::ProjectGoalRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_project_goal")
    }

    pub async fn list_project_goals(
        &self,
        _project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectGoalRow>> {
        unavailable("list_project_goals")
    }

    pub async fn update_project_goal_state(
        &self,
        _id: &str,
        _state: &str,
    ) -> phoenix_core::Result<bool> {
        unavailable("update_project_goal_state")
    }

    pub async fn insert_project_trajectory(
        &self,
        _trajectory: &crate::projects::ProjectTrajectoryRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_project_trajectory")
    }

    pub async fn list_project_trajectories(
        &self,
        _project_id: &str,
        _goal_id: &str,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectTrajectoryRow>> {
        unavailable("list_project_trajectories")
    }
}

#[async_trait::async_trait]
impl crate::ProjectRepository for Store {
    forward_scoped_to!(projects, ProjectRepository);
    async fn create_project(&self, project: &crate::ProjectRow) -> phoenix_core::Result<()> {
        self.repositories.projects.create_project(project).await
    }
    async fn upsert_project(&self, project: &crate::ProjectRow) -> phoenix_core::Result<()> {
        self.repositories.projects.upsert_project(project).await
    }
    async fn get_project(&self, id: &str) -> phoenix_core::Result<Option<crate::ProjectRow>> {
        self.repositories.projects.get_project(id).await
    }
    async fn get_project_by_name(
        &self,
        name: &str,
    ) -> phoenix_core::Result<Option<crate::ProjectRow>> {
        self.repositories.projects.get_project_by_name(name).await
    }
    async fn list_projects(&self, limit: usize) -> phoenix_core::Result<Vec<crate::ProjectRow>> {
        self.repositories.projects.list_projects(limit).await
    }
    async fn update_project(
        &self,
        id: &str,
        name: Option<&str>,
        description: Option<&str>,
        constitution: Option<&str>,
        phase: Option<&str>,
        state: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .projects
            .update_project(id, name, description, constitution, phase, state)
            .await
    }
    async fn set_project_archived(&self, id: &str, archived: bool) -> phoenix_core::Result<bool> {
        self.repositories
            .projects
            .set_project_archived(id, archived)
            .await
    }
    async fn remove_project(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.projects.remove_project(id).await
    }
    async fn list_domain_rows(
        &self,
        kind: &str,
        project_id: &str,
    ) -> phoenix_core::Result<Vec<serde_json::Value>> {
        self.repositories
            .projects
            .list_domain_rows(kind, project_id)
            .await
    }
    async fn put_domain_row(&self, kind: &str, row: serde_json::Value) -> phoenix_core::Result<()> {
        self.repositories.projects.put_domain_row(kind, row).await
    }
    async fn update_domain_row(
        &self,
        kind: &str,
        project_id: &str,
        id: &str,
        patch: serde_json::Value,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .projects
            .update_domain_row(kind, project_id, id, patch)
            .await
    }
    async fn remove_domain_row(
        &self,
        kind: &str,
        project_id: &str,
        id: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .projects
            .remove_domain_row(kind, project_id, id)
            .await
    }
}
