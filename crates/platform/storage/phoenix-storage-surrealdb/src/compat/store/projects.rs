// Fragment of the compat Store facade (split from store.rs; public API unchanged).
// `super::*` re-exposes the parent's items: Store, parse_key, unavailable,
// and the core_records/memory_types re-exports that the original file relied on.
use super::*;
use crate::*;
use phoenix_core::PhoenixError;

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
    pub async fn project_lead(
        &self,
        project_id: &str,
    ) -> phoenix_core::Result<Option<crate::bot_led::ProjectMemberRow>> {
        let members = self.list_project_members(project_id).await?;
        Ok(members
            .into_iter()
            .find(|m| m.role == crate::bot_led::ROLE_LEAD))
    }

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
    pub async fn list_groups_by_project(
        &self,
        project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupRow>> {
        self.repositories
            .group_graph
            .list_groups_by_project(project_id)
            .await
    }

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
    pub async fn upsert_project_instruction(
        &self,
        id: &str,
        project_id: &str,
        owner_id: Option<&str>,
        body: &str,
    ) -> phoenix_core::Result<crate::project_instructions::ProjectInstructionRow> {
        unavailable("upsert_project_instruction")
    }

    #[allow(unused_variables)]
    pub async fn list_project_instructions(
        &self,
        project_id: &str,
        owner_id: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::project_instructions::ProjectInstructionRow>> {
        unavailable("list_project_instructions")
    }

    #[allow(unused_variables)]
    pub async fn remove_project_instruction(&self, id: &str) -> phoenix_core::Result<bool> {
        unavailable("remove_project_instruction")
    }

    #[allow(unused_variables)]
    pub async fn attach_project_thread(
        &self,
        project_id: &str,
        thread_id: &str,
        owner_id: Option<&str>,
    ) -> phoenix_core::Result<crate::project_instructions::ProjectThreadRow> {
        unavailable("attach_project_thread")
    }

    #[allow(unused_variables)]
    pub async fn detach_project_thread(
        &self,
        project_id: &str,
        thread_id: &str,
    ) -> phoenix_core::Result<bool> {
        unavailable("detach_project_thread")
    }

    #[allow(unused_variables)]
    pub async fn list_project_threads(
        &self,
        project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::project_instructions::ProjectThreadRow>> {
        unavailable("list_project_threads")
    }

    #[allow(unused_variables)]
    pub async fn project_for_thread(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Option<crate::project_instructions::ProjectThreadRow>> {
        unavailable("project_for_thread")
    }

    #[allow(unused_variables)]
    pub async fn insert_project(
        &self,
        project: &crate::projects::ProjectRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.projects.create_project(project).await
    }

    #[allow(unused_variables)]
    pub async fn get_project(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::projects::ProjectRow>> {
        self.repositories.projects.get_project(id).await
    }

    #[allow(unused_variables)]
    pub async fn get_project_by_name(
        &self,
        name: &str,
    ) -> phoenix_core::Result<Option<crate::projects::ProjectRow>> {
        self.repositories.projects.get_project_by_name(name).await
    }

    #[allow(unused_variables)]
    pub async fn list_projects(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectRow>> {
        self.repositories.projects.list_projects(limit).await
    }

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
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

    #[allow(unused_variables)]
    pub async fn decide_project_decision(
        &self,
        id: &str,
        state: &str,
    ) -> phoenix_core::Result<bool> {
        unavailable("decide_project_decision")
    }

    #[allow(unused_variables)]
    pub async fn insert_project_lock(
        &self,
        lock: &crate::projects::ProjectLockRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_project_lock")
    }

    #[allow(unused_variables)]
    pub async fn list_project_locks(
        &self,
        project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectLockRow>> {
        unavailable("list_project_locks")
    }

    #[allow(unused_variables)]
    pub async fn release_project_lock(&self, id: &str) -> phoenix_core::Result<bool> {
        unavailable("release_project_lock")
    }

    #[allow(unused_variables)]
    pub async fn insert_project_lock_request(
        &self,
        request: &crate::projects::ProjectLockRequestRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_project_lock_request")
    }

    #[allow(unused_variables)]
    pub async fn list_project_lock_requests(
        &self,
        project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectLockRequestRow>> {
        unavailable("list_project_lock_requests")
    }

    #[allow(unused_variables)]
    pub async fn resolve_project_lock_request(
        &self,
        id: &str,
        state: &str,
    ) -> phoenix_core::Result<bool> {
        unavailable("resolve_project_lock_request")
    }

    #[allow(unused_variables)]
    pub async fn insert_project_handoff(
        &self,
        handoff: &crate::projects::ProjectHandoffRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_project_handoff")
    }

    #[allow(unused_variables)]
    pub async fn list_project_handoffs(
        &self,
        project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectHandoffRow>> {
        unavailable("list_project_handoffs")
    }

    #[allow(unused_variables)]
    pub async fn accept_project_handoff(&self, id: &str) -> phoenix_core::Result<bool> {
        unavailable("accept_project_handoff")
    }

    #[allow(unused_variables)]
    pub async fn insert_project_conflict(
        &self,
        conflict: &crate::projects::ProjectConflictRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_project_conflict")
    }

    #[allow(unused_variables)]
    pub async fn list_project_conflicts(
        &self,
        project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectConflictRow>> {
        unavailable("list_project_conflicts")
    }

    #[allow(unused_variables)]
    pub async fn resolve_project_conflict(
        &self,
        id: &str,
        resolution: &str,
    ) -> phoenix_core::Result<bool> {
        unavailable("resolve_project_conflict")
    }

    #[allow(unused_variables)]
    pub async fn insert_project_checkpoint(
        &self,
        checkpoint: &crate::projects::ProjectCheckpointRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_project_checkpoint")
    }

    #[allow(unused_variables)]
    pub async fn list_project_checkpoints(
        &self,
        project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectCheckpointRow>> {
        unavailable("list_project_checkpoints")
    }

    #[allow(unused_variables)]
    pub async fn insert_project_claim(
        &self,
        claim: &crate::projects::ProjectClaimRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_project_claim")
    }

    #[allow(unused_variables)]
    pub async fn list_project_claims(
        &self,
        project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectClaimRow>> {
        unavailable("list_project_claims")
    }

    #[allow(unused_variables)]
    pub async fn insert_project_evidence(
        &self,
        evidence: &crate::projects::ProjectEvidenceRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_project_evidence")
    }

    #[allow(unused_variables)]
    pub async fn list_project_evidence(
        &self,
        claim_id: &str,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectEvidenceRow>> {
        unavailable("list_project_evidence")
    }

    #[allow(unused_variables)]
    pub async fn insert_project_approval(
        &self,
        approval: &crate::projects::ProjectApprovalRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_project_approval")
    }

    #[allow(unused_variables)]
    pub async fn list_project_approvals(
        &self,
        project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectApprovalRow>> {
        unavailable("list_project_approvals")
    }

    #[allow(unused_variables)]
    pub async fn resolve_project_approval(
        &self,
        id: &str,
        decision: &str,
        decided_by: &str,
    ) -> phoenix_core::Result<bool> {
        unavailable("resolve_project_approval")
    }

    #[allow(unused_variables)]
    pub async fn add_project_crew(
        &self,
        project_id: &str,
        agent: &str,
        role: Option<&str>,
    ) -> phoenix_core::Result<()> {
        unavailable("add_project_crew")
    }

    #[allow(unused_variables)]
    pub async fn remove_project_crew(
        &self,
        project_id: &str,
        agent: &str,
    ) -> phoenix_core::Result<bool> {
        unavailable("remove_project_crew")
    }

    #[allow(unused_variables)]
    pub async fn list_project_crew(
        &self,
        project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectCrewRow>> {
        unavailable("list_project_crew")
    }

    #[allow(unused_variables)]
    pub async fn set_project_presence(
        &self,
        project_id: &str,
        agent: &str,
        status: &str,
    ) -> phoenix_core::Result<()> {
        unavailable("set_project_presence")
    }

    #[allow(unused_variables)]
    pub async fn list_project_presence(
        &self,
        project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectPresenceRow>> {
        unavailable("list_project_presence")
    }

    #[allow(unused_variables)]
    pub async fn append_project_event(
        &self,
        event: &crate::projects::ProjectEventRow,
    ) -> phoenix_core::Result<i64> {
        unavailable("append_project_event")
    }

    #[allow(unused_variables)]
    pub async fn list_project_events(
        &self,
        project_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectEventRow>> {
        unavailable("list_project_events")
    }

    #[allow(unused_variables)]
    pub async fn insert_project_goal(
        &self,
        goal: &crate::projects::ProjectGoalRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_project_goal")
    }

    #[allow(unused_variables)]
    pub async fn list_project_goals(
        &self,
        project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectGoalRow>> {
        unavailable("list_project_goals")
    }

    #[allow(unused_variables)]
    pub async fn update_project_goal_state(
        &self,
        id: &str,
        state: &str,
    ) -> phoenix_core::Result<bool> {
        unavailable("update_project_goal_state")
    }

    #[allow(unused_variables)]
    pub async fn insert_project_trajectory(
        &self,
        trajectory: &crate::projects::ProjectTrajectoryRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_project_trajectory")
    }

    #[allow(unused_variables)]
    pub async fn list_project_trajectories(
        &self,
        project_id: &str,
        goal_id: &str,
    ) -> phoenix_core::Result<Vec<crate::projects::ProjectTrajectoryRow>> {
        unavailable("list_project_trajectories")
    }

#[async_trait::async_trait]
impl crate::ProjectRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn ProjectRepository> {
        self.repositories.projects.scoped_to(owner_id)
    }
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
