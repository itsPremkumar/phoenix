//! SurrealDB-backed compatibility facade over shared typed repositories.
//! This module opens no engine and never falls back to another database.
//! Legacy operations without a typed adapter fail explicitly with Unavailable;
//! their presence is not a claim of complete application storage parity.

pub use crate::core_records::*;
pub use crate::memory_types::{MemoryRow, PendingMemoryProposalRow};
use crate::*;
use phoenix_core::PhoenixError;

fn unavailable<T, E: From<PhoenixError>>(operation: &str) -> std::result::Result<T, E> {
    Err(PhoenixError::Unavailable(format!(
        "SurrealDB facade operation {operation} is not yet exposed by a typed repository"
    ))
    .into())
}

fn parse_key<T: std::str::FromStr>(raw: &str) -> phoenix_core::Result<T>
where
    T::Err: std::fmt::Display,
{
    raw.parse()
        .map_err(|error| PhoenixError::Invalid(format!("invalid record identifier: {error}")))
}

#[derive(Clone)]
pub struct Repositories {
    pub autopilot: std::sync::Arc<dyn crate::autopilot::AutopilotRepository>,
    pub batches: std::sync::Arc<dyn crate::batches::BatchRepository>,
    pub board: std::sync::Arc<dyn crate::BoardRepository>,
    pub effects: std::sync::Arc<dyn crate::effects::EffectsRepository>,
    pub jobs: std::sync::Arc<dyn crate::contracts::JobRepository>,
    pub agent_messages: std::sync::Arc<dyn crate::AgentMessageRepository>,
    pub approvals: std::sync::Arc<dyn crate::ApprovalRepository>,
    pub artifacts: std::sync::Arc<dyn crate::ArtifactRepository>,
    pub assessments: std::sync::Arc<dyn crate::AssessmentRepository>,
    pub assistants: std::sync::Arc<dyn crate::AssistantRepository>,
    pub audit: std::sync::Arc<dyn crate::AuditReadRepository>,
    pub automations: std::sync::Arc<dyn crate::AutomationRepository>,
    pub bot_config: std::sync::Arc<dyn crate::BotConfigRepository>,
    pub bots: std::sync::Arc<dyn crate::BotRepository>,
    pub capability_ledger: std::sync::Arc<dyn crate::CapabilityLedger>,
    pub capabilities: std::sync::Arc<dyn crate::CapabilityRepository>,
    pub company_os: std::sync::Arc<dyn crate::CompanyOsRepository>,
    pub context_windows: std::sync::Arc<dyn crate::ContextWindowRepository>,
    pub conversations: std::sync::Arc<dyn crate::ConversationRepository>,
    pub cron: std::sync::Arc<dyn crate::CronRepository>,
    pub cross_session: std::sync::Arc<dyn crate::CrossSessionRepository>,
    pub estops: std::sync::Arc<dyn crate::EstopRepository>,
    pub evolution: std::sync::Arc<dyn crate::EvolutionRepository>,
    pub experts: std::sync::Arc<dyn crate::ExpertRepository>,
    pub file_intents: std::sync::Arc<dyn crate::FileIntentRepository>,
    pub goal_contracts: std::sync::Arc<dyn crate::GoalContractRepository>,
    pub goals: std::sync::Arc<dyn crate::GoalRepository>,
    pub group_graph: std::sync::Arc<dyn crate::GroupGraphRepository>,
    pub identity: std::sync::Arc<dyn crate::IdentityRepository>,
    pub learning: std::sync::Arc<dyn crate::LearningRepository>,
    pub managed_subagents: std::sync::Arc<dyn crate::ManagedSubagentRepository>,
    pub mcp_tasks: std::sync::Arc<dyn crate::McpTaskRepository>,
    pub memory: std::sync::Arc<dyn crate::MemoryRepository>,
    pub mods: std::sync::Arc<dyn crate::ModRepository>,
    pub notifications: std::sync::Arc<dyn crate::NotificationRepository>,
    pub operations: std::sync::Arc<dyn crate::OperationsRepository>,
    pub overnight_runs: std::sync::Arc<dyn crate::OvernightRunRepository>,
    pub ownership: std::sync::Arc<dyn crate::OwnershipRepository>,
    pub peers: std::sync::Arc<dyn crate::PeerRepository>,
    pub plan_evolution: std::sync::Arc<dyn crate::PlanEvolutionRepository>,
    pub proactive_candidates: std::sync::Arc<dyn crate::ProactiveCandidateRepository>,
    pub projects: std::sync::Arc<dyn crate::ProjectRepository>,
    pub provider_diagnostics: std::sync::Arc<dyn crate::ProviderDiagnosticsRepository>,
    pub repair: std::sync::Arc<dyn crate::RepairRepository>,
    pub routing: std::sync::Arc<dyn crate::RoutingRepository>,
    pub run_recovery: std::sync::Arc<dyn crate::RunRecoveryRepository>,
    pub runs: std::sync::Arc<dyn crate::RunRepository>,
    pub scheduled_jobs: std::sync::Arc<dyn crate::ScheduledJobRepository>,
    pub scopes: std::sync::Arc<dyn crate::ScopeRepository>,
    pub scorecards: std::sync::Arc<dyn crate::ScorecardRepository>,
    pub session_search: std::sync::Arc<dyn crate::SessionSearchRepository>,
    pub session_snapshots: std::sync::Arc<dyn crate::SessionSnapshotRepository>,
    pub skills: std::sync::Arc<dyn crate::SkillRepository>,
    pub health: std::sync::Arc<dyn crate::StorageHealthRepository>,
    pub swarms: std::sync::Arc<dyn crate::SwarmRepository>,
    pub tasks: std::sync::Arc<dyn crate::TaskRepository>,
    pub tool_ledger: std::sync::Arc<dyn crate::ToolLedgerRepository>,
    pub unification: std::sync::Arc<crate::SurrealUnificationRepository>,
    pub usage: std::sync::Arc<dyn crate::UsageRepository>,
    pub war_rooms: std::sync::Arc<dyn crate::WarRoomRepository>,
    pub workflows: std::sync::Arc<dyn crate::WorkflowRepository>,
    pub worktrees: std::sync::Arc<dyn crate::WorktreeRepository>,
}

impl Repositories {
    pub fn scoped_to(&self, owner_id: &str) -> Self {
        Self {
            autopilot: self.autopilot.scoped_to(owner_id),
            batches: self.batches.scoped_to(owner_id),
            // The board is installation scoped: agents coordinate across owners.
            board: self.board.clone(),
            effects: self.effects.scoped_to(owner_id),
            jobs: self.jobs.scoped_to(owner_id),
            agent_messages: self.agent_messages.scoped_to(owner_id),
            approvals: self.approvals.scoped_to(owner_id),
            artifacts: self.artifacts.scoped_to(owner_id),
            assessments: self.assessments.scoped_to(owner_id),
            assistants: self.assistants.scoped_to(owner_id),
            audit: self.audit.clone(),
            automations: self.automations.clone(),
            bot_config: self.bot_config.scoped_to(owner_id),
            bots: self.bots.scoped_to(owner_id),
            capability_ledger: self.capability_ledger.scoped_to(owner_id),
            capabilities: self.capabilities.clone(),
            company_os: self.company_os.clone(),
            context_windows: self.context_windows.clone(),
            conversations: self.conversations.scoped_to(owner_id),
            cron: self.cron.scoped_to(owner_id),
            cross_session: self.cross_session.scoped_to(owner_id),
            estops: self.estops.clone(),
            evolution: self.evolution.scoped_to(owner_id),
            experts: self.experts.clone(),
            file_intents: self.file_intents.scoped_to(owner_id),
            goal_contracts: self.goal_contracts.scoped_to(owner_id),
            goals: self.goals.scoped_to(owner_id),
            group_graph: self.group_graph.clone(),
            identity: self.identity.clone(),
            learning: self.learning.clone(),
            managed_subagents: self.managed_subagents.scoped_to(owner_id),
            mcp_tasks: self.mcp_tasks.scoped_to(owner_id),
            memory: self.memory.scoped_to(owner_id),
            mods: self.mods.clone(),
            notifications: self.notifications.scoped_to(owner_id),
            operations: self.operations.clone(),
            overnight_runs: self.overnight_runs.scoped_to(owner_id),
            ownership: self.ownership.clone(),
            peers: self.peers.scoped_to(owner_id),
            plan_evolution: self.plan_evolution.scoped_to(owner_id),
            proactive_candidates: self.proactive_candidates.clone(),
            projects: self.projects.scoped_to(owner_id),
            provider_diagnostics: self.provider_diagnostics.scoped_to(owner_id),
            repair: self.repair.clone(),
            routing: self.routing.scoped_to(owner_id),
            run_recovery: self.run_recovery.scoped_to(owner_id),
            runs: self.runs.scoped_to(owner_id),
            scheduled_jobs: self.scheduled_jobs.clone(),
            scopes: self.scopes.scoped_to(owner_id),
            scorecards: self.scorecards.scoped_to(owner_id),
            session_search: self.session_search.scoped_to(owner_id),
            session_snapshots: self.session_snapshots.scoped_to(owner_id),
            skills: self.skills.clone(),
            health: self.health.scoped_to(owner_id),
            swarms: self.swarms.scoped_to(owner_id),
            tasks: self.tasks.scoped_to(owner_id),
            tool_ledger: self.tool_ledger.scoped_to(owner_id),
            unification: self.unification.clone(),
            usage: self.usage.scoped_to(owner_id),
            war_rooms: self.war_rooms.clone(),
            workflows: self.workflows.clone(),
            worktrees: self.worktrees.scoped_to(owner_id),
        }
    }
}

#[derive(Clone)]
pub struct Store {
    repositories: std::sync::Arc<Repositories>,
    owner_id: String,
}

impl Store {
    pub fn from_repositories(repositories: Repositories) -> Self {
        Self::from_repositories_for_owner(repositories, crate::LOCAL_OWNER_SCOPE)
    }
    pub fn from_repositories_for_owner(
        repositories: Repositories,
        owner_id: impl Into<String>,
    ) -> Self {
        Self {
            repositories: std::sync::Arc::new(repositories),
            owner_id: owner_id.into(),
        }
    }
    pub fn owner_id(&self) -> &str {
        &self.owner_id
    }
    pub fn repositories(&self) -> &Repositories {
        &self.repositories
    }
    pub fn scoped_to(&self, owner_id: &str) -> Self {
        Self {
            repositories: std::sync::Arc::new(self.repositories.scoped_to(owner_id)),
            owner_id: owner_id.into(),
        }
    }
    #[allow(unused_variables)]
    pub async fn record_affective(
        &self,
        scope: &str,
        mood: &str,
        intensity: f64,
        reason: Option<&str>,
        source_kind: Option<&str>,
    ) -> phoenix_core::Result<crate::affective::AffectiveRow> {
        unavailable("record_affective")
    }
    #[allow(unused_variables)]
    pub async fn list_affective(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::affective::AffectiveRow>> {
        unavailable("list_affective")
    }
    #[allow(unused_variables)]
    pub async fn mean_mood(&self, scope: &str) -> phoenix_core::Result<(f64, usize)> {
        unavailable("mean_mood")
    }
    #[allow(unused_variables)]
    pub async fn insert_scenario(
        &self,
        scope: &str,
        situation: &str,
        response: &str,
        outcome: Option<&str>,
    ) -> phoenix_core::Result<crate::affective::ScenarioRow> {
        unavailable("insert_scenario")
    }
    #[allow(unused_variables)]
    pub async fn recall_scenarios(
        &self,
        scope: &str,
        text: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::affective::ScenarioRow>> {
        unavailable("recall_scenarios")
    }
    #[allow(unused_variables)]
    pub async fn list_scenarios(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::affective::ScenarioRow>> {
        unavailable("list_scenarios")
    }
    #[allow(unused_variables)]
    pub async fn record_artifact_lineage(
        &self,
        thread_id: Option<phoenix_core::ThreadId>,
        run_id: Option<phoenix_core::RunId>,
        path: &str,
        kind: &str,
        content: &[u8],
        tool: Option<&str>,
    ) -> phoenix_core::Result<crate::artifacts::ArtifactLineage> {
        self.repositories
            .artifacts
            .record_artifact_lineage(thread_id, run_id, path, kind, content, tool)
            .await
    }
    #[allow(unused_variables)]
    pub async fn latest_artifact_digest(&self, path: &str) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .artifacts
            .latest_artifact_digest(path)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_artifact_lineage(
        &self,
        path: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::artifacts::ArtifactLineage>> {
        self.repositories
            .artifacts
            .list_artifact_lineage(path, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_run_artifacts(
        &self,
        run_id: phoenix_core::RunId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::artifacts::ArtifactLineage>> {
        self.repositories
            .artifacts
            .list_run_artifacts(run_id, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn create_assistant(
        &self,
        model: Option<&str>,
        name: Option<&str>,
        instructions: Option<&str>,
    ) -> phoenix_core::Result<crate::assistants::AssistantCompatRow> {
        self.repositories
            .assistants
            .create_assistant(model, name, instructions)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_assistants(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::assistants::AssistantCompatRow>> {
        self.repositories.assistants.list_assistants(limit).await
    }
    #[allow(unused_variables)]
    pub async fn get_assistant(
        &self,
        compat_id: &str,
    ) -> phoenix_core::Result<Option<crate::assistants::AssistantCompatRow>> {
        self.repositories.assistants.get_assistant(compat_id).await
    }
    #[allow(unused_variables)]
    pub async fn delete_assistant(&self, compat_id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .assistants
            .delete_assistant(compat_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn open_compat_thread(
        &self,
        assistant_id: Option<&str>,
    ) -> phoenix_core::Result<crate::assistants::CompatThreadRow> {
        self.repositories
            .assistants
            .open_compat_thread(assistant_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn get_compat_thread(
        &self,
        compat_id: &str,
    ) -> phoenix_core::Result<Option<crate::assistants::CompatThreadRow>> {
        self.repositories
            .assistants
            .get_compat_thread(compat_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_compat_threads(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::assistants::CompatThreadRow>> {
        self.repositories
            .assistants
            .list_compat_threads(limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn add_compat_message(
        &self,
        thread_id: &str,
        role: &str,
        text: &str,
    ) -> phoenix_core::Result<(String, String)> {
        self.repositories
            .assistants
            .add_compat_message(thread_id, role, text)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_compat_messages(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<(String, String, String, String)>> {
        self.repositories
            .assistants
            .list_compat_messages(thread_id, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn open_compat_run(
        &self,
        thread_id: &str,
        assistant_id: Option<&str>,
        input: &str,
    ) -> phoenix_core::Result<crate::assistants::CompatRunRow> {
        self.repositories
            .assistants
            .open_compat_run(thread_id, assistant_id, input)
            .await
    }
    #[allow(unused_variables)]
    pub async fn compat_run_state(
        &self,
        compat_id: &str,
    ) -> phoenix_core::Result<Option<(crate::assistants::CompatRunRow, String)>> {
        self.repositories
            .assistants
            .compat_run_state(compat_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_compat_runs(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::assistants::CompatRunRow>> {
        self.repositories
            .assistants
            .list_compat_runs(thread_id, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn append_audit_event(
        &self,
        event: &phoenix_core::AuditEvent,
    ) -> phoenix_core::Result<i64> {
        self.repositories.audit.append(&self.owner_id, event).await
    }
    #[allow(unused_variables)]
    pub async fn list_audit_events(
        &self,
        after: i64,
        limit: usize,
        kind: Option<phoenix_core::AuditKind>,
    ) -> phoenix_core::Result<Vec<crate::audit::AuditRow>> {
        self.repositories.audit.list_after(after, limit, kind).await
    }
    #[allow(unused_variables)]
    pub async fn list_recent_audit_events(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::audit::AuditRow>> {
        self.repositories.audit.list_recent(limit).await
    }
    #[allow(unused_variables)]
    pub async fn latest_audit_cursor(&self) -> phoenix_core::Result<i64> {
        self.repositories.audit.latest_cursor().await
    }
    #[allow(unused_variables)]
    pub async fn get_audit_event(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::audit::AuditRow>> {
        self.repositories.audit.get(id).await
    }
    #[allow(unused_variables)]
    pub async fn insert_automation(
        &self,
        job: &crate::automations::AutomationRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.automations.insert_automation(job).await
    }
    #[allow(unused_variables)]
    pub async fn update_automation(
        &self,
        job: &crate::automations::AutomationRow,
    ) -> phoenix_core::Result<bool> {
        self.repositories.automations.update_automation(job).await
    }
    #[allow(unused_variables)]
    pub async fn get_automation(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::automations::AutomationRow>> {
        self.repositories.automations.get_automation(id).await
    }
    #[allow(unused_variables)]
    pub async fn list_automations(
        &self,
        owner: Option<&str>,
        include_disabled: bool,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::automations::AutomationRow>> {
        self.repositories
            .automations
            .list_automations(owner, include_disabled, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn delete_automation(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.automations.delete_automation(id).await
    }
    #[allow(unused_variables)]
    pub async fn claim_due_automations(
        &self,
        now: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::automations::AutomationRow>> {
        self.repositories
            .automations
            .claim_due_automations(now, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_automation_run(
        &self,
        run: &crate::automations::AutomationRunRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .automations
            .insert_automation_run(run)
            .await
    }
    #[allow(unused_variables)]
    pub async fn update_automation_run(
        &self,
        run: &crate::automations::AutomationRunRow,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .automations
            .update_automation_run(run)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_automation_runs(
        &self,
        job_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::automations::AutomationRunRow>> {
        self.repositories
            .automations
            .list_automation_runs(job_id, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_automation_runs_recent(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::automations::AutomationRunRow>> {
        self.repositories
            .automations
            .list_automation_runs_recent(limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn take_automation_receipt(
        &self,
        job_id: &str,
        occurrence_at: &str,
    ) -> phoenix_core::Result<crate::automations::AutomationReceiptRow> {
        self.repositories
            .automations
            .take_automation_receipt(job_id, occurrence_at)
            .await
    }
    #[allow(unused_variables)]
    pub async fn complete_automation_receipt(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .automations
            .complete_automation_receipt(id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn get_automation_receipt(
        &self,
        job_id: &str,
        occurrence_at: &str,
    ) -> phoenix_core::Result<Option<crate::automations::AutomationReceiptRow>> {
        self.repositories
            .automations
            .get_automation_receipt(job_id, occurrence_at)
            .await
    }
    #[allow(unused_variables)]
    pub async fn autopilot_enroll(
        &self,
        goal_id: &str,
        owner_id: &str,
        mode: &str,
    ) -> phoenix_core::Result<crate::autopilot::AutopilotGoalRow> {
        if owner_id != self.owner_id {
            return Err(PhoenixError::PermissionDenied(
                "autopilot enrollment owner does not match the repository".into(),
            ));
        }
        self.repositories.autopilot.enroll(goal_id, mode).await
    }
    #[allow(unused_variables)]
    pub async fn autopilot_unenroll(&self, goal_id: &str) -> phoenix_core::Result<()> {
        self.repositories.autopilot.unenroll(goal_id).await
    }
    #[allow(unused_variables)]
    pub async fn autopilot_get(
        &self,
        goal_id: &str,
    ) -> phoenix_core::Result<Option<crate::autopilot::AutopilotGoalRow>> {
        self.repositories.autopilot.get(goal_id).await
    }
    #[allow(unused_variables)]
    pub async fn autopilot_list(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::autopilot::AutopilotGoalRow>> {
        self.repositories.autopilot.list(false, limit).await
    }
    #[allow(unused_variables)]
    pub async fn autopilot_active(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::autopilot::AutopilotGoalRow>> {
        self.repositories.autopilot.list(true, limit).await
    }
    #[allow(unused_variables)]
    pub async fn autopilot_set_stage(
        &self,
        goal_id: &str,
        stage: &str,
        event: Option<&str>,
        error: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .autopilot
            .set_stage(goal_id, stage, event, error)
            .await
    }
    #[allow(unused_variables)]
    pub async fn autopilot_set_brief(
        &self,
        goal_id: &str,
        brief: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories.autopilot.set_brief(goal_id, brief).await
    }
    #[allow(unused_variables)]
    pub async fn autopilot_bump(
        &self,
        goal_id: &str,
        attempts: bool,
        replans: bool,
    ) -> phoenix_core::Result<(i64, i64)> {
        self.repositories
            .autopilot
            .bump(goal_id, attempts, replans)
            .await
    }
    #[allow(unused_variables)]
    pub async fn create_subagent_batch(
        &self,
        goal_id: Option<phoenix_core::GoalId>,
        prompts: &[String],
        budget_json: Option<&str>,
    ) -> phoenix_core::Result<crate::batches::SubagentBatch> {
        self.repositories
            .batches
            .create(goal_id, prompts, budget_json)
            .await
    }
    #[allow(unused_variables)]
    pub async fn set_subagent_batch_state(
        &self,
        id: &str,
        state: &str,
        worker_id: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .batches
            .set_state(id, state, worker_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_subagent_batch_tasks(
        &self,
        batch_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::batches::SubagentBatchTask>> {
        self.repositories.batches.tasks(batch_id, limit).await
    }
    #[allow(unused_variables)]
    pub async fn set_subagent_batch_task_running(
        &self,
        id: &str,
        batch_id: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories.batches.start_task(id, batch_id).await
    }
    #[allow(unused_variables)]
    pub async fn complete_subagent_batch_task(
        &self,
        id: &str,
        batch_id: &str,
        result: &str,
        failed: bool,
        error: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .batches
            .finish_task(id, batch_id, result, failed, error)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_subagent_batches(
        &self,
        state_filter: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::batches::SubagentBatch>> {
        self.repositories.batches.list(state_filter, limit).await
    }
    #[allow(unused_variables)]
    pub async fn get_subagent_batch(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::batches::SubagentBatch>> {
        self.repositories.batches.get(id).await
    }
    #[allow(unused_variables)]
    pub async fn post_board_message(
        &self,
        thread_id: Option<phoenix_core::ThreadId>,
        task_id: Option<phoenix_core::TaskId>,
        topic: &str,
        from_agent: Option<&str>,
        content: &str,
    ) -> phoenix_core::Result<crate::board::BoardMessage> {
        self.repositories
            .board
            .post_board_message(
                thread_id.as_ref().map(|id| id.to_string()).as_deref(),
                task_id.as_ref().map(|id| id.to_string()).as_deref(),
                topic,
                from_agent,
                content,
            )
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_board_messages(
        &self,
        thread_id: Option<phoenix_core::ThreadId>,
        task_id: Option<phoenix_core::TaskId>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::board::BoardMessage>> {
        self.repositories
            .board
            .list_board_messages(
                thread_id.as_ref().map(|id| id.to_string()).as_deref(),
                task_id.as_ref().map(|id| id.to_string()).as_deref(),
                limit,
            )
            .await
    }
    #[allow(unused_variables)]
    pub async fn mark_board_message_read(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.board.mark_board_message_read(id).await
    }
    #[allow(unused_variables)]
    pub async fn assign_project_member(
        &self,
        project_id: &str,
        bot_id: &str,
        role: &str,
        assigned_by: Option<&str>,
    ) -> phoenix_core::Result<crate::bot_led::ProjectMemberRow> {
        let created_at = chrono::Utc::now().to_rfc3339();
        // A project has exactly one lead: demote any existing lead first.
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
    pub async fn set_thread_bot(
        &self,
        thread_id: &str,
        bot_id: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .set_thread_bot(parse_key(thread_id)?, bot_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn thread_bot(&self, thread_id: &str) -> phoenix_core::Result<Option<String>> {
        unavailable("thread_bot")
    }
    #[allow(unused_variables)]
    pub async fn list_bot_scoped_threads(
        &self,
        bot_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<(String, String, String)>> {
        unavailable("list_bot_scoped_threads")
    }
    #[allow(unused_variables)]
    pub async fn upsert_brain_file(
        &self,
        name: &str,
        role: &str,
        owns: Option<&str>,
        digest: &str,
        bytes: usize,
        last_backup_path: Option<&str>,
    ) -> phoenix_core::Result<crate::brain::BrainFileRow> {
        unavailable("upsert_brain_file")
    }
    #[allow(unused_variables)]
    pub async fn list_brain_files(&self) -> phoenix_core::Result<Vec<crate::brain::BrainFileRow>> {
        unavailable("list_brain_files")
    }
    #[allow(unused_variables)]
    pub async fn delete_brain_file(&self, name: &str) -> phoenix_core::Result<bool> {
        unavailable("delete_brain_file")
    }
    #[allow(unused_variables)]
    pub async fn create_brain_proposal(
        &self,
        proposal: crate::brain::NewBrainProposal,
    ) -> phoenix_core::Result<crate::brain::BrainProposalRow> {
        unavailable("create_brain_proposal")
    }
    #[allow(unused_variables)]
    pub async fn list_brain_proposals(
        &self,
        status: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::brain::BrainProposalRow>> {
        unavailable("list_brain_proposals")
    }
    #[allow(unused_variables)]
    pub async fn decide_brain_proposal(
        &self,
        id: &str,
        decision: &str,
        decided_by: Option<&str>,
    ) -> phoenix_core::Result<crate::brain::BrainProposalRow> {
        unavailable("decide_brain_proposal")
    }
    #[allow(unused_variables)]
    pub async fn prepare_browser_resume(
        &self,
        approval: phoenix_core::ApprovalId,
    ) -> phoenix_core::Result<(phoenix_core::RunId, bool)> {
        unavailable("prepare_browser_resume")
    }
    #[allow(unused_variables)]
    pub async fn prepare_browser_run(
        &self,
        run: phoenix_core::RunId,
        thread: phoenix_core::ThreadId,
        content: &str,
        model: &str,
    ) -> phoenix_core::Result<bool> {
        unavailable("prepare_browser_run")
    }
    #[allow(unused_variables)]
    pub async fn set_run_model(
        &self,
        run: phoenix_core::RunId,
        model: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories.runs.set_run_model(run, model).await
    }
    #[allow(unused_variables)]
    pub async fn latest_run_event_kind(
        &self,
        run: phoenix_core::RunId,
        kind: &str,
    ) -> phoenix_core::Result<Option<crate::EventRow>> {
        self.repositories.runs.latest_event_kind(run, kind).await
    }
    #[allow(unused_variables)]
    pub async fn task_for_run(
        &self,
        run: phoenix_core::RunId,
    ) -> phoenix_core::Result<Option<crate::TaskRow>> {
        self.repositories.tasks.task_for_run(run).await
    }
    #[allow(unused_variables)]
    pub async fn list_resumable_approvals(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::ApprovalRow>> {
        self.repositories
            .approvals
            .list_resumable_approvals(limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn get_capability_profile(
        &self,
        bot_name: &str,
    ) -> phoenix_core::Result<Option<crate::capability::CapabilityProfileRow>> {
        self.repositories.capabilities.get_profile(bot_name).await
    }
    #[allow(unused_variables)]
    pub async fn set_capability_profile(
        &self,
        bot_name: &str,
        capabilities: &str,
        calibration: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .capabilities
            .set_profile(bot_name, capabilities, calibration)
            .await
    }
    #[allow(unused_variables)]
    pub async fn upsert_capability_record(
        &self,
        record: &crate::capability::CapabilityRecordRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.capabilities.upsert_record(record).await
    }
    #[allow(unused_variables)]
    pub async fn list_capability_records(
        &self,
        bot_name: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::capability::CapabilityRecordRow>> {
        self.repositories.capabilities.list_records(bot_name).await
    }
    #[allow(unused_variables)]
    pub async fn insert_capability_composition(
        &self,
        composition: &crate::capability::CapabilityCompositionRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .capabilities
            .insert_composition(composition)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_capability_compositions(
        &self,
    ) -> phoenix_core::Result<Vec<crate::capability::CapabilityCompositionRow>> {
        self.repositories.capabilities.list_compositions().await
    }
    #[allow(unused_variables)]
    pub async fn get_capability_composition(
        &self,
        name: &str,
    ) -> phoenix_core::Result<Option<crate::capability::CapabilityCompositionRow>> {
        self.repositories.capabilities.get_composition(name).await
    }
    #[allow(unused_variables)]
    pub async fn bind_channel(
        &self,
        channel: &str,
        chat_id: &str,
        thread_id: phoenix_core::ThreadId,
        principal_id: Option<&str>,
        owner_id: Option<&str>,
        label: Option<&str>,
    ) -> phoenix_core::Result<crate::channels::ChannelBinding> {
        unavailable("bind_channel")
    }
    #[allow(unused_variables)]
    pub async fn channel_binding(
        &self,
        channel: &str,
        chat_id: &str,
    ) -> phoenix_core::Result<Option<crate::channels::ChannelBinding>> {
        unavailable("channel_binding")
    }
    #[allow(unused_variables)]
    pub async fn list_channel_bindings(
        &self,
    ) -> phoenix_core::Result<Vec<crate::channels::ChannelBinding>> {
        unavailable("list_channel_bindings")
    }
    #[allow(unused_variables)]
    pub async fn unbind_channel(&self, channel: &str, chat_id: &str) -> phoenix_core::Result<bool> {
        unavailable("unbind_channel")
    }
    #[allow(unused_variables)]
    pub async fn record_channel_message(
        &self,
        channel: &str,
        chat_id: &str,
        direction: &str,
        thread_id: Option<phoenix_core::ThreadId>,
        run_id: Option<&str>,
        message_id: Option<&str>,
        body: Option<&str>,
        media_kind: Option<&str>,
        media_ref: Option<&str>,
        idempotency_key: Option<&str>,
    ) -> phoenix_core::Result<crate::channels::ChannelMessage> {
        unavailable("record_channel_message")
    }
    #[allow(unused_variables)]
    pub async fn mark_channel_message_sent(&self, id: &str) -> phoenix_core::Result<bool> {
        unavailable("mark_channel_message_sent")
    }
    #[allow(unused_variables)]
    pub async fn mark_channel_message_failed(
        &self,
        id: &str,
        error: &str,
    ) -> phoenix_core::Result<bool> {
        unavailable("mark_channel_message_failed")
    }
    #[allow(unused_variables)]
    pub async fn list_channel_messages(
        &self,
        channel: &str,
        chat_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::channels::ChannelMessage>> {
        unavailable("list_channel_messages")
    }
    #[allow(unused_variables)]
    pub async fn enqueue_delivery(
        &self,
        channel: &str,
        chat_id: &str,
        payload: &str,
        idempotency_key: Option<&str>,
    ) -> phoenix_core::Result<crate::channels::OutboxEntry> {
        unavailable("enqueue_delivery")
    }
    #[allow(unused_variables)]
    pub async fn due_deliveries(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::channels::OutboxEntry>> {
        unavailable("due_deliveries")
    }
    #[allow(unused_variables)]
    pub async fn finish_delivery(
        &self,
        id: &str,
        success: bool,
        error: Option<&str>,
        retry_in_secs: Option<i64>,
    ) -> phoenix_core::Result<()> {
        unavailable("finish_delivery")
    }
    #[allow(unused_variables)]
    pub async fn replace_memory_chunks(
        &self,
        memory_id: &str,
        content: &str,
        size: usize,
        overlap: usize,
    ) -> phoenix_core::Result<usize> {
        unavailable("replace_memory_chunks")
    }
    #[allow(unused_variables)]
    pub async fn search_memory_chunks(
        &self,
        query: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<(String, f64)>> {
        unavailable("search_memory_chunks")
    }
    #[allow(unused_variables)]
    pub async fn memory_chunk_count(&self) -> phoenix_core::Result<usize> {
        unavailable("memory_chunk_count")
    }
    #[allow(unused_variables)]
    pub async fn append_daily_log(
        &self,
        directory: &std::path::Path,
        day: &str,
        entry: &str,
    ) -> phoenix_core::Result<()> {
        unavailable("append_daily_log")
    }
    #[allow(unused_variables)]
    pub async fn list_daily_logs(&self) -> phoenix_core::Result<Vec<(String, String, i64)>> {
        unavailable("list_daily_logs")
    }
    #[allow(unused_variables)]
    pub async fn insert_episodic(
        &self,
        row: &crate::cognitive::EpisodicRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_episodic(row).await
    }
    #[allow(unused_variables)]
    pub async fn list_episodic(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::cognitive::EpisodicRow>> {
        self.repositories.memory.list_episodic(scope, limit).await
    }
    #[allow(unused_variables)]
    pub async fn delete_episodic(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_episodic(id).await
    }
    #[allow(unused_variables)]
    pub async fn insert_semantic(
        &self,
        row: &crate::cognitive::SemanticRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_semantic(row).await
    }
    #[allow(unused_variables)]
    pub async fn list_semantic(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::cognitive::SemanticRow>> {
        self.repositories.memory.list_semantic(scope, limit).await
    }
    #[allow(unused_variables)]
    pub async fn update_semantic(
        &self,
        id: &str,
        state: &str,
        confidence: Option<f64>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .update_semantic(id, state, confidence)
            .await
    }
    #[allow(unused_variables)]
    pub async fn update_semantic_states(
        &self,
        scope: &str,
        updates: &[(String, String, String, Option<String>)],
        conflicts: &[crate::cognitive::SemanticConflictRow],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .update_semantic_states(scope, updates, conflicts)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_semantic_conflicts(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::cognitive::SemanticConflictRow>> {
        self.repositories
            .memory
            .list_semantic_conflicts(scope, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn delete_semantic(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_semantic(id).await
    }
    #[allow(unused_variables)]
    pub async fn insert_procedural(
        &self,
        row: &crate::cognitive::ProceduralRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_procedural(row).await
    }
    #[allow(unused_variables)]
    pub async fn list_procedural(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Vec<crate::cognitive::ProceduralRow>> {
        self.repositories.memory.list_procedural(scope).await
    }
    #[allow(unused_variables)]
    pub async fn delete_procedural(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_procedural(id).await
    }
    #[allow(unused_variables)]
    pub async fn set_working(
        &self,
        id: &str,
        scope: &str,
        task_id: &str,
        key: &str,
        value: &str,
        expires_at: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .set_working(id, scope, task_id, key, value, expires_at)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_working(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Vec<crate::cognitive::WorkingRow>> {
        self.repositories.memory.list_working(scope).await
    }
    #[allow(unused_variables)]
    pub async fn clear_working(&self, scope: &str) -> phoenix_core::Result<usize> {
        self.repositories.memory.clear_working(scope).await
    }
    #[allow(unused_variables)]
    pub async fn delete_working(&self, scope: &str, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_working(scope, id).await
    }
    #[allow(unused_variables)]
    pub async fn insert_prospective(
        &self,
        row: &crate::cognitive::ProspectiveRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_prospective(row).await
    }
    #[allow(unused_variables)]
    pub async fn list_prospective(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Vec<crate::cognitive::ProspectiveRow>> {
        self.repositories.memory.list_prospective(scope).await
    }
    #[allow(unused_variables)]
    pub async fn resolve_prospective(&self, id: &str, state: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .resolve_prospective(id, state)
            .await
    }
    #[allow(unused_variables)]
    pub async fn consolidate(
        &self,
        scope: &str,
        threshold: f64,
    ) -> phoenix_core::Result<(usize, Vec<String>)> {
        unavailable("consolidate")
    }
    #[allow(unused_variables)]
    pub async fn journal_consolidation(
        &self,
        scope: &str,
        from_tier: &str,
        to_tier: &str,
        moved: usize,
        identifiers: &[String],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .journal_consolidation(scope, from_tier, to_tier, moved, identifiers)
            .await
    }
    #[allow(unused_variables)]
    pub async fn journal_recall(
        &self,
        scope: &str,
        query: &str,
        tiers: &[String],
        hits: &[String],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .journal_recall(scope, query, tiers, hits)
            .await
    }
    #[allow(unused_variables)]
    pub async fn cognitive_overview(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Vec<(String, usize)>> {
        self.repositories.memory.cognitive_overview(scope).await
    }
    #[allow(unused_variables)]
    pub async fn create_company(
        &self,
        name: &str,
        charter: &str,
        owner_id: Option<&str>,
    ) -> phoenix_core::Result<crate::companies::CompanyRow> {
        let owner = owner_id.unwrap_or(&self.owner_id);
        let id = format!(
            "co-{}",
            &uuid::Uuid::new_v4().to_string().replace('-', "")[..12]
        );
        let now = chrono::Utc::now().to_rfc3339();
        let doc = crate::company_os::CompanyDoc::from_legacy_row(
            &id, owner, name, charter, "active", &now,
        );
        self.repositories.company_os.save_company_doc(&doc).await?;
        Ok(crate::companies::CompanyRow {
            id: doc.company_id.clone(),
            name: doc.name.clone(),
            slug: doc.company_id.clone(),
            charter: serde_json::to_string(&doc.charter).unwrap_or_default(),
            state: doc.state,
            owner_id: Some(doc.owner_id),
            created_at: now.clone(),
            updated_at: Some(now),
            archived_at: None,
        })
    }
    #[allow(unused_variables)]
    pub async fn company_by_slug(
        &self,
        slug: &str,
    ) -> phoenix_core::Result<Option<crate::companies::CompanyRow>> {
        let companies = self.list_companies(100).await?;
        Ok(companies
            .into_iter()
            .find(|c| c.slug == slug || c.id == slug))
    }
    #[allow(unused_variables)]
    pub async fn list_companies(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::companies::CompanyRow>> {
        let ids = self
            .repositories
            .company_os
            .list_company_ids(&self.owner_id)
            .await
            .unwrap_or_default();
        let mut rows = Vec::new();
        for id in ids.into_iter().take(limit) {
            if let Ok(Some(doc)) = self
                .repositories
                .company_os
                .get_company_doc(&self.owner_id, &id)
                .await
            {
                rows.push(crate::companies::CompanyRow {
                    id: doc.company_id.clone(),
                    name: doc.name.clone(),
                    slug: doc.company_id.clone(),
                    charter: serde_json::to_string(&doc.charter).unwrap_or_default(),
                    state: doc.state,
                    owner_id: Some(doc.owner_id),
                    created_at: chrono::DateTime::from_timestamp(doc.created_at as i64, 0)
                        .map(|dt| dt.to_rfc3339())
                        .unwrap_or_else(|| chrono::Utc::now().to_rfc3339()),
                    updated_at: Some(
                        chrono::DateTime::from_timestamp(doc.updated_at as i64, 0)
                            .map(|dt| dt.to_rfc3339())
                            .unwrap_or_else(|| chrono::Utc::now().to_rfc3339()),
                    ),
                    archived_at: None,
                });
            }
        }
        Ok(rows)
    }
    #[allow(unused_variables)]
    pub async fn hire_employee(
        &self,
        company_id: &str,
        bot_id: &str,
        department_id: Option<&str>,
        role: &str,
    ) -> phoenix_core::Result<crate::companies::CompanyEmployeeRow> {
        let now = chrono::Utc::now().to_rfc3339();
        if let Ok(Some(mut doc)) = self
            .repositories
            .company_os
            .get_company_doc(&self.owner_id, company_id)
            .await
        {
            let emp = crate::company_os::Employment {
                employment_id: format!("{company_id}:{bot_id}"),
                agent_handle: bot_id.to_string(),
                employment_type: "full_time".to_string(),
                status: "active".to_string(),
                role_id: Some(role.to_string()),
                unit_id: department_id.map(str::to_string),
                reports_to_handle: None,
                hired_at: crate::company_os::now_ts(),
                backup_agent_handle: None,
                review_cadence_days: 30,
                last_review_at: None,
                performance_score: None,
                performance_basis: "unmeasured".to_string(),
                notes: String::new(),
            };
            doc.employments.retain(|e| e.agent_handle != bot_id);
            doc.employments.push(emp);
            let _ = self.repositories.company_os.save_company_doc(&doc).await;
        }
        Ok(crate::companies::CompanyEmployeeRow {
            id: format!("{company_id}:{bot_id}"),
            company_id: company_id.to_string(),
            bot_id: bot_id.to_string(),
            department_id: department_id.map(str::to_string),
            role: role.to_string(),
            state: "active".to_string(),
            hired_at: now,
        })
    }
    #[allow(unused_variables)]
    pub async fn list_employees(
        &self,
        company_id: &str,
    ) -> phoenix_core::Result<Vec<crate::companies::CompanyEmployeeRow>> {
        if let Ok(Some(doc)) = self
            .repositories
            .company_os
            .get_company_doc(&self.owner_id, company_id)
            .await
        {
            let rows = doc
                .employments
                .into_iter()
                .map(|e| crate::companies::CompanyEmployeeRow {
                    id: e.employment_id.clone(),
                    company_id: company_id.to_string(),
                    bot_id: e.agent_handle.clone(),
                    department_id: e.unit_id.clone(),
                    role: e.role_id.unwrap_or_else(|| "specialist".into()),
                    state: e.status,
                    hired_at: chrono::DateTime::from_timestamp(e.hired_at as i64, 0)
                        .map(|dt| dt.to_rfc3339())
                        .unwrap_or_else(|| chrono::Utc::now().to_rfc3339()),
                })
                .collect();
            return Ok(rows);
        }
        Ok(vec![])
    }
    #[allow(unused_variables)]
    pub async fn record_figure(
        &self,
        company_id: &str,
        metric: &str,
        basis: crate::companies::MeasurementBasis,
        value: i64,
        unit: &str,
        recorded_by: &str,
    ) -> phoenix_core::Result<crate::companies::CompanyFigureRow> {
        let id = format!("{company_id}:{metric}");
        let row = crate::companies::CompanyFigureRow {
            id,
            company_id: company_id.to_string(),
            metric: metric.to_string(),
            basis: basis.as_str().to_string(),
            value,
            unit: unit.to_string(),
            recorded_by: recorded_by.to_string(),
            recorded_at: chrono::Utc::now().to_rfc3339(),
        };
        Ok(row)
    }
    #[allow(unused_variables)]
    pub async fn list_figures(
        &self,
        company_id: &str,
        basis: Option<crate::companies::MeasurementBasis>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::companies::CompanyFigureRow>> {
        Ok(vec![])
    }
    #[allow(unused_variables)]
    pub async fn next_context_window_seq(&self, thread_id: &str) -> phoenix_core::Result<i64> {
        self.repositories
            .context_windows
            .next_context_window_seq(thread_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn count_thread_messages(&self, thread_id: &str) -> phoenix_core::Result<i64> {
        self.repositories
            .context_windows
            .count_thread_messages(thread_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_context_window(
        &self,
        window: &crate::context_windows::ContextWindowRow,
        messages: &[crate::context_windows::ContextWindowMessageRow],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .context_windows
            .insert_context_window(window, messages)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_context_windows(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::context_windows::ContextWindowRow>> {
        self.repositories
            .context_windows
            .list_context_windows(thread_id, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn get_context_window(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::context_windows::ContextWindowRow>> {
        self.repositories
            .context_windows
            .get_context_window(id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn get_context_window_at(
        &self,
        thread_id: &str,
        seq: i64,
    ) -> phoenix_core::Result<Option<crate::context_windows::ContextWindowRow>> {
        self.repositories
            .context_windows
            .get_context_window_at(thread_id, seq)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_context_window_messages(
        &self,
        window_id: &str,
        offset: usize,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::context_windows::ContextWindowMessageRow>> {
        self.repositories
            .context_windows
            .list_context_window_messages(window_id, offset, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn count_context_window_messages(
        &self,
        window_id: &str,
    ) -> phoenix_core::Result<i64> {
        self.repositories
            .context_windows
            .count_context_window_messages(window_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn search_context_window_messages(
        &self,
        thread_id: Option<&str>,
        query: &str,
        limit: usize,
    ) -> phoenix_core::Result<(Vec<crate::context_windows::ContextWindowHit>, &'static str)> {
        self.repositories
            .context_windows
            .search_context_window_messages(thread_id, query, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn prune_context_windows(
        &self,
        thread_id: &str,
        keep: usize,
    ) -> phoenix_core::Result<usize> {
        self.repositories
            .context_windows
            .prune_context_windows(thread_id, keep)
            .await
    }
    #[allow(unused_variables)]
    pub async fn set_goal_contract(
        &self,
        goal_id: phoenix_core::GoalId,
        criteria: &str,
        verification: Option<&str>,
    ) -> phoenix_core::Result<crate::contracts::GoalContract> {
        self.repositories
            .goal_contracts
            .set_goal_contract(goal_id, criteria, verification)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_goal_contracts(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<crate::contracts::GoalContract>> {
        self.repositories
            .goal_contracts
            .list_goal_contracts(goal_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn check_goal_integrity(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<crate::contracts::GoalIntegrity> {
        self.repositories
            .goal_contracts
            .check_goal_integrity(goal_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn create_job(
        &self,
        kind: &str,
        run_id: Option<phoenix_core::RunId>,
        thread_id: Option<phoenix_core::ThreadId>,
        detail: Option<&str>,
    ) -> phoenix_core::Result<crate::contracts::Job> {
        self.repositories
            .jobs
            .create(kind, run_id, thread_id, detail)
            .await
    }
    #[allow(unused_variables)]
    pub async fn update_job_state(
        &self,
        id: &str,
        state: &str,
        error: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories.jobs.set_state(id, state, error).await
    }
    #[allow(unused_variables)]
    pub async fn list_jobs(
        &self,
        state_filter: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::contracts::Job>> {
        self.repositories.jobs.list(state_filter, limit).await
    }
    #[allow(unused_variables)]
    pub async fn record_delivery(
        &self,
        run_id: phoenix_core::RunId,
        kind: &str,
        target: Option<&str>,
        detail: Option<&str>,
    ) -> phoenix_core::Result<(crate::contracts::Delivery, bool)> {
        self.repositories
            .jobs
            .record_delivery(run_id, kind, target, detail)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_deliveries(
        &self,
        run_id: phoenix_core::RunId,
    ) -> phoenix_core::Result<Vec<crate::contracts::Delivery>> {
        self.repositories.jobs.deliveries(run_id).await
    }
    #[allow(unused_variables)]
    pub async fn create_cron_job(
        &self,
        job: crate::cron::NewCronJob,
    ) -> phoenix_core::Result<crate::cron::CronJobRow> {
        self.repositories.cron.create_cron_job(job).await
    }
    #[allow(unused_variables)]
    pub async fn list_cron_jobs(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::cron::CronJobRow>> {
        self.repositories.cron.list_cron_jobs(limit).await
    }
    #[allow(unused_variables)]
    pub async fn list_cron_jobs_for_owner(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::cron::CronJobRow>> {
        unavailable("list_cron_jobs_for_owner")
    }
    #[allow(unused_variables)]
    pub async fn get_cron_job(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::cron::CronJobRow>> {
        self.repositories.cron.get_cron_job(id).await
    }
    #[allow(unused_variables)]
    pub async fn update_cron_job(
        &self,
        id: &str,
        update: crate::cron::CronJobUpdate,
    ) -> phoenix_core::Result<crate::cron::CronJobRow> {
        self.repositories.cron.update_cron_job(id, update).await
    }
    #[allow(unused_variables)]
    pub async fn delete_cron_job(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.cron.delete_cron_job(id).await
    }
    #[allow(unused_variables)]
    pub async fn due_cron_jobs(
        &self,
        now: chrono::DateTime<chrono::Utc>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::cron::CronJobRow>> {
        self.repositories.cron.due_cron_jobs(now, limit).await
    }
    #[allow(unused_variables)]
    pub async fn due_cron_jobs_for_owner(
        &self,
        owner_id: &str,
        now: chrono::DateTime<chrono::Utc>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::cron::CronJobRow>> {
        unavailable("due_cron_jobs_for_owner")
    }
    #[allow(unused_variables)]
    pub async fn record_cron_run(
        &self,
        job_id: &str,
        thread_id: Option<phoenix_core::ThreadId>,
        run_id: Option<String>,
        status: &str,
        error: Option<&str>,
        next_run_at: Option<String>,
    ) -> phoenix_core::Result<crate::cron::CronJobRunRow> {
        self.repositories
            .cron
            .record_cron_run(job_id, thread_id, run_id, status, error, next_run_at)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_cron_runs(
        &self,
        job_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::cron::CronJobRunRow>> {
        self.repositories.cron.list_cron_runs(job_id, limit).await
    }
    #[allow(unused_variables)]
    pub async fn register_session_peer(
        &self,
        peer: &crate::cross_session::SessionPeerRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .cross_session
            .register_session_peer(peer)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_session_peers(
        &self,
        only_bound: bool,
    ) -> phoenix_core::Result<Vec<crate::cross_session::SessionPeerRow>> {
        self.repositories
            .cross_session
            .list_session_peers(only_bound)
            .await
    }
    #[allow(unused_variables)]
    pub async fn resolve_session_peer(
        &self,
        name: &str,
    ) -> phoenix_core::Result<crate::cross_session::PeerResolution> {
        self.repositories
            .cross_session
            .resolve_session_peer(name)
            .await
    }
    #[allow(unused_variables)]
    pub async fn touch_session_peer(&self, name: &str, status: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .cross_session
            .touch_session_peer(name, status)
            .await
    }
    #[allow(unused_variables)]
    pub async fn unregister_session_peer(&self, name: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .cross_session
            .unregister_session_peer(name)
            .await
    }
    #[allow(unused_variables)]
    pub async fn reap_stale_session_peers(&self, older_than: &str) -> phoenix_core::Result<usize> {
        self.repositories
            .cross_session
            .reap_stale_session_peers(older_than)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_session_message(
        &self,
        message: &crate::cross_session::SessionMessageRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .cross_session
            .insert_session_message(message)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_session_messages(
        &self,
        to_session_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::cross_session::SessionMessageRow>> {
        self.repositories
            .cross_session
            .list_session_messages(to_session_id, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_unread_session_messages(
        &self,
        to_session_id: &str,
    ) -> phoenix_core::Result<Vec<crate::cross_session::SessionMessageRow>> {
        self.repositories
            .cross_session
            .list_unread_session_messages(to_session_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn set_session_message_status(
        &self,
        id: &str,
        status: crate::cross_session::MessageStatus,
        reason: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .cross_session
            .set_session_message_status(id, status, reason)
            .await
    }
    #[allow(unused_variables)]
    pub async fn mark_session_message_read(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .cross_session
            .mark_session_message_read(id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn expire_held_session_messages(&self, now: &str) -> phoenix_core::Result<usize> {
        self.repositories
            .cross_session
            .expire_held_session_messages(now)
            .await
    }
    #[allow(unused_variables)]
    pub async fn count_held_session_messages(
        &self,
        to_session_id: &str,
    ) -> phoenix_core::Result<i64> {
        self.repositories
            .cross_session
            .count_held_session_messages(to_session_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn begin_side_effect(
        &self,
        run_id: Option<phoenix_core::RunId>,
        thread_id: Option<phoenix_core::ThreadId>,
        call_id: Option<&str>,
        tool: &str,
        level: &str,
        arguments: &str,
    ) -> phoenix_core::Result<crate::effects::SideEffect> {
        self.repositories
            .effects
            .begin(run_id, thread_id, call_id, tool, level, arguments)
            .await
    }
    #[allow(unused_variables)]
    pub async fn account_side_effect(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.effects.account(id).await
    }
    #[allow(unused_variables)]
    pub async fn mark_run_effects_unknown(
        &self,
        run_id: phoenix_core::RunId,
    ) -> phoenix_core::Result<i64> {
        self.repositories.effects.mark_run_unknown(run_id).await
    }
    #[allow(unused_variables)]
    pub async fn reconcile_side_effect(
        &self,
        id: &str,
        verdict: crate::effects::EffectVerdict,
        note: Option<&str>,
    ) -> phoenix_core::Result<Option<crate::effects::SideEffect>> {
        self.repositories.effects.reconcile(id, verdict, note).await
    }
    #[allow(unused_variables)]
    pub async fn get_side_effect(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::effects::SideEffect>> {
        self.repositories.effects.get(id).await
    }
    #[allow(unused_variables)]
    pub async fn list_run_side_effects(
        &self,
        run_id: phoenix_core::RunId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::effects::SideEffect>> {
        self.repositories.effects.list_run(run_id, limit).await
    }
    #[allow(unused_variables)]
    pub async fn list_unaccounted_side_effects(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::effects::SideEffect>> {
        self.repositories.effects.unaccounted(limit).await
    }
    #[allow(unused_variables)]
    pub async fn side_effect_summary(&self) -> phoenix_core::Result<crate::effects::EffectSummary> {
        self.repositories.effects.summary().await
    }
    #[allow(unused_variables)]
    pub async fn record_memory_utility(
        &self,
        memory_id: &str,
        helpful: bool,
    ) -> phoenix_core::Result<crate::engines::MemoryUtility> {
        unavailable("record_memory_utility")
    }
    #[allow(unused_variables)]
    pub async fn list_memory_utility(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::engines::MemoryUtility>> {
        unavailable("list_memory_utility")
    }
    #[allow(unused_variables)]
    pub async fn record_procedure_verdict(
        &self,
        id: &str,
        success: bool,
    ) -> phoenix_core::Result<bool> {
        unavailable("record_procedure_verdict")
    }
    #[allow(unused_variables)]
    pub async fn recall_procedures(
        &self,
        scope: &str,
        task: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::cognitive::ProceduralRow>> {
        unavailable("recall_procedures")
    }
    #[allow(unused_variables)]
    pub async fn capture_reminder(
        &self,
        scope: &str,
        intent: &str,
        due_at: Option<&str>,
        source_id: &str,
    ) -> phoenix_core::Result<(crate::cognitive::ProspectiveRow, bool)> {
        unavailable("capture_reminder")
    }
    #[allow(unused_variables)]
    pub async fn record_extraction_health(
        &self,
        scope: &str,
        status: &str,
        source: Option<&str>,
        model: Option<&str>,
        captured: bool,
    ) -> phoenix_core::Result<crate::engines::ExtractionHealth> {
        unavailable("record_extraction_health")
    }
    #[allow(unused_variables)]
    pub async fn get_extraction_health(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Option<crate::engines::ExtractionHealth>> {
        unavailable("get_extraction_health")
    }
    #[allow(unused_variables)]
    pub async fn insert_belief(
        &self,
        row: &crate::epistemic::BeliefRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_belief(row).await
    }
    #[allow(unused_variables)]
    pub async fn get_belief(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::epistemic::BeliefRow>> {
        self.repositories.memory.get_belief(id).await
    }
    #[allow(unused_variables)]
    pub async fn list_beliefs(
        &self,
        scope: &str,
        subject: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::epistemic::BeliefRow>> {
        self.repositories
            .memory
            .list_beliefs(scope, subject, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn revise_belief(
        &self,
        id: &str,
        confidence: f64,
        status: &str,
        evidence: &[String],
        contra_evidence: &[String],
        reason: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .revise_belief(id, confidence, status, evidence, contra_evidence, reason)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_experience(
        &self,
        row: &crate::epistemic::ExperienceRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_experience(row).await
    }
    #[allow(unused_variables)]
    pub async fn list_experiences(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::epistemic::ExperienceRow>> {
        self.repositories
            .memory
            .list_experiences(scope, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn record_experience_outcome(
        &self,
        id: &str,
        success: bool,
        evidence: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .record_experience_outcome(id, success, evidence)
            .await
    }
    #[allow(unused_variables)]
    pub async fn retire_weak_experiences(&self, scope: &str) -> phoenix_core::Result<usize> {
        self.repositories
            .memory
            .retire_weak_experiences(scope)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_all_experiences(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::epistemic::ExperienceRow>> {
        self.repositories.memory.list_all_experiences(limit).await
    }
    #[allow(unused_variables)]
    pub async fn list_all_beliefs(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::epistemic::BeliefRow>> {
        self.repositories.memory.list_all_beliefs(limit).await
    }
    #[allow(unused_variables)]
    pub async fn classify_run_failure(
        &self,
        run_id: &str,
        kind: &str,
        detail: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        unavailable("classify_run_failure")
    }
    #[allow(unused_variables)]
    pub async fn failure_counts(&self) -> phoenix_core::Result<Vec<(String, usize)>> {
        self.repositories.memory.failure_counts().await
    }
    #[allow(unused_variables)]
    pub async fn raise_estop(
        &self,
        scope: &str,
        reason: &str,
        raised_by: &str,
    ) -> phoenix_core::Result<crate::estop::Estop> {
        self.repositories
            .estops
            .raise_estop(scope, reason, raised_by)
            .await
    }
    #[allow(unused_variables)]
    pub async fn active_estop(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Option<crate::estop::Estop>> {
        self.repositories.estops.active_estop(scope).await
    }
    #[allow(unused_variables)]
    pub async fn global_estop(&self) -> phoenix_core::Result<Option<crate::estop::Estop>> {
        self.repositories.estops.global_estop().await
    }
    #[allow(unused_variables)]
    pub async fn is_estopped(&self) -> phoenix_core::Result<bool> {
        self.repositories.estops.is_estopped().await
    }
    #[allow(unused_variables)]
    pub async fn clear_estop(
        &self,
        id: &str,
        cleared_by: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<Option<crate::estop::Estop>> {
        self.repositories
            .estops
            .clear_estop(id, cleared_by, note)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_estops(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::estop::Estop>> {
        self.repositories.estops.list_estops(limit).await
    }
    #[allow(unused_variables)]
    pub async fn create_evolution_experiment(
        &self,
        id: &str,
        target_kind: &str,
        target_name: &str,
        config_json: &str,
        dataset_source: Option<&str>,
        owner_id: Option<&str>,
    ) -> phoenix_core::Result<crate::evolution::EvolutionExperimentRow> {
        self.repositories
            .evolution
            .create_evolution_experiment(
                id,
                target_kind,
                target_name,
                config_json,
                dataset_source,
                owner_id,
            )
            .await
    }
    #[allow(unused_variables)]
    pub async fn get_evolution_experiment(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::evolution::EvolutionExperimentRow>> {
        self.repositories
            .evolution
            .get_evolution_experiment(id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn set_evolution_experiment_stage(
        &self,
        id: &str,
        stage: &str,
        iteration: i64,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .evolution
            .set_evolution_experiment_stage(id, stage, iteration)
            .await
    }
    #[allow(unused_variables)]
    pub async fn finish_evolution_experiment(
        &self,
        id: &str,
        status: &str,
        stage: &str,
        baseline_score: Option<f64>,
        best_score: Option<f64>,
        error: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .evolution
            .finish_evolution_experiment(id, status, stage, baseline_score, best_score, error)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_evolution_experiments(
        &self,
        target_kind: Option<&str>,
        target_name: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::evolution::EvolutionExperimentRow>> {
        self.repositories
            .evolution
            .list_evolution_experiments(target_kind, target_name, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_evolution_candidate(
        &self,
        id: &str,
        experiment_id: &str,
        iteration: i64,
        target_kind: &str,
        target_name: &str,
        body: &str,
        parent_id: Option<&str>,
        state: &str,
        score_json: Option<&str>,
        composite: Option<f64>,
        constraints_json: &str,
        rejection_reason: Option<&str>,
        rationale: Option<&str>,
    ) -> phoenix_core::Result<crate::evolution::EvolutionCandidateRow> {
        self.repositories
            .evolution
            .insert_evolution_candidate(
                id,
                experiment_id,
                iteration,
                target_kind,
                target_name,
                body,
                parent_id,
                state,
                score_json,
                composite,
                constraints_json,
                rejection_reason,
                rationale,
            )
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_evolution_candidates(
        &self,
        experiment_id: &str,
    ) -> phoenix_core::Result<Vec<crate::evolution::EvolutionCandidateRow>> {
        self.repositories
            .evolution
            .list_evolution_candidates(experiment_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn set_evolution_candidate_state(
        &self,
        id: &str,
        state: &str,
        composite: Option<f64>,
        score_json: Option<&str>,
        rejection_reason: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .evolution
            .set_evolution_candidate_state(id, state, composite, score_json, rejection_reason)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_evolution_evaluation(
        &self,
        id: &str,
        experiment_id: &str,
        candidate_id: Option<&str>,
        dataset_name: &str,
        split: &str,
        examples: i64,
        score: f64,
        metrics_json: &str,
        report_json: Option<&str>,
    ) -> phoenix_core::Result<crate::evolution::EvolutionEvaluationRow> {
        self.repositories
            .evolution
            .insert_evolution_evaluation(
                id,
                experiment_id,
                candidate_id,
                dataset_name,
                split,
                examples,
                score,
                metrics_json,
                report_json,
            )
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_evolution_evaluations(
        &self,
        experiment_id: &str,
    ) -> phoenix_core::Result<Vec<crate::evolution::EvolutionEvaluationRow>> {
        self.repositories
            .evolution
            .list_evolution_evaluations(experiment_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_evolution_examples(
        &self,
        experiment_id: &str,
        dataset_name: &str,
        examples: &[(String, String, String, String, String)],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .evolution
            .insert_evolution_examples(experiment_id, dataset_name, examples)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_evolution_examples(
        &self,
        experiment_id: &str,
    ) -> phoenix_core::Result<Vec<crate::evolution::EvolutionExampleRow>> {
        self.repositories
            .evolution
            .list_evolution_examples(experiment_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_evolution_traces(
        &self,
        experiment_id: &str,
        candidate_id: Option<&str>,
        traces: &[(String, Option<String>, bool, f64, u64, String)],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .evolution
            .insert_evolution_traces(experiment_id, candidate_id, traces)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_evolution_traces(
        &self,
        experiment_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<(String, Option<String>, bool, f64, u64, String)>> {
        self.repositories
            .evolution
            .list_evolution_traces(experiment_id, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn push_evolution_version(
        &self,
        id: &str,
        target_kind: &str,
        target_name: &str,
        body: &str,
        source_candidate_id: Option<&str>,
        note: Option<&str>,
    ) -> phoenix_core::Result<crate::evolution::EvolutionVersionRow> {
        self.repositories
            .evolution
            .push_evolution_version(
                id,
                target_kind,
                target_name,
                body,
                source_candidate_id,
                note,
            )
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_evolution_versions(
        &self,
        target_kind: &str,
        target_name: &str,
    ) -> phoenix_core::Result<Vec<crate::evolution::EvolutionVersionRow>> {
        self.repositories
            .evolution
            .list_evolution_versions(target_kind, target_name)
            .await
    }
    #[allow(unused_variables)]
    pub async fn set_evolution_live_version(
        &self,
        target_kind: &str,
        target_name: &str,
        version: i64,
    ) -> phoenix_core::Result<Option<crate::evolution::EvolutionVersionRow>> {
        self.repositories
            .evolution
            .set_evolution_live_version(target_kind, target_name, version)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_evolution_decision(
        &self,
        id: &str,
        experiment_id: &str,
        candidate_id: Option<&str>,
        decision: &str,
        reason: Option<&str>,
        decided_by: Option<&str>,
    ) -> phoenix_core::Result<crate::evolution::EvolutionDecisionRow> {
        self.repositories
            .evolution
            .insert_evolution_decision(
                id,
                experiment_id,
                candidate_id,
                decision,
                reason,
                decided_by,
            )
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_evolution_decisions(
        &self,
        experiment_id: &str,
    ) -> phoenix_core::Result<Vec<crate::evolution::EvolutionDecisionRow>> {
        self.repositories
            .evolution
            .list_evolution_decisions(experiment_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn record_feedback(
        &self,
        kind: crate::feedback::FeedbackKind,
        tool: Option<&str>,
        success: Option<bool>,
        error_kind: Option<&str>,
        message: Option<&str>,
        run_id: Option<&str>,
        thread_id: Option<&str>,
        digest: Option<&str>,
    ) -> phoenix_core::Result<crate::feedback::FeedbackEvent> {
        self.repositories
            .learning
            .record_feedback(
                kind, tool, success, error_kind, message, run_id, thread_id, digest,
            )
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_feedback(
        &self,
        kind: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::feedback::FeedbackEvent>> {
        self.repositories.learning.list_feedback(kind, limit).await
    }
    #[allow(unused_variables)]
    pub async fn feedback_stats(
        &self,
        since_days: u64,
    ) -> phoenix_core::Result<crate::feedback::FeedbackStats> {
        self.repositories.learning.feedback_stats(since_days).await
    }
    #[allow(unused_variables)]
    pub async fn feedback_opportunities(
        &self,
        since_days: u64,
    ) -> phoenix_core::Result<Vec<crate::feedback::FeedbackOpportunity>> {
        self.repositories
            .learning
            .feedback_opportunities(since_days)
            .await
    }
    #[allow(unused_variables)]
    pub async fn store_decision(
        &self,
        decision: &crate::feedback::StoredDecision,
    ) -> phoenix_core::Result<()> {
        self.repositories.learning.store_decision(decision).await
    }
    #[allow(unused_variables)]
    pub async fn list_decisions(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::feedback::StoredDecision>> {
        self.repositories.learning.list_decisions(limit).await
    }
    #[allow(unused_variables)]
    pub async fn clear_decisions(&self) -> phoenix_core::Result<usize> {
        self.repositories.learning.clear_decisions().await
    }
    #[allow(unused_variables)]
    pub async fn store_belief(
        &self,
        belief: &crate::feedback::StoredBelief,
    ) -> phoenix_core::Result<()> {
        self.repositories.learning.store_belief(belief).await
    }
    #[allow(unused_variables)]
    pub async fn list_stored_beliefs(
        &self,
        confidence: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::feedback::StoredBelief>> {
        self.repositories
            .learning
            .list_stored_beliefs(confidence, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn touch_belief(&self, key: &str) -> phoenix_core::Result<bool> {
        self.repositories.learning.touch_belief(key).await
    }
    #[allow(unused_variables)]
    pub async fn clear_beliefs(&self) -> phoenix_core::Result<usize> {
        unavailable("clear_beliefs")
    }
    #[allow(unused_variables)]
    pub async fn create_goal_loop(
        &self,
        thread_id: &str,
        objective: &str,
        acceptance: &[String],
        max_turns: u32,
        owner_id: Option<&str>,
    ) -> phoenix_core::Result<String> {
        self.repositories
            .goals
            .create_goal_loop(thread_id, objective, acceptance, max_turns, owner_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn active_goal_loop(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Option<crate::goals::GoalLoop>> {
        self.repositories.goals.active_goal_loop(thread_id).await
    }
    #[allow(unused_variables)]
    pub async fn get_goal_loop(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::goals::GoalLoop>> {
        self.repositories.goals.get_goal_loop(id).await
    }
    #[allow(unused_variables)]
    pub async fn list_goal_loops(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Vec<crate::goals::GoalLoop>> {
        self.repositories.goals.list_goal_loops(thread_id).await
    }
    #[allow(unused_variables)]
    pub async fn record_goal_turn(
        &self,
        goal_id: &str,
        turn: u32,
        run_id: Option<&str>,
        judgement: &crate::goals::Judgement,
        acceptance_met: bool,
    ) -> phoenix_core::Result<crate::goals::GoalState> {
        self.repositories
            .goals
            .record_goal_turn(goal_id, turn, run_id, judgement, acceptance_met)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_goal_turns(
        &self,
        goal_id: &str,
    ) -> phoenix_core::Result<Vec<crate::goals::GoalLoopTurn>> {
        self.repositories.goals.list_goal_turns(goal_id).await
    }
    #[allow(unused_variables)]
    pub async fn insert_group(&self, group: &crate::groups::GroupRow) -> phoenix_core::Result<()> {
        self.repositories.group_graph.insert_group(group).await
    }
    #[allow(unused_variables)]
    pub async fn get_group(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::groups::GroupRow>> {
        if let Ok(Some(row)) = self.repositories.group_graph.get_group_by_name(id).await {
            return Ok(Some(row));
        }
        let list = self.repositories.group_graph.list_groups(None, 500).await?;
        Ok(list.into_iter().find(|g| g.id == id || g.name == id))
    }
    #[allow(unused_variables)]
    pub async fn get_group_by_name(
        &self,
        name: &str,
    ) -> phoenix_core::Result<Option<crate::groups::GroupRow>> {
        self.repositories.group_graph.get_group_by_name(name).await
    }
    #[allow(unused_variables)]
    pub async fn list_groups(
        &self,
        parent_id: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupRow>> {
        self.repositories
            .group_graph
            .list_groups(parent_id, limit)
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
    pub async fn update_group(
        &self,
        id: &str,
        name: Option<&str>,
        description: Option<&str>,
        policy: Option<&str>,
        state: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .update_group(id, name, description, policy, state)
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
    pub async fn move_group(
        &self,
        id: &str,
        parent_id: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .move_group(id, parent_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn delete_group(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.group_graph.delete_group(id).await
    }
    #[allow(unused_variables)]
    pub async fn is_descendant(
        &self,
        candidate: &str,
        ancestor: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .is_descendant(candidate, ancestor)
            .await
    }
    #[allow(unused_variables)]
    pub async fn group_ancestors(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupRow>> {
        self.repositories.group_graph.group_ancestors(id).await
    }
    #[allow(unused_variables)]
    pub async fn group_descendants(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupRow>> {
        self.repositories.group_graph.group_descendants(id).await
    }
    #[allow(unused_variables)]
    pub async fn add_group_member(
        &self,
        group_id: &str,
        bot_name: &str,
        role: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .add_group_member(group_id, bot_name, role)
            .await
    }
    #[allow(unused_variables)]
    pub async fn remove_group_member(
        &self,
        group_id: &str,
        bot_name: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .remove_group_member(group_id, bot_name)
            .await
    }
    #[allow(unused_variables)]
    pub async fn exclude_group_member(
        &self,
        group_id: &str,
        bot_name: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .exclude_group_member(group_id, bot_name)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_group_members(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupMemberRow>> {
        self.repositories
            .group_graph
            .list_group_members(group_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn is_group_member(
        &self,
        group_id: &str,
        bot_name: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .is_group_member(group_id, bot_name)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_group_message(
        &self,
        message: &crate::groups::GroupMessageRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .insert_group_message(message)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_group_messages(
        &self,
        group_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupMessageRow>> {
        self.repositories
            .group_graph
            .list_group_messages(group_id, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn get_group_message(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::groups::GroupMessageRow>> {
        self.repositories.group_graph.get_group_message(id).await
    }
    #[allow(unused_variables)]
    pub async fn update_group_message(
        &self,
        id: &str,
        status: Option<&str>,
        pinned: Option<bool>,
        read_at: Option<Option<String>>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .update_group_message(id, status, pinned, read_at)
            .await
    }
    #[allow(unused_variables)]
    pub async fn update_group_message_content(
        &self,
        id: &str,
        content: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .update_group_message_content(id, content)
            .await
    }
    #[allow(unused_variables)]
    pub async fn delete_group_message(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.group_graph.delete_group_message(id).await
    }
    #[allow(unused_variables)]
    pub async fn count_group_unread(
        &self,
        group_id: &str,
        bot_name: &str,
    ) -> phoenix_core::Result<usize> {
        self.repositories
            .group_graph
            .count_group_unread(group_id, bot_name)
            .await
    }
    #[allow(unused_variables)]
    pub async fn react_to_group_message(
        &self,
        message_id: &str,
        bot_name: &str,
        reaction: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .react_to_group_message(message_id, bot_name, reaction)
            .await
    }
    #[allow(unused_variables)]
    pub async fn group_message_reactions(
        &self,
        message_id: &str,
    ) -> phoenix_core::Result<Vec<(String, String)>> {
        self.repositories
            .group_graph
            .group_message_reactions(message_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn mark_group_message_read(
        &self,
        message_id: &str,
        bot_name: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .mark_group_message_read(message_id, bot_name)
            .await
    }
    #[allow(unused_variables)]
    pub async fn group_message_readers(
        &self,
        message_id: &str,
    ) -> phoenix_core::Result<Vec<String>> {
        self.repositories
            .group_graph
            .group_message_readers(message_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn set_group_presence(
        &self,
        group_id: &str,
        bot_name: &str,
        status: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .set_group_presence(group_id, bot_name, status, note)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_group_presence(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupPresenceRow>> {
        self.repositories
            .group_graph
            .list_group_presence(group_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_group_activity(
        &self,
        activity: &crate::groups::GroupActivityRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .insert_group_activity(activity)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_group_activity(
        &self,
        group_id: &str,
        bot_name: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupActivityRow>> {
        self.repositories
            .group_graph
            .list_group_activity(group_id, bot_name, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn claim_group_resource(
        &self,
        id: &str,
        group_id: &str,
        bot_name: &str,
        resource: &str,
        detail: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .claim_group_resource(id, group_id, bot_name, resource, detail)
            .await
    }
    #[allow(unused_variables)]
    pub async fn release_group_claim(
        &self,
        group_id: &str,
        resource: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .release_group_claim(group_id, resource)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_group_claims(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupClaimRow>> {
        self.repositories
            .group_graph
            .list_group_claims(group_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_group_rule(
        &self,
        rule: &crate::groups::GroupRuleRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.group_graph.insert_group_rule(rule).await
    }
    #[allow(unused_variables)]
    pub async fn list_group_rules(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupRuleRow>> {
        self.repositories
            .group_graph
            .list_group_rules(group_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn delete_group_rule(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.group_graph.delete_group_rule(id).await
    }
    #[allow(unused_variables)]
    pub async fn insert_group_link(
        &self,
        link: &crate::groups::GroupLinkRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.group_graph.insert_group_link(link).await
    }
    #[allow(unused_variables)]
    pub async fn list_group_links(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupLinkRow>> {
        self.repositories
            .group_graph
            .list_group_links(group_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn reorder_group_links(
        &self,
        group_id: &str,
        ordered_ids: &[String],
    ) -> phoenix_core::Result<Vec<crate::groups::GroupLinkRow>> {
        self.repositories
            .group_graph
            .reorder_group_links(group_id, ordered_ids)
            .await
    }
    #[allow(unused_variables)]
    pub async fn delete_group_link(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.group_graph.delete_group_link(id).await
    }
    #[allow(unused_variables)]
    pub async fn insert_group_goal(
        &self,
        goal: &crate::groups::GroupGoalRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.group_graph.insert_group_goal(goal).await
    }
    #[allow(unused_variables)]
    pub async fn list_group_goals(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupGoalRow>> {
        self.repositories
            .group_graph
            .list_group_goals(group_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn update_group_goal_state(
        &self,
        id: &str,
        state: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .update_group_goal_state(id, state)
            .await
    }
    #[allow(unused_variables)]
    pub async fn append_group_event(
        &self,
        event: &crate::groups::GroupEventRow,
    ) -> phoenix_core::Result<i64> {
        self.repositories
            .group_graph
            .append_group_event(event)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_group_events(
        &self,
        group_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupEventRow>> {
        self.repositories
            .group_graph
            .list_group_events(group_id, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_harness_run(
        &self,
        run: &crate::harness::HarnessRunRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_harness_run")
    }
    #[allow(unused_variables)]
    pub async fn get_harness_run(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::harness::HarnessRunRow>> {
        unavailable("get_harness_run")
    }
    #[allow(unused_variables)]
    pub async fn list_harness_runs(
        &self,
        task_id: Option<&str>,
        mode: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::harness::HarnessRunRow>> {
        unavailable("list_harness_runs")
    }
    #[allow(unused_variables)]
    pub async fn insert_harness_selection(
        &self,
        selection: &crate::harness::HarnessSelectionRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_harness_selection")
    }
    #[allow(unused_variables)]
    pub async fn list_harness_selections(
        &self,
        run_id: &str,
    ) -> phoenix_core::Result<Vec<crate::harness::HarnessSelectionRow>> {
        unavailable("list_harness_selections")
    }
    #[allow(unused_variables)]
    pub async fn insert_harness_lesson(
        &self,
        lesson: &crate::harness::HarnessLessonRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_harness_lesson")
    }
    #[allow(unused_variables)]
    pub async fn list_harness_lessons(
        &self,
        domain: &str,
        mode: &str,
    ) -> phoenix_core::Result<Vec<crate::harness::HarnessLessonRow>> {
        unavailable("list_harness_lessons")
    }
    #[allow(unused_variables)]
    pub async fn create_user(
        &self,
        id: phoenix_security::identity::UserId,
        email: &str,
        display_name: Option<&str>,
        password_hash: &str,
        roles: &[String],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .identity
            .create_user(id, email, display_name, password_hash, roles)
            .await
    }
    #[allow(unused_variables)]
    pub async fn get_user(
        &self,
        id: phoenix_security::identity::UserId,
    ) -> phoenix_core::Result<Option<crate::identity::UserRow>> {
        self.repositories.identity.get_user(id).await
    }
    #[allow(unused_variables)]
    pub async fn get_user_by_email(
        &self,
        email: &str,
    ) -> phoenix_core::Result<Option<crate::identity::UserRow>> {
        self.repositories.identity.get_user_by_email(email).await
    }
    #[allow(unused_variables)]
    pub async fn count_users(&self) -> phoenix_core::Result<usize> {
        self.repositories.identity.count_users().await
    }
    #[allow(unused_variables)]
    pub async fn list_users(&self) -> phoenix_core::Result<Vec<crate::identity::UserRow>> {
        self.repositories.identity.list_users().await
    }
    #[allow(unused_variables)]
    pub async fn set_user_password(
        &self,
        id: phoenix_security::identity::UserId,
        password_hash: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .identity
            .set_user_password(id, password_hash)
            .await
    }
    #[allow(unused_variables)]
    pub async fn set_user_roles(
        &self,
        id: phoenix_security::identity::UserId,
        roles: &[String],
    ) -> phoenix_core::Result<()> {
        self.repositories.identity.set_user_roles(id, roles).await
    }
    #[allow(unused_variables)]
    pub async fn set_user_status(
        &self,
        id: phoenix_security::identity::UserId,
        status: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories.identity.set_user_status(id, status).await
    }
    #[allow(unused_variables)]
    pub async fn set_user_display_name(
        &self,
        id: phoenix_security::identity::UserId,
        display_name: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .identity
            .set_user_display_name(id, display_name)
            .await
    }
    #[allow(unused_variables)]
    pub async fn touch_user_login(&self, id: phoenix_security::identity::UserId) -> phoenix_core::Result<()> {
        self.repositories.identity.touch_user_login(id).await
    }
    #[allow(unused_variables)]
    pub async fn create_session(
        &self,
        id: phoenix_security::identity::SessionId,
        user_id: phoenix_security::identity::UserId,
        token_hash: &str,
        expires_at: &str,
        user_agent: Option<&str>,
        ip: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .identity
            .create_session(id, user_id, token_hash, expires_at, user_agent, ip)
            .await
    }
    #[allow(unused_variables)]
    pub async fn get_session_by_token_hash(
        &self,
        token_hash: &str,
    ) -> phoenix_core::Result<Option<crate::identity::SessionRow>> {
        self.repositories
            .identity
            .get_session_by_token_hash(token_hash)
            .await
    }
    #[allow(unused_variables)]
    pub async fn revoke_session(
        &self,
        id: phoenix_security::identity::SessionId,
    ) -> phoenix_core::Result<bool> {
        self.repositories.identity.revoke_session(id).await
    }
    #[allow(unused_variables)]
    pub async fn revoke_user_sessions(
        &self,
        user_id: phoenix_security::identity::UserId,
    ) -> phoenix_core::Result<usize> {
        self.repositories
            .identity
            .revoke_user_sessions(user_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn purge_expired_sessions(&self, before: &str) -> phoenix_core::Result<usize> {
        self.repositories
            .identity
            .purge_expired_sessions(before)
            .await
    }
    #[allow(unused_variables)]
    pub async fn create_personal_access_token(
        &self,
        id: phoenix_security::identity::TokenId,
        user_id: phoenix_security::identity::UserId,
        name: &str,
        token_hash: &str,
        scopes: &[String],
        expires_at: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .identity
            .create_personal_access_token(id, user_id, name, token_hash, scopes, expires_at)
            .await
    }
    #[allow(unused_variables)]
    pub async fn get_personal_access_token_by_hash(
        &self,
        token_hash: &str,
    ) -> phoenix_core::Result<Option<crate::identity::PersonalAccessTokenRow>> {
        self.repositories
            .identity
            .get_personal_access_token_by_hash(token_hash)
            .await
    }
    #[allow(unused_variables)]
    pub async fn touch_personal_access_token(
        &self,
        id: phoenix_security::identity::TokenId,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .identity
            .touch_personal_access_token(id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_personal_access_tokens(
        &self,
        user_id: phoenix_security::identity::UserId,
    ) -> phoenix_core::Result<Vec<crate::identity::PersonalAccessTokenSummary>> {
        self.repositories
            .identity
            .list_personal_access_tokens(user_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn revoke_personal_access_token(
        &self,
        id: phoenix_security::identity::TokenId,
        user_id: phoenix_security::identity::UserId,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .identity
            .revoke_personal_access_token(id, user_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_memory_record(
        &self,
        row: &crate::store::MemoryRow,
        index_body: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .insert_memory_record(row, index_body)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_memory_records(
        &self,
        filter: &crate::memory_records::MemoryRecordFilter,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::MemoryRow>> {
        self.repositories
            .memory
            .list_memory_records(filter, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn count_memory_records(
        &self,
        kind: &str,
        scope: &str,
    ) -> phoenix_core::Result<usize> {
        self.repositories
            .memory
            .count_memory_records(kind, scope)
            .await
    }
    #[allow(unused_variables)]
    pub async fn count_memory_records_by_kind(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Vec<(String, usize)>> {
        self.repositories
            .memory
            .count_memory_records_by_kind(scope)
            .await
    }
    #[allow(unused_variables)]
    pub async fn update_memory_record(
        &self,
        id: &str,
        patch: &crate::memory_records::MemoryRecordPatch,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .update_memory_record(id, patch)
            .await
    }
    #[allow(unused_variables)]
    pub async fn reinforce_memory_record(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.reinforce_memory_record(id).await
    }
    #[allow(unused_variables)]
    pub async fn record_procedure_outcome(
        &self,
        id: &str,
        success: bool,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .record_procedure_outcome(id, success)
            .await
    }
    #[allow(unused_variables)]
    pub async fn supersede_memory_record(
        &self,
        id: &str,
        superseded_by: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .supersede_memory_record(id, superseded_by)
            .await
    }
    #[allow(unused_variables)]
    pub async fn touch_memory_record(&self, id: &str) -> phoenix_core::Result<()> {
        self.repositories.memory.touch_memory_record(id).await
    }
    #[allow(unused_variables)]
    pub async fn set_memory_record_embedding(
        &self,
        id: &str,
        embedding: &[f32],
        model: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .set_memory_record_embedding(id, embedding, model)
            .await
    }
    #[allow(unused_variables)]
    pub async fn delete_memory_record(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_memory_record(id).await
    }
    #[allow(unused_variables)]
    pub async fn search_memory_fts(
        &self,
        match_expression: &str,
        scope: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::memory_records::LexicalHit>> {
        self.repositories
            .memory
            .search_memory_fts(match_expression, scope, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn update_memory_fts(&self, record_id: &str, body: &str) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .update_memory_fts(record_id, body)
            .await
    }
    #[allow(unused_variables)]
    pub async fn delete_memory_fts(&self, record_id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_memory_fts(record_id).await
    }
    #[allow(unused_variables)]
    pub async fn reindex_memory_record(&self, record_id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .reindex_memory_record(record_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn rebuild_memory_fts(&self) -> phoenix_core::Result<usize> {
        self.repositories.memory.rebuild_memory_fts().await
    }
    #[allow(unused_variables)]
    pub async fn list_memory_vectors(
        &self,
        scope: Option<&str>,
        kinds: &[String],
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::memory_records::VectorCandidate>> {
        self.repositories
            .memory
            .list_memory_vectors(scope, kinds, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_memory_relation(
        &self,
        row: &crate::memory_records::MemoryRelationRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_memory_relation(row).await
    }
    #[allow(unused_variables)]
    pub async fn list_memory_relations(
        &self,
        from_id: &str,
    ) -> phoenix_core::Result<Vec<crate::memory_records::MemoryRelationRow>> {
        self.repositories
            .memory
            .list_memory_relations(from_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_memory_relations_at(
        &self,
        from_id: &str,
        valid_at: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::memory_records::MemoryRelationRow>> {
        self.repositories
            .memory
            .list_memory_relations_at(from_id, valid_at)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_incoming_memory_relations(
        &self,
        to_id: &str,
    ) -> phoenix_core::Result<Vec<crate::memory_records::MemoryRelationRow>> {
        unavailable("list_incoming_memory_relations")
    }
    #[allow(unused_variables)]
    pub async fn upsert_memory_preference(
        &self,
        row: &crate::memory_records::MemoryPreferenceRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.upsert_memory_preference(row).await
    }
    #[allow(unused_variables)]
    pub async fn list_memory_preferences(
        &self,
        scope: &str,
        subject: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::memory_records::MemoryPreferenceRow>> {
        self.repositories
            .memory
            .list_memory_preferences(scope, subject)
            .await
    }
    #[allow(unused_variables)]
    pub async fn delete_memory_preference(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_memory_preference(id).await
    }
    #[allow(unused_variables)]
    pub async fn insert_memory_summary(
        &self,
        row: &crate::memory_records::MemorySummaryRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_memory_summary(row).await
    }
    #[allow(unused_variables)]
    pub async fn list_memory_summaries(
        &self,
        scope: &str,
        thread_id: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::memory_records::MemorySummaryRow>> {
        self.repositories
            .memory
            .list_memory_summaries(scope, thread_id, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_memory_conflict(
        &self,
        row: &crate::memory_records::MemoryConflictRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_memory_conflict(row).await
    }
    #[allow(unused_variables)]
    pub async fn list_memory_conflicts(
        &self,
        scope: &str,
        status: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::memory_records::MemoryConflictRow>> {
        self.repositories
            .memory
            .list_memory_conflicts(scope, status, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn resolve_memory_conflict(
        &self,
        id: &str,
        status: &str,
        resolution: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .resolve_memory_conflict(id, status, resolution)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_memory_lifecycle(
        &self,
    ) -> phoenix_core::Result<Vec<crate::memory_records::MemoryLifecycleRow>> {
        unavailable("list_memory_lifecycle")
    }
    #[allow(unused_variables)]
    pub async fn upsert_memory_lifecycle(
        &self,
        row: &crate::memory_records::MemoryLifecycleRow,
    ) -> phoenix_core::Result<()> {
        unavailable("upsert_memory_lifecycle")
    }
    #[allow(unused_variables)]
    pub async fn expire_memory_records(&self) -> phoenix_core::Result<usize> {
        self.repositories.memory.expire_memory_records().await
    }
    #[allow(unused_variables)]
    pub async fn oldest_memory_records(
        &self,
        kind: &str,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::MemoryRow>> {
        self.repositories
            .memory
            .oldest_memory_records(kind, scope, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn get_memory_record_by_key(
        &self,
        scope: &str,
        key: &str,
    ) -> phoenix_core::Result<Option<crate::store::MemoryRow>> {
        self.repositories
            .memory
            .get_memory_record_by_key(scope, key)
            .await
    }
    #[allow(unused_variables)]
    pub async fn memory_health(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<crate::memory_records::MemoryHealthCounters> {
        self.repositories.memory.memory_health(scope).await
    }
    #[allow(unused_variables)]
    pub async fn memory_age_profile(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Vec<crate::memory_records::MemoryAge>> {
        self.repositories.memory.memory_age_profile(scope).await
    }
    #[allow(unused_variables)]
    pub async fn memory_capture_profile(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::memory_records::MemoryCapture>> {
        self.repositories
            .memory
            .memory_capture_profile(scope, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_consolidation_proposal(
        &self,
        row: &crate::memory_records::ConsolidationProposalRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .insert_consolidation_proposal(row)
            .await
    }
    #[allow(unused_variables)]
    pub async fn get_consolidation_proposal(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::memory_records::ConsolidationProposalRow>> {
        self.repositories
            .memory
            .get_consolidation_proposal(id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_consolidation_proposals(
        &self,
        scope: &str,
        status: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::memory_records::ConsolidationProposalRow>> {
        self.repositories
            .memory
            .list_consolidation_proposals(scope, status, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn resolve_consolidation_proposal(
        &self,
        id: &str,
        status: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .resolve_consolidation_proposal(id, status, note)
            .await
    }
    #[allow(unused_variables)]
    pub async fn search_memory_fts_ranked(
        &self,
        query: &str,
        scope: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::MemoryRow>> {
        unavailable("search_memory_fts_ranked")
    }
    #[allow(unused_variables)]
    pub async fn upsert_memory_vector(
        &self,
        memory_id: &str,
        dim: usize,
        vector: &[f32],
        model: Option<&str>,
    ) -> phoenix_core::Result<()> {
        unavailable("upsert_memory_vector")
    }
    #[allow(unused_variables)]
    pub async fn memory_vectors(
        &self,
        scope: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<(crate::store::MemoryRow, Vec<f32>, Option<String>)>> {
        unavailable("memory_vectors")
    }
    #[allow(unused_variables)]
    pub async fn delete_memory_vector(&self, memory_id: &str) -> phoenix_core::Result<bool> {
        unavailable("delete_memory_vector")
    }
    #[allow(unused_variables)]
    pub async fn rebuild_memory_search(&self) -> phoenix_core::Result<usize> {
        unavailable("rebuild_memory_search")
    }
    #[allow(unused_variables)]
    pub async fn upsert_mod_rule(
        &self,
        id: &str,
        name: &str,
        origin: &str,
        position: i64,
        command_pattern: &str,
        argument_contains: Option<&str>,
        action: &str,
        reason: &str,
    ) -> phoenix_core::Result<crate::mods::ModRule> {
        self.repositories
            .mods
            .upsert_rule(
                id,
                name,
                origin,
                position,
                command_pattern,
                argument_contains,
                action,
                reason,
            )
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_mod_rules(
        &self,
        enabled_only: bool,
    ) -> phoenix_core::Result<Vec<crate::mods::ModRule>> {
        self.repositories.mods.list_rules(enabled_only).await
    }
    #[allow(unused_variables)]
    pub async fn remove_mod_rule(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.mods.remove_rule(id).await
    }
    #[allow(unused_variables)]
    pub async fn enqueue_mod_hold(
        &self,
        command: &str,
        arguments: &str,
        rule_id: &str,
        reason: &str,
    ) -> phoenix_core::Result<crate::mods::ModHold> {
        self.repositories
            .mods
            .enqueue_hold(command, arguments, rule_id, reason)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_mod_holds(
        &self,
        state_filter: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::mods::ModHold>> {
        self.repositories.mods.list_holds(state_filter, limit).await
    }
    #[allow(unused_variables)]
    pub async fn resolve_mod_hold(
        &self,
        id: &str,
        resolved_by: &str,
        decision: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<Option<crate::mods::ModHold>> {
        self.repositories
            .mods
            .resolve_hold(id, resolved_by, decision, note)
            .await
    }
    #[allow(unused_variables)]
    pub async fn record_mod_audit(
        &self,
        command: &str,
        decision: &str,
        rule_id: Option<&str>,
        reason: &str,
        actor: &str,
    ) -> phoenix_core::Result<crate::mods::ModAuditEntry> {
        self.repositories
            .mods
            .record_audit(command, decision, rule_id, reason, actor)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_mod_audit(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::mods::ModAuditEntry>> {
        self.repositories.mods.list_audit(limit).await
    }
    #[allow(unused_variables)]
    pub async fn add_group_parent(
        &self,
        group_id: &str,
        parent_id: &str,
        kind: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .add_group_parent(group_id, parent_id, kind)
            .await
    }
    #[allow(unused_variables)]
    pub async fn remove_group_parent(
        &self,
        group_id: &str,
        parent_id: &str,
        kind: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .remove_group_parent(group_id, parent_id, kind)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_group_parents(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::nested::GroupParentRow>> {
        self.repositories
            .group_graph
            .list_group_parents(group_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn authority_parent(&self, group_id: &str) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .group_graph
            .authority_parent(group_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn visibility_parents(&self, group_id: &str) -> phoenix_core::Result<Vec<String>> {
        self.repositories
            .group_graph
            .visibility_parents(group_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_group_relays(
        &self,
        message_id: &str,
    ) -> phoenix_core::Result<Vec<crate::nested::GroupRelayRow>> {
        self.repositories
            .group_graph
            .list_group_relays(message_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn relay_group_message(
        &self,
        message_id: &str,
        from_group_id: &str,
        to_group_id: &str,
        max_hops: usize,
    ) -> phoenix_core::Result<crate::nested::GroupRelayRow> {
        self.repositories
            .group_graph
            .relay_group_message(message_id, from_group_id, to_group_id, max_hops)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_notification(
        &self,
        row: &crate::operations::NotificationRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .notifications
            .insert_notification(row)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_notifications(
        &self,
        state: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::operations::NotificationRow>> {
        self.repositories
            .notifications
            .list_notifications(state, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn read_notification(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.notifications.read_notification(id).await
    }
    #[allow(unused_variables)]
    pub async fn read_all_notifications(&self) -> phoenix_core::Result<usize> {
        self.repositories
            .notifications
            .read_all_notifications()
            .await
    }
    #[allow(unused_variables)]
    pub async fn count_unread_notifications(&self) -> phoenix_core::Result<usize> {
        self.repositories
            .notifications
            .count_unread_notifications()
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_notification_preferences(
        &self,
    ) -> phoenix_core::Result<Vec<crate::operations::NotificationPreferenceRow>> {
        self.repositories
            .notifications
            .list_notification_preferences()
            .await
    }
    #[allow(unused_variables)]
    pub async fn set_notification_preference(
        &self,
        kind: &str,
        enabled: bool,
        channel: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .notifications
            .set_notification_preference(kind, enabled, channel)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_benchmark_result(
        &self,
        row: &crate::operations::BenchmarkResultRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .operations
            .insert_benchmark_result(row)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_benchmark_results(
        &self,
        suite: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::operations::BenchmarkResultRow>> {
        self.repositories
            .operations
            .list_benchmark_results(suite, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_credential_request(
        &self,
        row: &crate::operations::CredentialRequestRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .operations
            .insert_credential_request(row)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_credential_requests(
        &self,
    ) -> phoenix_core::Result<Vec<crate::operations::CredentialRequestRow>> {
        self.repositories
            .operations
            .list_credential_requests()
            .await
    }
    #[allow(unused_variables)]
    pub async fn resolve_credential_request(
        &self,
        id: &str,
        state: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .operations
            .resolve_credential_request(id, state)
            .await
    }
    #[allow(unused_variables)]
    pub async fn resource_owner(
        &self,
        resource: crate::ownership::OwnedResource,
        id: &str,
    ) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .ownership
            .resource_owner(resource, id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn check_ownership(
        &self,
        resource: crate::ownership::OwnedResource,
        id: &str,
        principal: &phoenix_security::identity::Principal,
    ) -> phoenix_core::Result<crate::ownership::Ownership> {
        self.repositories
            .ownership
            .check_ownership(resource, id, principal)
            .await
    }
    #[allow(unused_variables)]
    pub async fn set_resource_owner(
        &self,
        resource: crate::ownership::OwnedResource,
        id: &str,
        owner: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .ownership
            .set_resource_owner(resource, id, owner)
            .await
    }
    #[allow(unused_variables)]
    pub async fn claim_legacy_rows(
        &self,
        owner: phoenix_security::identity::UserId,
    ) -> phoenix_core::Result<Vec<(crate::ownership::OwnedResource, usize)>> {
        self.repositories.identity.claim_legacy_rows(owner).await
    }
    #[allow(unused_variables)]
    pub async fn count_legacy_rows(&self) -> phoenix_core::Result<usize> {
        self.repositories.ownership.count_legacy_rows().await
    }
    #[allow(unused_variables)]
    pub async fn list_owned_ids(
        &self,
        resource: crate::ownership::OwnedResource,
        owner: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<String>> {
        self.repositories
            .ownership
            .list_owned_ids(resource, owner, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn ensure_local_peer_identity(
        &self,
        name: &str,
        addresses: &[String],
    ) -> phoenix_core::Result<crate::peers::PeerIdentityRow> {
        self.repositories
            .peers
            .ensure_local_peer_identity(name, addresses)
            .await
    }
    #[allow(unused_variables)]
    pub async fn upsert_peer_identity(
        &self,
        fingerprint: &str,
        name: &str,
        addresses: &[String],
    ) -> phoenix_core::Result<crate::peers::PeerIdentityRow> {
        self.repositories
            .peers
            .upsert_peer_identity(fingerprint, name, addresses)
            .await
    }
    #[allow(unused_variables)]
    pub async fn peer_identity(
        &self,
        fingerprint: &str,
    ) -> phoenix_core::Result<Option<crate::peers::PeerIdentityRow>> {
        self.repositories.peers.peer_identity(fingerprint).await
    }
    #[allow(unused_variables)]
    pub async fn list_peer_identities(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::peers::PeerIdentityRow>> {
        self.repositories.peers.list_peer_identities(limit).await
    }
    #[allow(unused_variables)]
    pub async fn create_peer_invite(
        &self,
        suggested_name: &str,
        created_by: Option<&str>,
        ttl_secs: i64,
    ) -> phoenix_core::Result<crate::peers::PeerInviteRow> {
        self.repositories
            .peers
            .create_peer_invite(suggested_name, created_by, ttl_secs)
            .await
    }
    #[allow(unused_variables)]
    pub async fn latest_open_peer_invite(
        &self,
    ) -> phoenix_core::Result<Option<crate::peers::PeerInviteRow>> {
        self.repositories.peers.latest_open_peer_invite().await
    }
    #[allow(unused_variables)]
    pub async fn accept_peer_invite(
        &self,
        code: &str,
        peer_id: &str,
        peer_name: &str,
    ) -> phoenix_core::Result<(crate::peers::PeerInviteRow, crate::peers::PeerPairingRow)> {
        self.repositories
            .peers
            .accept_peer_invite(code, peer_id, peer_name)
            .await
    }
    #[allow(unused_variables)]
    pub async fn pair_with_peer(
        &self,
        peer_id: &str,
        scope: &str,
        hide_from_ui: bool,
    ) -> phoenix_core::Result<crate::peers::PeerPairingRow> {
        self.repositories
            .peers
            .pair_with_peer(peer_id, scope, hide_from_ui)
            .await
    }
    #[allow(unused_variables)]
    pub async fn peer_pairing(
        &self,
        peer_id: &str,
    ) -> phoenix_core::Result<Option<crate::peers::PeerPairingRow>> {
        self.repositories.peers.peer_pairing(peer_id).await
    }
    #[allow(unused_variables)]
    pub async fn list_peer_pairings(
        &self,
    ) -> phoenix_core::Result<Vec<crate::peers::PeerPairingRow>> {
        self.repositories.peers.list_peer_pairings().await
    }
    #[allow(unused_variables)]
    pub async fn revoke_peer_pairing(&self, peer_id: &str) -> phoenix_core::Result<bool> {
        self.repositories.peers.revoke_peer_pairing(peer_id).await
    }
    #[allow(unused_variables)]
    pub async fn record_peer_receipt(
        &self,
        message_id: &str,
        to_peer_id: &str,
        state: &str,
        detail: Option<&str>,
    ) -> phoenix_core::Result<crate::peers::PeerReceiptRow> {
        self.repositories
            .peers
            .record_peer_receipt(message_id, to_peer_id, state, detail)
            .await
    }
    #[allow(unused_variables)]
    pub async fn peer_receipt(
        &self,
        message_id: &str,
        to_peer_id: &str,
    ) -> phoenix_core::Result<Option<crate::peers::PeerReceiptRow>> {
        self.repositories
            .peers
            .peer_receipt(message_id, to_peer_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn proactive_upsert_item(
        &self,
        item: &crate::proactive::ProactiveItem,
    ) -> phoenix_core::Result<()> {
        unavailable("proactive_upsert_item")
    }
    #[allow(unused_variables)]
    pub async fn proactive_get_item(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::proactive::ProactiveItem>> {
        unavailable("proactive_get_item")
    }
    #[allow(unused_variables)]
    pub async fn proactive_list_items(
        &self,
        status: Option<&str>,
        owner_id: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::proactive::ProactiveItem>> {
        unavailable("proactive_list_items")
    }
    #[allow(unused_variables)]
    pub async fn proactive_decide_item(
        &self,
        id: &str,
        decision: &str,
        decided_by: &str,
        note: Option<&str>,
        snooze_until: Option<&str>,
    ) -> phoenix_core::Result<Option<crate::proactive::ProactiveItem>> {
        unavailable("proactive_decide_item")
    }
    #[allow(unused_variables)]
    pub async fn proactive_wake_snoozed(&self, now: &str) -> phoenix_core::Result<u64> {
        unavailable("proactive_wake_snoozed")
    }
    #[allow(unused_variables)]
    pub async fn proactive_expire_items(&self, now: &str) -> phoenix_core::Result<u64> {
        unavailable("proactive_expire_items")
    }
    #[allow(unused_variables)]
    pub async fn proactive_insert_feedback(
        &self,
        id: &str,
        item_id: &str,
        owner_id: Option<&str>,
        decision: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<()> {
        unavailable("proactive_insert_feedback")
    }
    #[allow(unused_variables)]
    pub async fn proactive_feedback_stats(
        &self,
    ) -> phoenix_core::Result<Vec<crate::proactive::KindDecisionCounts>> {
        unavailable("proactive_feedback_stats")
    }
    #[allow(unused_variables)]
    pub async fn proactive_upsert_watch(
        &self,
        rule: &crate::proactive::WatchRule,
    ) -> phoenix_core::Result<()> {
        unavailable("proactive_upsert_watch")
    }
    #[allow(unused_variables)]
    pub async fn proactive_list_watches(
        &self,
        owner_id: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::proactive::WatchRule>> {
        unavailable("proactive_list_watches")
    }
    #[allow(unused_variables)]
    pub async fn proactive_delete_watch(&self, id: &str) -> phoenix_core::Result<bool> {
        unavailable("proactive_delete_watch")
    }
    #[allow(unused_variables)]
    pub async fn proactive_set_watch_enabled(
        &self,
        id: &str,
        enabled: bool,
    ) -> phoenix_core::Result<Option<crate::proactive::WatchRule>> {
        unavailable("proactive_set_watch_enabled")
    }
    #[allow(unused_variables)]
    pub async fn proactive_mark_watch_triggered(
        &self,
        id: &str,
        at: &str,
    ) -> phoenix_core::Result<()> {
        unavailable("proactive_mark_watch_triggered")
    }
    #[allow(unused_variables)]
    pub async fn proactive_ensure_system_watches(&self) -> phoenix_core::Result<usize> {
        unavailable("proactive_ensure_system_watches")
    }
    #[allow(unused_variables)]
    pub async fn proactive_get_state(
        &self,
        key: &str,
    ) -> phoenix_core::Result<Option<serde_json::Value>> {
        unavailable("proactive_get_state")
    }
    #[allow(unused_variables)]
    pub async fn proactive_set_state(
        &self,
        key: &str,
        value: serde_json::Value,
    ) -> phoenix_core::Result<()> {
        unavailable("proactive_set_state")
    }
    #[allow(unused_variables)]
    pub async fn proactive_count_items_since(&self, cutoff: &str) -> phoenix_core::Result<u64> {
        unavailable("proactive_count_items_since")
    }
    #[allow(unused_variables)]
    pub async fn proactive_pending_signatures(&self) -> phoenix_core::Result<Vec<String>> {
        unavailable("proactive_pending_signatures")
    }
    #[allow(unused_variables)]
    pub async fn proactive_recent_signatures(
        &self,
        window_minutes: u32,
    ) -> phoenix_core::Result<Vec<(String, String)>> {
        unavailable("proactive_recent_signatures")
    }
    #[allow(unused_variables)]
    pub async fn proactive_last_item_created_at(&self) -> phoenix_core::Result<Option<String>> {
        unavailable("proactive_last_item_created_at")
    }
    #[allow(unused_variables)]
    pub async fn proactive_count_runs_state_since(
        &self,
        state: &str,
        modifier: &str,
    ) -> phoenix_core::Result<u64> {
        unavailable("proactive_count_runs_state_since")
    }
    #[allow(unused_variables)]
    pub async fn proactive_runs_finished_since(
        &self,
        cutoff: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::proactive::RunOutcome>> {
        unavailable("proactive_runs_finished_since")
    }
    #[allow(unused_variables)]
    pub async fn proactive_approvals_waiting_since(
        &self,
        cutoff: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::proactive::WaitingApproval>> {
        unavailable("proactive_approvals_waiting_since")
    }
    #[allow(unused_variables)]
    pub async fn proactive_pending_approval_count(&self) -> phoenix_core::Result<u64> {
        unavailable("proactive_pending_approval_count")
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
    #[allow(unused_variables)]
    pub async fn queue_message(
        &self,
        thread_id: phoenix_core::ThreadId,
        content: &str,
    ) -> phoenix_core::Result<crate::queue::QueuedMessage> {
        self.repositories
            .conversations
            .queue_message(thread_id, content)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_queued_messages(
        &self,
        thread_id: phoenix_core::ThreadId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::queue::QueuedMessage>> {
        self.repositories
            .conversations
            .list_queued_messages(thread_id, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn take_queued_messages(
        &self,
        thread_id: phoenix_core::ThreadId,
    ) -> phoenix_core::Result<Vec<crate::queue::QueuedMessage>> {
        self.repositories
            .conversations
            .take_queued_messages(thread_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn create_recipe_run(
        &self,
        id: &str,
        recipe_name: &str,
        thread_id: &str,
        plan: &str,
        max_attempts: i64,
    ) -> phoenix_core::Result<()> {
        unavailable("create_recipe_run")
    }
    #[allow(unused_variables)]
    pub async fn get_recipe_run(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::recipes::RecipeRunRow>> {
        unavailable("get_recipe_run")
    }
    #[allow(unused_variables)]
    pub async fn update_recipe_run(
        &self,
        id: &str,
        state: Option<&str>,
        steps: Option<&str>,
        output: Option<&str>,
        error: Option<&str>,
        ended: bool,
    ) -> phoenix_core::Result<bool> {
        unavailable("update_recipe_run")
    }
    #[allow(unused_variables)]
    pub async fn list_recipe_runs_for_thread(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::recipes::RecipeRunRow>> {
        unavailable("list_recipe_runs_for_thread")
    }
    #[allow(unused_variables)]
    pub async fn list_resumable_recipe_runs(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::recipes::RecipeRunRow>> {
        unavailable("list_resumable_recipe_runs")
    }
    #[allow(unused_variables)]
    pub async fn record_repair_attempt(
        &self,
        loop_id: &str,
        iteration: i64,
        command: &str,
        outcome: &str,
        failure_class: Option<&str>,
        detail: &str,
    ) -> phoenix_core::Result<crate::repair::RepairAttempt> {
        self.repositories
            .repair
            .record_attempt(loop_id, iteration, command, outcome, failure_class, detail)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_repair_attempts(
        &self,
        loop_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::repair::RepairAttempt>> {
        self.repositories.repair.list_attempts(loop_id, limit).await
    }
    #[allow(unused_variables)]
    pub async fn open_repair_handoff(
        &self,
        loop_id: &str,
        reason: &str,
        summary: &str,
        attempts: i64,
    ) -> phoenix_core::Result<crate::repair::RepairHandoff> {
        self.repositories
            .repair
            .open_handoff(loop_id, reason, summary, attempts)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_repair_handoffs(
        &self,
        state_filter: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::repair::RepairHandoff>> {
        self.repositories
            .repair
            .list_handoffs(state_filter, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn resolve_repair_handoff(
        &self,
        id: &str,
        owner_id: &str,
        resolution: &str,
    ) -> phoenix_core::Result<Option<crate::repair::RepairHandoff>> {
        self.repositories
            .repair
            .resolve_handoff(id, owner_id, resolution)
            .await
    }
    #[allow(unused_variables)]
    pub async fn restore_export(
        &self,
        export: &crate::export::ThreadExport,
        options: &crate::restore::RestoreOptions,
    ) -> phoenix_core::Result<crate::restore::RestoreReport> {
        unavailable("restore_export")
    }
    #[allow(unused_variables)]
    pub async fn record_routing_decision(
        &self,
        decision: crate::routing::RoutingDecision,
    ) -> phoenix_core::Result<String> {
        self.repositories
            .routing
            .record_routing_decision(decision)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_routing_decisions(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::routing::RoutingDecisionRow>> {
        self.repositories
            .routing
            .list_routing_decisions(limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn record_rsi_prediction(
        &self,
        predicted: f64,
        run_id: Option<phoenix_core::RunId>,
    ) -> phoenix_core::Result<crate::rsi::RecordedPrediction> {
        self.repositories
            .operations
            .record_rsi_prediction(predicted, run_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn resolve_rsi_prediction(
        &self,
        id: &str,
        outcome: bool,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .operations
            .resolve_rsi_prediction(id, outcome)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_rsi_predictions(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::rsi::RecordedPrediction>> {
        self.repositories
            .operations
            .list_rsi_predictions(limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn count_run_outcomes(&self) -> phoenix_core::Result<(i64, i64)> {
        self.repositories.runs.count_run_outcomes().await
    }
    #[allow(unused_variables)]
    pub async fn count_run_outcomes_for_owner(
        &self,
        owner_id: &str,
    ) -> phoenix_core::Result<(i64, i64)> {
        self.repositories
            .runs
            .scoped_to(owner_id)
            .count_run_outcomes()
            .await
    }
    #[allow(unused_variables)]
    pub async fn create_scheduled_job(
        &self,
        job: &crate::scheduled::NewScheduledJob,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .scheduled_jobs
            .create_scheduled_job(job)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_scheduled_jobs(
        &self,
    ) -> phoenix_core::Result<Vec<crate::scheduled::ScheduledJob>> {
        self.repositories.scheduled_jobs.list_scheduled_jobs().await
    }
    #[allow(unused_variables)]
    pub async fn get_scheduled_job(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::scheduled::ScheduledJob>> {
        self.repositories.scheduled_jobs.get_scheduled_job(id).await
    }
    #[allow(unused_variables)]
    pub async fn set_scheduled_job_state(
        &self,
        id: &str,
        state: crate::scheduled::JobState,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .scheduled_jobs
            .set_scheduled_job_state(id, state)
            .await
    }
    #[allow(unused_variables)]
    pub async fn queue_scheduled_job_now(&self, id: &str, now: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .scheduled_jobs
            .queue_scheduled_job_now(id, now)
            .await
    }
    #[allow(unused_variables)]
    pub async fn remove_scheduled_job(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .scheduled_jobs
            .remove_scheduled_job(id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn claim_due_occurrence(
        &self,
        job_id: &str,
        now: &str,
        next_run_at: Option<&str>,
    ) -> phoenix_core::Result<Option<crate::scheduled::ClaimedOccurrence>> {
        self.repositories
            .scheduled_jobs
            .claim_due_occurrence(job_id, now, next_run_at)
            .await
    }
    #[allow(unused_variables)]
    pub async fn finish_scheduled_run(
        &self,
        job_id: &str,
        instant: &str,
        status: &str,
        run_id: Option<&str>,
        detail: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .scheduled_jobs
            .finish_scheduled_run(job_id, instant, status, run_id, detail)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_scheduled_runs(
        &self,
        job_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::scheduled::ScheduledRun>> {
        self.repositories
            .scheduled_jobs
            .list_scheduled_runs(job_id, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn search_sessions(
        &self,
        request: &crate::search::SearchQuery,
    ) -> phoenix_core::Result<crate::search::SearchResults> {
        self.repositories
            .session_search
            .search_sessions(request)
            .await
    }
    #[allow(unused_variables)]
    pub async fn search_sessions_for_owner(
        &self,
        request: &crate::search::SearchQuery,
        owner_id: &str,
    ) -> phoenix_core::Result<crate::search::SearchResults> {
        unavailable("search_sessions_for_owner")
    }
    #[allow(unused_variables)]
    pub async fn rebuild_session_index(&self) -> phoenix_core::Result<usize> {
        unavailable("rebuild_session_index")
    }
    #[allow(unused_variables)]
    pub async fn list_skills(&self) -> phoenix_core::Result<Vec<crate::skills::SkillRow>> {
        self.repositories.skills.list_skills().await
    }
    #[allow(unused_variables)]
    pub async fn register_skill(
        &self,
        name: &str,
        description: &str,
        path: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .skills
            .register_skill(name, description, path)
            .await
    }
    #[allow(unused_variables)]
    pub async fn update_skill_description(
        &self,
        name: &str,
        description: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .skills
            .update_skill_description(name, description)
            .await
    }
    #[allow(unused_variables)]
    pub async fn remove_skill(&self, name: &str) -> phoenix_core::Result<bool> {
        self.repositories.skills.remove_skill(name).await
    }
    #[allow(unused_variables)]
    pub async fn get_skill_tier(
        &self,
        skill_name: &str,
    ) -> phoenix_core::Result<Option<crate::skills::SkillTierRow>> {
        self.repositories.skills.get_skill_tier(skill_name).await
    }
    #[allow(unused_variables)]
    pub async fn set_skill_tier(
        &self,
        skill_name: &str,
        tier: crate::skills::SkillTier,
        reason: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .skills
            .set_skill_tier(skill_name, tier, reason)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_skill_tiers(&self) -> phoenix_core::Result<Vec<crate::skills::SkillTierRow>> {
        self.repositories.skills.list_skill_tiers().await
    }
    #[allow(unused_variables)]
    pub async fn insert_skill_proposal(
        &self,
        proposal: &crate::skills::SkillProposalRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .skills
            .insert_skill_proposal(proposal)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_skill_proposals(
        &self,
        skill_name: Option<&str>,
        state: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::skills::SkillProposalRow>> {
        self.repositories
            .skills
            .list_skill_proposals(skill_name, state)
            .await
    }
    #[allow(unused_variables)]
    pub async fn get_skill_proposal(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::skills::SkillProposalRow>> {
        self.repositories.skills.get_skill_proposal(id).await
    }
    #[allow(unused_variables)]
    pub async fn review_skill_proposal(
        &self,
        id: &str,
        state: &str,
        reviewed_by: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .skills
            .review_skill_proposal(id, state, reviewed_by, note)
            .await
    }
    #[allow(unused_variables)]
    pub async fn record_skill_use(&self, skill_name: &str) -> phoenix_core::Result<()> {
        self.repositories.skills.record_skill_use(skill_name).await
    }
    #[allow(unused_variables)]
    pub async fn list_skill_usage(
        &self,
    ) -> phoenix_core::Result<Vec<crate::skills::SkillUsageRow>> {
        self.repositories.skills.list_skill_usage().await
    }
    #[allow(unused_variables)]
    pub async fn pin_skill(&self, skill_name: &str) -> phoenix_core::Result<()> {
        self.repositories.skills.pin_skill(skill_name).await
    }
    #[allow(unused_variables)]
    pub async fn unpin_skill(&self, skill_name: &str) -> phoenix_core::Result<bool> {
        self.repositories.skills.unpin_skill(skill_name).await
    }
    #[allow(unused_variables)]
    pub async fn list_pinned_skills(&self) -> phoenix_core::Result<Vec<String>> {
        self.repositories.skills.list_pinned_skills().await
    }
    #[allow(unused_variables)]
    pub async fn insert_skill_revision(
        &self,
        revision: &crate::skills::SkillRevisionRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .skills
            .insert_skill_revision(revision)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_skill_revisions(
        &self,
        skill_name: &str,
    ) -> phoenix_core::Result<Vec<crate::skills::SkillRevisionRow>> {
        self.repositories
            .skills
            .list_skill_revisions(skill_name)
            .await
    }
    #[allow(unused_variables)]
    pub async fn next_skill_version(&self, skill_name: &str) -> phoenix_core::Result<i64> {
        self.repositories
            .skills
            .next_skill_version(skill_name)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_skill_graph_edge(
        &self,
        from_skill: &str,
        to_skill: &str,
        relation: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .skills
            .insert_skill_graph_edge(from_skill, to_skill, relation)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_skill_graph(
        &self,
    ) -> phoenix_core::Result<Vec<crate::skills::SkillGraphRow>> {
        self.repositories.skills.list_skill_graph().await
    }
    #[allow(unused_variables)]
    pub async fn insert_skill_curator_log(
        &self,
        row: &crate::skills::SkillCuratorRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.skills.insert_skill_curator_log(row).await
    }
    #[allow(unused_variables)]
    pub async fn list_skill_curator_log(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::skills::SkillCuratorRow>> {
        self.repositories.skills.list_skill_curator_log(limit).await
    }
    #[allow(unused_variables)]
    pub fn new_at_version(path: &std::path::Path, version: i64) -> phoenix_core::Result<Self> {
        unavailable("new_at_version")
    }
    #[allow(unused_variables)]
    pub fn new(path: &std::path::Path) -> phoenix_core::Result<Self> {
        // A legacy file database (an existing regular file, such as an old SQLite
        // `phoenix.db`) can never be opened by this backend: SurrealDB 4's
        // `surrealkv` engine only opens directories, so refuse it before connecting.
        // A path that does not exist yet is not a legacy database — SurrealDB 4
        // bootstraps the datastore directory on demand, which is how fresh local
        // installations (and the hosts' tests) open their store.
        if path.is_file() {
            return Err(phoenix_core::PhoenixError::Unavailable(format!(
                "Store::new cannot open a legacy file database at {}; open SurrealRepositories and use store_for_owner instead",
                path.display()
            )));
        }
        let endpoint = if path.as_os_str().is_empty() || path == std::path::Path::new(":memory:") {
            crate::config::SurrealEndpoint::Memory
        } else {
            crate::config::SurrealEndpoint::Local {
                path: path.to_path_buf(),
            }
        };
        let cfg = crate::config::SurrealConfig {
            endpoint,
            namespace: "phoenix".into(),
            database: "phoenix".into(),
            username: None,
            password: None,
        };
        let open_fut = async {
            let repos = crate::SurrealRepositories::open(&cfg, crate::LOCAL_OWNER_SCOPE)
                .await
                .map_err(|e| phoenix_core::PhoenixError::Internal(e.to_string()))?;
            Ok(repos.store_for_owner(crate::LOCAL_OWNER_SCOPE))
        };
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread {
                tokio::task::block_in_place(|| handle.block_on(open_fut))
            } else {
                std::thread::scope(|s| {
                    s.spawn(|| {
                        let rt = tokio::runtime::Builder::new_current_thread()
                            .enable_all()
                            .build()
                            .map_err(|e| phoenix_core::PhoenixError::Internal(e.to_string()))?;
                        rt.block_on(open_fut)
                    })
                    .join()
                    .map_err(|_| {
                        phoenix_core::PhoenixError::Internal(
                            "Store::new helper thread panicked".into(),
                        )
                    })?
                })
            }
        } else {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| phoenix_core::PhoenixError::Internal(e.to_string()))?;
            rt.block_on(open_fut)
        }
    }
    #[allow(unused_variables)]
    pub async fn health_check(&self) -> phoenix_core::Result<()> {
        self.repositories.health.health_check().await
    }
    #[allow(unused_variables)]
    pub async fn execute_statement(&self, sql: &str) -> phoenix_core::Result<usize> {
        unavailable("execute_statement")
    }
    #[allow(unused_variables)]
    pub async fn schema_version(&self) -> phoenix_core::Result<i64> {
        unavailable("schema_version")
    }
    #[allow(unused_variables)]
    pub async fn vacuum_into(&self, target: &std::path::Path) -> phoenix_core::Result<()> {
        unavailable("vacuum_into")
    }
    #[allow(unused_variables)]
    pub async fn create_thread(
        &self,
        id: phoenix_core::ThreadId,
        title: Option<&str>,
        workspace: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .create_thread(id, title, workspace)
            .await
    }
    #[allow(unused_variables)]
    pub async fn get_thread(
        &self,
        id: phoenix_core::ThreadId,
    ) -> phoenix_core::Result<Option<crate::store::ThreadRow>> {
        self.repositories.conversations.get_thread(id).await
    }
    #[allow(unused_variables)]
    pub async fn list_threads(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::ThreadRow>> {
        self.repositories.conversations.list_threads(limit).await
    }
    #[allow(unused_variables)]
    pub async fn archive_thread(&self, id: phoenix_core::ThreadId) -> phoenix_core::Result<bool> {
        unavailable("archive_thread")
    }
    #[allow(unused_variables)]
    pub async fn unarchive_thread(&self, id: phoenix_core::ThreadId) -> phoenix_core::Result<bool> {
        unavailable("unarchive_thread")
    }
    #[allow(unused_variables)]
    pub async fn delete_thread(&self, id: phoenix_core::ThreadId) -> phoenix_core::Result<bool> {
        self.repositories.conversations.delete_thread(id).await
    }
    #[allow(unused_variables)]
    pub async fn insert_message(&self, msg: &crate::store::MessageRow) -> phoenix_core::Result<()> {
        self.repositories.conversations.insert_message(msg).await
    }
    #[allow(unused_variables)]
    pub async fn list_messages(
        &self,
        thread_id: phoenix_core::ThreadId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::MessageRow>> {
        self.repositories
            .conversations
            .list_messages(thread_id, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_messages_for_run(
        &self,
        run_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::MessageRow>> {
        self.repositories
            .conversations
            .list_run_messages(run_id, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn create_run(
        &self,
        id: phoenix_core::RunId,
        thread_id: phoenix_core::ThreadId,
        input: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .runs
            .create_run_with_parent(id, thread_id, input, None)
            .await
    }
    #[allow(unused_variables)]
    pub async fn create_run_with_parent(
        &self,
        id: phoenix_core::RunId,
        thread_id: phoenix_core::ThreadId,
        input: &str,
        parent_run_id: Option<phoenix_core::RunId>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .runs
            .create_run_with_parent(id, thread_id, input, parent_run_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn create_tool_approval(
        &self,
        id: phoenix_core::ApprovalId,
        run_id: phoenix_core::RunId,
        thread_id: phoenix_core::ThreadId,
        call_id: &str,
        tool: &str,
        args_json: &str,
        argument_digest: &str,
        risk: &str,
        reason: &str,
        expires_at: &str,
        checkpoint_json: &str,
    ) -> phoenix_core::Result<crate::store::ApprovalRow> {
        let row = crate::ApprovalRow {
            id: id.to_string(),
            run_id: run_id.to_string(),
            thread_id: Some(thread_id.to_string()),
            call_id: Some(call_id.into()),
            tool: tool.into(),
            args_json: Some(args_json.into()),
            argument_digest: Some(argument_digest.into()),
            risk: risk.into(),
            reason: Some(reason.into()),
            state: "pending".into(),
            decision_scope: None,
            created_at: Some(chrono::Utc::now().to_rfc3339()),
            expires_at: Some(expires_at.into()),
            decided_at: None,
            actor: None,
            consumed_at: None,
            note: None,
        };
        self.repositories
            .approvals
            .create_tool_approval(&row, checkpoint_json)
            .await?;
        // A prior approval can win deduplication; return the authoritative row,
        // not the caller's newly generated id or a fabricated initial state.
        self.repositories
            .approvals
            .get_approval_for_call(&run_id.to_string(), call_id)
            .await?
            .ok_or_else(|| {
                PhoenixError::Storage("persisted tool approval was not found after creation".into())
            })
    }
    #[allow(unused_variables)]
    pub async fn get_approval(
        &self,
        id: phoenix_core::ApprovalId,
    ) -> phoenix_core::Result<Option<crate::store::ApprovalRow>> {
        self.repositories
            .approvals
            .get_approval(&id.to_string())
            .await
    }
    #[allow(unused_variables)]
    pub async fn get_approval_for_call(
        &self,
        run_id: &phoenix_core::RunId,
        call_id: &str,
    ) -> phoenix_core::Result<Option<crate::store::ApprovalRow>> {
        self.repositories
            .approvals
            .get_approval_for_call(&run_id.to_string(), call_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_pending_approvals(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::ApprovalRow>> {
        self.repositories
            .approvals
            .list_pending_approvals(limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn decide_tool_approval(
        &self,
        id: phoenix_core::ApprovalId,
        allow: bool,
        actor: &str,
        note: Option<&str>,
        scope: Option<&str>,
    ) -> phoenix_core::Result<crate::store::ApprovalRow> {
        self.repositories
            .approvals
            .decide_tool_approval(&id.to_string(), allow, actor, note, scope)
            .await
    }
    #[allow(unused_variables)]
    pub async fn consume_tool_approval(
        &self,
        id: phoenix_core::ApprovalId,
    ) -> phoenix_core::Result<crate::store::ApprovalRow> {
        self.repositories
            .approvals
            .consume_tool_approval(&id.to_string())
            .await
    }
    #[allow(unused_variables)]
    pub async fn revoke_tool_approval(
        &self,
        id: phoenix_core::ApprovalId,
        reason: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .approvals
            .revoke_tool_approval(&id.to_string(), reason)
            .await
    }
    #[allow(unused_variables)]
    pub async fn expire_tool_approval(
        &self,
        id: phoenix_core::ApprovalId,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .approvals
            .expire_tool_approval(&id.to_string())
            .await
    }
    #[allow(unused_variables)]
    pub async fn link_task_run_claim(
        &self,
        task_id: phoenix_core::TaskId,
        worker_id: &str,
        run_id: phoenix_core::RunId,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tasks
            .link_task_run_claim(task_id, worker_id, run_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_task_run_ids(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Vec<phoenix_core::RunId>> {
        self.repositories.tasks.list_task_run_ids(task_id).await
    }
    #[allow(unused_variables)]
    pub async fn latest_turn_diff(
        &self,
        run_id: phoenix_core::RunId,
    ) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .runs
            .latest_event_kind(run_id, "turn.diff")
            .await
            .map(|event| event.map(|event| event.payload))
    }
    #[allow(unused_variables)]
    pub async fn update_run_state(
        &self,
        id: phoenix_core::RunId,
        state: phoenix_core::RunState,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .runs
            .transition_state(id, state, None)
            .await
    }
    #[allow(unused_variables)]
    pub async fn transition_run_state(
        &self,
        id: phoenix_core::RunId,
        next: phoenix_core::RunState,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .runs
            .transition_state(id, next, None)
            .await
    }
    #[allow(unused_variables)]
    pub async fn complete_run_with_output(
        &self,
        id: phoenix_core::RunId,
        output: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .runs
            .complete_run_with_output(id, output)
            .await
    }
    #[allow(unused_variables)]
    pub async fn transition_run_state_with_error(
        &self,
        id: phoenix_core::RunId,
        next: phoenix_core::RunState,
        error: Option<String>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .runs
            .transition_state(id, next, error.as_deref())
            .await
    }
    #[allow(unused_variables)]
    pub async fn request_run_cancellation(
        &self,
        id: phoenix_core::RunId,
    ) -> phoenix_core::Result<()> {
        self.repositories.runs.request_run_cancellation(id).await
    }
    #[allow(unused_variables)]
    pub async fn recover_in_flight_runs(
        &self,
    ) -> phoenix_core::Result<crate::store::RunRecoverySummary> {
        self.repositories.runs.recover_in_flight_runs().await
    }
    #[allow(unused_variables)]
    pub async fn get_run(
        &self,
        id: phoenix_core::RunId,
    ) -> phoenix_core::Result<Option<crate::store::RunRow>> {
        self.repositories.runs.get_run(id).await
    }
    #[allow(unused_variables)]
    pub async fn set_run_failure_class(
        &self,
        id: phoenix_core::RunId,
        class: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories.runs.classify_run_failure(id, class).await
    }
    #[allow(unused_variables)]
    pub async fn subtree_tool_call_count(
        &self,
        id: phoenix_core::RunId,
    ) -> phoenix_core::Result<u64> {
        self.repositories.runs.subtree_tool_call_count(id).await
    }
    #[allow(unused_variables)]
    pub async fn is_resumable_root_chat(
        &self,
        id: phoenix_core::RunId,
    ) -> phoenix_core::Result<bool> {
        unavailable("is_resumable_root_chat")
    }
    #[allow(unused_variables)]
    pub async fn is_resumable_subagent(
        &self,
        id: phoenix_core::RunId,
    ) -> phoenix_core::Result<bool> {
        unavailable("is_resumable_subagent")
    }
    #[allow(unused_variables)]
    pub async fn list_child_runs(
        &self,
        parent_run_id: phoenix_core::RunId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::RunRow>> {
        self.repositories
            .runs
            .list_child_run_activity(parent_run_id, limit)
            .await
            .map(|children| children.into_iter().map(|child| child.run).collect())
    }
    #[allow(unused_variables)]
    pub async fn list_child_run_activity(
        &self,
        parent_run_id: phoenix_core::RunId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::ChildRunActivity>> {
        self.repositories
            .runs
            .list_child_run_activity(parent_run_id, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_child_run_activity_page(
        &self,
        parent_run_id: phoenix_core::RunId,
        after: Option<(&str, &str)>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::ChildRunActivity>> {
        self.repositories
            .runs
            .list_child_run_activity_page(parent_run_id, after, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_runs(&self, limit: usize) -> phoenix_core::Result<Vec<crate::store::RunRow>> {
        self.repositories.runs.list_runs(limit).await
    }
    #[allow(unused_variables)]
    pub async fn list_active_runs(&self) -> phoenix_core::Result<Vec<crate::store::RunRow>> {
        self.repositories.runs.list_active_runs().await
    }
    #[allow(unused_variables)]
    pub async fn list_runs_for_thread(
        &self,
        thread_id: phoenix_core::ThreadId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::RunRow>> {
        self.repositories
            .runs
            .list_runs_for_thread(thread_id, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_event(&self, event: &crate::store::EventRow) -> phoenix_core::Result<()> {
        unavailable("insert_event")
    }
    #[allow(unused_variables)]
    pub async fn append_event(&self, event: &crate::store::EventRow) -> phoenix_core::Result<i64> {
        self.repositories.runs.append_event(event).await
    }
    #[allow(unused_variables)]
    pub async fn append_agent_progress(
        &self,
        run_id: phoenix_core::RunId,
        note: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .runs
            .append_agent_progress(run_id, note)
            .await
    }
    #[allow(unused_variables)]
    pub async fn append_agent_heartbeat(
        &self,
        run_id: phoenix_core::RunId,
        note: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .runs
            .append_agent_heartbeat(run_id, note)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_events(
        &self,
        run_id: phoenix_core::RunId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::EventRow>> {
        self.repositories
            .runs
            .list_events_after(run_id, -1, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_events_after(
        &self,
        run_id: phoenix_core::RunId,
        after_seq: i64,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::EventRow>> {
        self.repositories
            .runs
            .list_events_after(run_id, after_seq, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn latest_event_seq(&self, run_id: phoenix_core::RunId) -> phoenix_core::Result<i64> {
        self.repositories.runs.latest_event_seq(run_id).await
    }
    #[allow(unused_variables)]
    pub async fn next_event_seq(&self, run_id: phoenix_core::RunId) -> phoenix_core::Result<i64> {
        unavailable("next_event_seq")
    }
    #[allow(unused_variables)]
    pub async fn insert_task(&self, task: &crate::store::TaskRow) -> phoenix_core::Result<()> {
        self.repositories.tasks.insert_task(task).await
    }
    #[allow(unused_variables)]
    pub async fn update_task_state(
        &self,
        id: phoenix_core::TaskId,
        state: phoenix_core::TaskState,
    ) -> phoenix_core::Result<()> {
        self.repositories.tasks.update_task_state(id, state).await
    }
    #[allow(unused_variables)]
    pub async fn request_task_cancellation(
        &self,
        id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<crate::store::TaskCancellationStatus> {
        self.repositories.tasks.request_task_cancellation(id).await
    }
    #[allow(unused_variables)]
    pub async fn task_cancellation_requested(
        &self,
        id: phoenix_core::TaskId,
        worker_id: &str,
        attempt: i64,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .tasks
            .task_cancellation_requested(id, worker_id, attempt)
            .await
    }
    #[allow(unused_variables)]
    pub async fn finish_task_cancellation(
        &self,
        id: phoenix_core::TaskId,
        worker_id: &str,
        attempt: i64,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tasks
            .finish_task_cancellation(id, worker_id, attempt)
            .await
    }
    #[allow(unused_variables)]
    pub async fn get_task(
        &self,
        id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Option<crate::store::TaskRow>> {
        self.repositories.tasks.get_task(id).await
    }
    #[allow(unused_variables)]
    pub async fn set_task_dependencies(
        &self,
        task_id: phoenix_core::TaskId,
        dependencies: Vec<phoenix_core::TaskId>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tasks
            .replace_task_dependencies(task_id, dependencies)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_task_dependencies(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Vec<phoenix_core::TaskId>> {
        self.repositories
            .tasks
            .list_task_dependencies(task_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn completed_task_dependency_results(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Vec<crate::store::TaskDependencyResult>> {
        self.repositories
            .tasks
            .completed_task_dependency_results(task_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn claim_next_task(
        &self,
        worker_id: &str,
        max_concurrency: usize,
        lease_seconds: u64,
    ) -> phoenix_core::Result<Option<crate::store::TaskClaim>> {
        self.repositories
            .tasks
            .claim_next_task(worker_id, max_concurrency, lease_seconds)
            .await
    }
    #[allow(unused_variables)]
    pub async fn renew_task_lease(
        &self,
        task_id: phoenix_core::TaskId,
        worker_id: &str,
        lease_seconds: u64,
    ) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .tasks
            .renew_task_lease(task_id, worker_id, lease_seconds)
            .await
    }
    #[allow(unused_variables)]
    pub async fn recover_expired_task_leases(&self) -> phoenix_core::Result<usize> {
        self.repositories.tasks.recover_expired_task_leases().await
    }
    #[allow(unused_variables)]
    pub async fn fail_task_claim(
        &self,
        task_id: phoenix_core::TaskId,
        worker_id: &str,
        reason: &str,
    ) -> phoenix_core::Result<phoenix_core::TaskState> {
        self.repositories
            .tasks
            .fail_task_claim(task_id, worker_id, reason)
            .await
    }
    #[allow(unused_variables)]
    pub async fn park_task_claim_for_verification(
        &self,
        task_id: phoenix_core::TaskId,
        worker_id: &str,
        result: &str,
        verification_report: serde_json::Value,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tasks
            .park_task_claim_for_verification(task_id, worker_id, result, &verification_report)
            .await
    }
    #[allow(unused_variables)]
    pub async fn complete_task_claim(
        &self,
        task_id: phoenix_core::TaskId,
        worker_id: &str,
        result: &str,
        verification_evidence: serde_json::Value,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tasks
            .complete_task_claim(task_id, worker_id, result, &verification_evidence)
            .await
    }
    #[allow(unused_variables)]
    pub async fn resolve_task_review(
        &self,
        task_id: phoenix_core::TaskId,
        decision: crate::store::TaskReviewDecision,
        reviewer: &str,
        reason: &str,
        evidence: serde_json::Value,
    ) -> phoenix_core::Result<phoenix_core::TaskState> {
        self.repositories
            .tasks
            .resolve_task_review(task_id, decision, reviewer, reason, &evidence)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_task_events(
        &self,
        task_id: phoenix_core::TaskId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::TaskEventRow>> {
        self.repositories
            .tasks
            .list_task_events(task_id, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn add_task_comment(
        &self,
        task_id: phoenix_core::TaskId,
        author: &str,
        kind: &str,
        body: &str,
    ) -> phoenix_core::Result<crate::store::TaskCommentRow> {
        unavailable("add_task_comment")
    }
    #[allow(unused_variables)]
    pub async fn list_task_comments(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Vec<crate::store::TaskCommentRow>> {
        unavailable("list_task_comments")
    }
    #[allow(unused_variables)]
    pub async fn add_task_attachment(
        &self,
        task_id: phoenix_core::TaskId,
        kind: &str,
        reference: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<crate::store::TaskAttachmentRow> {
        unavailable("add_task_attachment")
    }
    #[allow(unused_variables)]
    pub async fn list_task_attachments(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Vec<crate::store::TaskAttachmentRow>> {
        unavailable("list_task_attachments")
    }
    #[allow(unused_variables)]
    pub async fn unblock_task(
        &self,
        id: phoenix_core::TaskId,
        reason: &str,
        author: &str,
    ) -> phoenix_core::Result<()> {
        unavailable("unblock_task")
    }
    #[allow(unused_variables)]
    pub async fn list_tasks_by_goal(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<crate::store::TaskRow>> {
        self.repositories.tasks.list_tasks_by_goal(goal_id).await
    }
    #[allow(unused_variables)]
    pub async fn list_tasks(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::TaskRow>> {
        self.repositories
            .tasks
            .list_tasks_by_state(phoenix_core::TaskState::Pending, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn assign_task_owner(
        &self,
        id: phoenix_core::TaskId,
        owner: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        unavailable("assign_task_owner")
    }
    #[allow(unused_variables)]
    pub async fn list_goal_task_dependency_edges(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<(String, String)>> {
        self.repositories
            .tasks
            .list_goal_task_dependency_edges(goal_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_goal_task_routes(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<crate::store::TaskRouteRow>> {
        self.repositories.tasks.list_goal_task_routes(goal_id).await
    }
    #[allow(unused_variables)]
    pub async fn list_goal_task_graph_rows(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<crate::store::TaskGraphRow>> {
        self.repositories
            .tasks
            .list_goal_task_graph_rows(goal_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_tasks_by_state(
        &self,
        state: phoenix_core::TaskState,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::TaskRow>> {
        self.repositories
            .tasks
            .list_tasks_by_state(state, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn apply_goal_task_plan(
        &self,
        goal_id: phoenix_core::GoalId,
        plan_json: String,
        tasks: Vec<crate::store::TaskRow>,
        dependencies: Vec<(phoenix_core::TaskId, Vec<phoenix_core::TaskId>)>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tasks
            .apply_goal_task_plan(goal_id, plan_json, tasks, dependencies, Vec::new())
            .await
    }
    #[allow(unused_variables)]
    pub async fn apply_goal_task_plan_with_routes(
        &self,
        goal_id: phoenix_core::GoalId,
        plan_json: String,
        tasks: Vec<crate::store::TaskRow>,
        dependencies: Vec<(phoenix_core::TaskId, Vec<phoenix_core::TaskId>)>,
        routes: Vec<crate::store::TaskRoute>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tasks
            .apply_goal_task_plan(goal_id, plan_json, tasks, dependencies, routes)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_goal(&self, goal: &crate::store::GoalRow) -> phoenix_core::Result<()> {
        self.repositories.tasks.insert_goal(goal).await
    }
    #[allow(unused_variables)]
    pub async fn update_goal_state(
        &self,
        id: phoenix_core::GoalId,
        state: phoenix_core::GoalState,
    ) -> phoenix_core::Result<()> {
        self.repositories.tasks.update_goal_state(id, state).await
    }
    #[allow(unused_variables)]
    pub async fn get_goal(
        &self,
        id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Option<crate::store::GoalRow>> {
        self.repositories.tasks.get_goal(id).await
    }
    #[allow(unused_variables)]
    pub async fn list_goals(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::GoalRow>> {
        self.repositories.tasks.list_goals(limit).await
    }
    #[allow(unused_variables)]
    pub async fn insert_pending_memory_proposal(
        &self,
        proposal: &crate::store::PendingMemoryProposalRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .insert_pending_memory_proposal(proposal)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_pending_memory_proposals(
        &self,
    ) -> phoenix_core::Result<Vec<crate::store::PendingMemoryProposalRow>> {
        self.repositories
            .memory
            .list_pending_memory_proposals()
            .await
    }
    #[allow(unused_variables)]
    pub async fn get_pending_memory_proposal(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::store::PendingMemoryProposalRow>> {
        self.repositories
            .memory
            .get_pending_memory_proposal(id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn reject_pending_memory_proposal(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .reject_pending_memory_proposal(id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn approve_pending_memory_proposal(
        &self,
        id: &str,
        item: &crate::store::MemoryRow,
    ) -> phoenix_core::Result<bool> {
        unavailable("approve_pending_memory_proposal")
    }
    #[allow(unused_variables)]
    pub async fn insert_memory(&self, item: &crate::store::MemoryRow) -> phoenix_core::Result<()> {
        unavailable("insert_memory")
    }
    #[allow(unused_variables)]
    pub async fn search_memory(
        &self,
        query: &str,
        scope: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::MemoryRow>> {
        self.repositories
            .memory
            .search_memory(query, scope, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn get_memory(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::store::MemoryRow>> {
        self.repositories.memory.get_memory(id).await
    }
    #[allow(unused_variables)]
    pub async fn search_memory_terms(
        &self,
        terms: &[String],
        scope: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::MemoryRow>> {
        self.repositories
            .memory
            .search_memory_terms(terms, scope, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn delete_memory(&self, id: &str) -> phoenix_core::Result<()> {
        unavailable("delete_memory")
    }
    #[allow(unused_variables)]
    pub async fn prune_expired_memories(&self) -> phoenix_core::Result<usize> {
        self.repositories.memory.prune_expired_memories().await
    }
    #[allow(unused_variables)]
    pub async fn prune_duplicate_memories(&self) -> phoenix_core::Result<usize> {
        self.repositories.memory.prune_duplicate_memories().await
    }
    #[allow(unused_variables)]
    pub async fn insert_usage(
        &self,
        record: &crate::store::UsageRecord,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_usage")
    }
    #[allow(unused_variables)]
    pub async fn apply_provider_usage(
        &self,
        record: &crate::store::UsageRecord,
        steps: u64,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .usage
            .apply_provider_usage(record, steps)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_usage_records(
        &self,
        run_id: Option<String>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::UsageRecord>> {
        self.repositories
            .usage
            .list_usage_records(run_id, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn usage_totals(
        &self,
        run_id: Option<String>,
    ) -> phoenix_core::Result<crate::store::UsageTotals> {
        self.repositories.usage.usage_totals(run_id).await
    }
    #[allow(unused_variables)]
    pub async fn kv_get(&self, key: &str) -> phoenix_core::Result<Option<String>> {
        self.repositories.identity.kv_get(key).await
    }
    #[allow(unused_variables)]
    pub async fn kv_set(&self, key: &str, value: &str) -> phoenix_core::Result<()> {
        self.repositories.identity.kv_set(key, value).await
    }
    #[allow(unused_variables)]
    pub async fn kv_del(&self, key: &str) -> phoenix_core::Result<bool> {
        self.repositories.identity.kv_del(key).await
    }
    #[allow(unused_variables)]
    pub async fn update_thread(
        &self,
        id: phoenix_core::ThreadId,
        title: Option<&str>,
        workspace: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .update_thread(id, title, workspace)
            .await
    }
    #[allow(unused_variables)]
    pub async fn set_thread_state(
        &self,
        thread_id: &str,
        key: &str,
        value: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .set_thread_state(parse_key(thread_id)?, key, value)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_thread_state(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Vec<crate::threads::ThreadStateRow>> {
        self.repositories
            .conversations
            .list_thread_state(parse_key(thread_id)?)
            .await
    }
    #[allow(unused_variables)]
    pub async fn append_thread_history(
        &self,
        entry: &crate::threads::ThreadHistoryRow,
    ) -> phoenix_core::Result<i64> {
        self.repositories
            .conversations
            .append_thread_history(entry)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_thread_history(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::threads::ThreadHistoryRow>> {
        self.repositories
            .conversations
            .list_thread_history(parse_key(thread_id)?, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_thread_branch(
        &self,
        branch: &crate::threads::ThreadBranchRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_thread_branch(branch)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_thread_branches(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Vec<crate::threads::ThreadBranchRow>> {
        unavailable("list_thread_branches")
    }
    #[allow(unused_variables)]
    pub async fn insert_thread_feedback(
        &self,
        feedback: &crate::threads::ThreadFeedbackRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_thread_feedback(feedback)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_thread_feedback(
        &self,
        thread_id: &str,
        run_id: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::threads::ThreadFeedbackRow>> {
        self.repositories
            .conversations
            .list_thread_feedback(thread_id, run_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn delete_thread_feedback(&self, id: &str) -> phoenix_core::Result<bool> {
        unavailable("delete_thread_feedback")
    }
    #[allow(unused_variables)]
    pub async fn delete_thread_feedback_for_thread(
        &self,
        thread_id: &str,
        id: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .delete_thread_feedback(thread_id, id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_thread_upload(
        &self,
        upload: &crate::threads::ThreadUploadRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_thread_upload(upload)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_thread_uploads(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Vec<crate::threads::ThreadUploadRow>> {
        self.repositories
            .conversations
            .list_thread_uploads(thread_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn delete_thread_upload(
        &self,
        thread_id: &str,
        filename: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .delete_thread_upload(thread_id, filename)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_thread_artifact(
        &self,
        artifact: &crate::threads::ThreadArtifactRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_thread_artifact(artifact)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_thread_artifacts(
        &self,
        thread_id: &str,
        run_id: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::threads::ThreadArtifactRow>> {
        self.repositories
            .conversations
            .list_thread_artifacts(thread_id, run_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_thread_suggestion(
        &self,
        suggestion: &crate::threads::ThreadSuggestionRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_thread_suggestion")
    }
    #[allow(unused_variables)]
    pub async fn list_thread_suggestions(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Vec<crate::threads::ThreadSuggestionRow>> {
        self.repositories
            .conversations
            .list_thread_suggestions(thread_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_thread_scheduled_task(
        &self,
        task: &crate::threads::ThreadScheduledTaskRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_thread_scheduled_task(task)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_thread_scheduled_tasks(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Vec<crate::threads::ThreadScheduledTaskRow>> {
        self.repositories
            .conversations
            .list_thread_scheduled_tasks(thread_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_thread_agent_message(
        &self,
        message: &crate::threads::ThreadAgentMessageRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_thread_agent_message(message)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_thread_agent_messages(
        &self,
        thread_id: &str,
        to_agent: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::threads::ThreadAgentMessageRow>> {
        self.repositories
            .conversations
            .list_thread_agent_messages(thread_id, to_agent)
            .await
    }
    #[allow(unused_variables)]
    pub async fn set_thread_agent_message_status(
        &self,
        id: &str,
        status: &str,
    ) -> phoenix_core::Result<bool> {
        unavailable("set_thread_agent_message_status")
    }
    #[allow(unused_variables)]
    pub async fn upsert_thread_agent_roster(
        &self,
        thread_id: &str,
        agent_name: &str,
        role: Option<&str>,
        status: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .upsert_thread_agent_roster(thread_id, agent_name, role, status)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_thread_agent_roster(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Vec<crate::threads::ThreadAgentRosterRow>> {
        self.repositories
            .conversations
            .list_thread_agent_roster(thread_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn thread_mode(&self, thread_id: &str) -> phoenix_core::Result<String> {
        self.repositories
            .conversations
            .thread_mode(parse_key(thread_id)?)
            .await
    }
    #[allow(unused_variables)]
    pub async fn set_thread_mode(&self, thread_id: &str, mode: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .set_thread_mode(parse_key(thread_id)?, mode)
            .await
    }
    #[allow(unused_variables)]
    pub async fn thread_session_name(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .conversations
            .thread_session_name(parse_key(thread_id)?)
            .await
    }
    #[allow(unused_variables)]
    pub async fn set_thread_session_name(
        &self,
        thread_id: &str,
        name: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .set_thread_session_name(parse_key(thread_id)?, name)
            .await
    }
    #[allow(unused_variables)]
    pub async fn fork_thread(
        &self,
        source: &str,
        new_id: &str,
        name: Option<&str>,
        at_message_id: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .fork_thread(parse_key(source)?, parse_key(new_id)?, name, at_message_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn begin_tool_invocation(
        &self,
        run_id: phoenix_core::ids::RunId,
        call_id: &str,
        tool: &str,
        args_digest: &str,
        retry_safe: bool,
    ) -> phoenix_core::Result<String> {
        self.repositories
            .tool_ledger
            .begin_tool_invocation(run_id, call_id, tool, args_digest, retry_safe)
            .await
    }
    #[allow(unused_variables)]
    pub async fn finish_tool_invocation(
        &self,
        run_id: phoenix_core::ids::RunId,
        call_id: &str,
        status: crate::tool_ledger::ToolInvocationStatus,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tool_ledger
            .finish_tool_invocation(run_id, call_id, status)
            .await
    }
    #[allow(unused_variables)]
    pub async fn find_indeterminate_invocation(
        &self,
        run_id: phoenix_core::ids::RunId,
        tool: &str,
        args_digest: &str,
    ) -> phoenix_core::Result<Option<crate::tool_ledger::ToolInvocationRow>> {
        self.repositories
            .tool_ledger
            .find_indeterminate_invocation(run_id, tool, args_digest)
            .await
    }
    #[allow(unused_variables)]
    pub async fn latest_invocation_for_digest(
        &self,
        run_id: phoenix_core::ids::RunId,
        tool: &str,
        args_digest: &str,
    ) -> phoenix_core::Result<Option<crate::tool_ledger::ToolInvocationRow>> {
        self.repositories
            .tool_ledger
            .latest_invocation_for_digest(run_id, tool, args_digest)
            .await
    }
    #[allow(unused_variables)]
    pub async fn mark_pending_tool_invocations_indeterminate(&self) -> phoenix_core::Result<usize> {
        self.repositories
            .tool_ledger
            .mark_pending_tool_invocations_indeterminate()
            .await
    }
    #[allow(unused_variables)]
    pub async fn mark_pending_tool_invocations_indeterminate_for_run(
        &self,
        run_id: phoenix_core::ids::RunId,
    ) -> phoenix_core::Result<usize> {
        self.repositories
            .tool_ledger
            .mark_pending_tool_invocations_indeterminate_for_run(run_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_tool_invocations(
        &self,
        run_id: phoenix_core::ids::RunId,
    ) -> phoenix_core::Result<Vec<crate::tool_ledger::ToolInvocationRow>> {
        self.repositories
            .tool_ledger
            .list_tool_invocations(run_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn set_tool_permission(
        &self,
        row: &crate::tool_permissions::ToolPermissionRow,
    ) -> phoenix_core::Result<()> {
        unavailable("set_tool_permission")
    }
    #[allow(unused_variables)]
    pub async fn get_tool_permission(
        &self,
        owner_id: &str,
        capability: &str,
    ) -> phoenix_core::Result<Option<crate::tool_permissions::ToolPermissionRow>> {
        unavailable("get_tool_permission")
    }
    #[allow(unused_variables)]
    pub async fn list_tool_permissions(
        &self,
        owner_id: &str,
    ) -> phoenix_core::Result<Vec<crate::tool_permissions::ToolPermissionRow>> {
        unavailable("list_tool_permissions")
    }
    #[allow(unused_variables)]
    pub async fn remove_tool_permission(
        &self,
        owner_id: &str,
        capability: &str,
    ) -> phoenix_core::Result<bool> {
        unavailable("remove_tool_permission")
    }
    #[allow(unused_variables)]
    pub async fn usage_by_model(
        &self,
        since: Option<chrono::DateTime<chrono::Utc>>,
    ) -> phoenix_core::Result<Vec<crate::usage::ModelUsageRow>> {
        self.repositories
            .usage
            .dashboard(since, 1)
            .await
            .map(|dashboard| dashboard.by_model)
    }
    #[allow(unused_variables)]
    pub async fn usage_by_day(
        &self,
        since: Option<chrono::DateTime<chrono::Utc>>,
    ) -> phoenix_core::Result<Vec<crate::usage::DailyUsageRow>> {
        self.repositories
            .usage
            .dashboard(since, 1)
            .await
            .map(|dashboard| dashboard.by_day)
    }
    #[allow(unused_variables)]
    pub async fn session_usage(
        &self,
        since: Option<chrono::DateTime<chrono::Utc>>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::usage::SessionUsageRow>> {
        self.repositories
            .usage
            .dashboard(since, limit)
            .await
            .map(|dashboard| dashboard.sessions)
    }
    #[allow(unused_variables)]
    pub async fn export_legacy_war_rooms(
        &self,
    ) -> phoenix_core::Result<(
        Vec<crate::war_rooms::WarRoom>,
        Vec<crate::war_rooms::WarContribution>,
    )> {
        unavailable("export_legacy_war_rooms")
    }
    #[allow(unused_variables)]
    pub async fn create_war_room(
        &self,
        question: &str,
        policy: &str,
    ) -> phoenix_core::Result<crate::war_rooms::WarRoom> {
        self.repositories
            .war_rooms
            .create_war_room(question, policy)
            .await
    }
    #[allow(unused_variables)]
    pub async fn get_war_room(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::war_rooms::WarRoom>> {
        self.repositories.war_rooms.get_war_room(id).await
    }
    #[allow(unused_variables)]
    pub async fn list_war_rooms(
        &self,
        state_filter: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::war_rooms::WarRoom>> {
        self.repositories
            .war_rooms
            .list_war_rooms(state_filter, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_war_contributions(
        &self,
        room_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::war_rooms::WarContribution>> {
        self.repositories
            .war_rooms
            .list_war_contributions(room_id, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn add_war_contribution(
        &self,
        room_id: &str,
        author: &str,
        stance: &str,
        body: &str,
    ) -> phoenix_core::Result<(
        crate::war_rooms::WarContribution,
        Option<crate::war_rooms::WarRoom>,
        bool,
    )> {
        self.repositories
            .war_rooms
            .add_war_contribution(room_id, author, stance, body)
            .await
    }
    #[allow(unused_variables)]
    pub async fn close_war_room(
        &self,
        id: &str,
    ) -> phoenix_core::Result<crate::war_rooms::WarRoom> {
        self.repositories.war_rooms.close_war_room(id).await
    }
    #[allow(unused_variables)]
    pub async fn insert_workflow(
        &self,
        workflow: &crate::workflow::WorkflowRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.workflows.insert_workflow(workflow).await
    }
    #[allow(unused_variables)]
    pub async fn get_workflow(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::workflow::WorkflowRow>> {
        self.repositories.workflows.get_workflow(id).await
    }
    #[allow(unused_variables)]
    pub async fn list_workflows(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workflow::WorkflowRow>> {
        self.repositories.workflows.list_workflows(limit).await
    }
    #[allow(unused_variables)]
    pub async fn delete_workflow(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.workflows.delete_workflow(id).await
    }
    #[allow(unused_variables)]
    pub async fn insert_workflow_plan(
        &self,
        plan: &crate::workflow::WorkflowPlanRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.workflows.insert_workflow_plan(plan).await
    }
    #[allow(unused_variables)]
    pub async fn list_workflow_plans(
        &self,
        workflow_id: &str,
    ) -> phoenix_core::Result<Vec<crate::workflow::WorkflowPlanRow>> {
        self.repositories
            .workflows
            .list_workflow_plans(workflow_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn get_workflow_plan(
        &self,
        workflow_id: &str,
        version: i64,
    ) -> phoenix_core::Result<Option<crate::workflow::WorkflowPlanRow>> {
        self.repositories
            .workflows
            .get_workflow_plan(workflow_id, version)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_workflow_run(
        &self,
        run: &crate::workflow::WorkflowRunRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.workflows.insert_workflow_run(run).await
    }
    #[allow(unused_variables)]
    pub async fn get_workflow_run(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::workflow::WorkflowRunRow>> {
        self.repositories.workflows.get_workflow_run(id).await
    }
    #[allow(unused_variables)]
    pub async fn list_workflow_runs(
        &self,
        workflow_id: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workflow::WorkflowRunRow>> {
        self.repositories
            .workflows
            .list_workflow_runs(workflow_id, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn update_workflow_run(
        &self,
        id: &str,
        state: Option<&str>,
        current_node: Option<&str>,
        results: Option<&str>,
        signals: Option<&str>,
        events: Option<&str>,
        drift: Option<&str>,
        error: Option<Option<&str>>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .update_workflow_run(
                id,
                state,
                current_node,
                results,
                signals,
                events,
                drift,
                error,
            )
            .await
    }
    #[allow(unused_variables)]
    pub async fn append_workflow_run_event(
        &self,
        event: &crate::workflow::WorkflowRunEventRow,
    ) -> phoenix_core::Result<i64> {
        self.repositories
            .workflows
            .append_workflow_run_event(event)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_workflow_run_events(
        &self,
        run_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workflow::WorkflowRunEventRow>> {
        self.repositories
            .workflows
            .list_workflow_run_events(run_id, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_workflow_trigger(
        &self,
        trigger: &crate::workflow::WorkflowTriggerRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .workflows
            .insert_workflow_trigger(trigger)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_workflow_triggers(
        &self,
        workflow_id: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::workflow::WorkflowTriggerRow>> {
        self.repositories
            .workflows
            .list_workflow_triggers(workflow_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn get_workflow_trigger(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::workflow::WorkflowTriggerRow>> {
        self.repositories.workflows.get_workflow_trigger(id).await
    }
    #[allow(unused_variables)]
    pub async fn set_workflow_trigger_state(
        &self,
        id: &str,
        state: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .set_workflow_trigger_state(id, state)
            .await
    }
    #[allow(unused_variables)]
    pub async fn mark_workflow_trigger_fired(
        &self,
        id: &str,
        due_at: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .mark_workflow_trigger_fired(id, due_at)
            .await
    }
    #[allow(unused_variables)]
    pub async fn delete_workflow_trigger(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .delete_workflow_trigger(id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_workflow_quarantine(
        &self,
        record: &crate::workflow::WorkflowQuarantineRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .workflows
            .insert_workflow_quarantine(record)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_workflow_quarantine(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workflow::WorkflowQuarantineRow>> {
        self.repositories
            .workflows
            .list_workflow_quarantine(limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn get_workflow_quarantine(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::workflow::WorkflowQuarantineRow>> {
        self.repositories
            .workflows
            .get_workflow_quarantine(id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn resolve_workflow_quarantine(
        &self,
        id: &str,
        state: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .resolve_workflow_quarantine(id, state)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_workflow_worktree(
        &self,
        worktree: &crate::workflow::WorkflowWorktreeRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .workflows
            .insert_workflow_worktree(worktree)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_workflow_worktrees(
        &self,
        run_id: &str,
    ) -> phoenix_core::Result<Vec<crate::workflow::WorkflowWorktreeRow>> {
        self.repositories
            .workflows
            .list_workflow_worktrees(run_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn release_workflow_worktree(
        &self,
        run_id: &str,
        node: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .release_workflow_worktree(run_id, node)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_swarm_tasks(
        &self,
        swarm_id: &str,
    ) -> phoenix_core::Result<Vec<crate::workforce::SwarmTaskRow>> {
        self.repositories.swarms.list_swarm_tasks(swarm_id).await
    }
    #[allow(unused_variables)]
    pub async fn record_swarm_task_checkpoint(
        &self,
        swarm_id: &str,
        task_id: &str,
        actor: &str,
        summary: &str,
        artifacts: &serde_json::Value,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .swarms
            .record_swarm_task_checkpoint(swarm_id, task_id, actor, summary, artifacts)
            .await
    }
    #[allow(unused_variables)]
    pub async fn reassign_swarm_task(
        &self,
        swarm_id: &str,
        task_id: &str,
        bot_id: &str,
        actor: &str,
        reason: &str,
        salvage_exhausted: bool,
    ) -> phoenix_core::Result<crate::workforce::SwarmTaskHandoffRow> {
        self.repositories
            .swarms
            .reassign_swarm_task(swarm_id, task_id, bot_id, actor, reason, salvage_exhausted)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_bot_profile_revisions(
        &self,
        bot_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workforce::BotProfileRevisionRow>> {
        self.repositories
            .bots
            .list_bot_profile_revisions(bot_id, limit)
            .await
    }
    pub async fn list_bot_profile_proposals(
        &self,
        bot_id: &str,
        state: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workforce::BotProfileProposalRow>> {
        self.repositories
            .bots
            .list_bot_profile_proposals(bot_id, state, limit)
            .await
    }
    pub async fn create_bot_profile_proposal(
        &self,
        bot_id: &str,
        base_version: i64,
        proposed_soul: Option<&str>,
        rationale: &str,
        evidence: Option<&str>,
        proposer: &str,
    ) -> phoenix_core::Result<crate::workforce::BotProfileProposalRow> {
        self.repositories
            .bots
            .create_bot_profile_proposal(
                bot_id,
                base_version,
                proposed_soul,
                rationale,
                evidence,
                proposer,
            )
            .await
    }
    pub async fn review_bot_profile_proposal(
        &self,
        bot_id: &str,
        proposal_id: &str,
        approve: bool,
        reviewer: &str,
        review_note: Option<&str>,
    ) -> phoenix_core::Result<crate::workforce::BotProfileProposalRow> {
        self.repositories
            .bots
            .review_bot_profile_proposal(bot_id, proposal_id, approve, reviewer, review_note)
            .await
    }
    pub async fn rollback_bot_profile(
        &self,
        bot_id: &str,
        target_revision: i64,
        actor: &str,
        reason: &str,
    ) -> phoenix_core::Result<(
        crate::workforce::BotRow,
        crate::workforce::BotProfileRevisionRow,
    )> {
        self.repositories
            .bots
            .rollback_bot_profile(bot_id, target_revision, actor, reason)
            .await
    }
    #[allow(unused_variables)]
    pub async fn create_bot(
        &self,
        name: &str,
        display_name: Option<&str>,
        role: &str,
        soul: Option<&str>,
        model: Option<&str>,
        department: Option<&str>,
        capabilities: &[String],
        toolsets: &[String],
        skills: &[String],
        budget: Option<phoenix_core::Budget>,
        max_concurrency: u32,
        metadata: Option<&serde_json::Value>,
        actor: &str,
    ) -> phoenix_core::Result<crate::workforce::BotRow> {
        self.repositories
            .bots
            .create_bot(
                name,
                display_name,
                role,
                soul,
                model,
                department,
                capabilities,
                toolsets,
                skills,
                budget,
                max_concurrency,
                metadata,
                actor,
            )
            .await
    }
    #[allow(unused_variables)]
    pub async fn get_bot(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::workforce::BotRow>> {
        self.repositories.bots.get_bot(id).await
    }
    #[allow(unused_variables)]
    pub async fn insert_bot(&self, bot: &crate::workforce::BotRow) -> phoenix_core::Result<()> {
        unavailable("insert_bot")
    }
    #[allow(unused_variables)]
    pub async fn get_bot_by_name(
        &self,
        name: &str,
    ) -> phoenix_core::Result<Option<crate::workforce::BotRow>> {
        self.repositories.bots.get_bot_by_name(name).await
    }
    #[allow(unused_variables)]
    pub async fn list_bots(
        &self,
        state: Option<&str>,
        department: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workforce::BotRow>> {
        self.repositories
            .bots
            .list_bots(state, department, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn patch_bot(
        &self,
        id: &str,
        patch: crate::workforce::BotPatch,
        actor: &str,
    ) -> phoenix_core::Result<crate::workforce::BotRow> {
        self.repositories.bots.patch_bot(id, patch, actor).await
    }
    #[allow(unused_variables)]
    pub async fn transition_bot_state(
        &self,
        id: &str,
        next: phoenix_core::BotState,
        actor: &str,
        reason: Option<&str>,
    ) -> phoenix_core::Result<crate::workforce::BotRow> {
        unavailable("transition_bot_state")
    }
    #[allow(unused_variables)]
    pub async fn wake_bot(
        &self,
        id: &str,
        actor: &str,
    ) -> phoenix_core::Result<crate::workforce::BotRow> {
        self.repositories.bots.wake_bot(id, actor).await
    }
    #[allow(unused_variables)]
    pub async fn pause_bot(
        &self,
        id: &str,
        reason: &str,
        actor: &str,
    ) -> phoenix_core::Result<crate::workforce::BotRow> {
        self.repositories.bots.pause_bot(id, reason, actor).await
    }
    #[allow(unused_variables)]
    pub async fn resume_bot(
        &self,
        id: &str,
        actor: &str,
    ) -> phoenix_core::Result<crate::workforce::BotRow> {
        self.repositories.bots.resume_bot(id, actor).await
    }
    #[allow(unused_variables)]
    pub async fn heartbeat_bot(
        &self,
        id: &str,
        task_id: Option<&str>,
        details: Option<&str>,
    ) -> phoenix_core::Result<crate::workforce::BotRow> {
        self.repositories
            .bots
            .heartbeat_bot(id, task_id, details)
            .await
    }
    #[allow(unused_variables)]
    pub async fn bot_events(
        &self,
        id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workforce::WorkforceEventRow>> {
        self.repositories.bots.bot_events(id, limit).await
    }
    #[allow(unused_variables)]
    pub async fn get_kill_switch(&self) -> phoenix_core::Result<crate::workforce::KillSwitchRow> {
        self.repositories.bots.get_kill_switch().await
    }
    #[allow(unused_variables)]
    pub async fn kill_switch_active(&self) -> phoenix_core::Result<bool> {
        self.repositories
            .bots
            .get_kill_switch()
            .await
            .map(|state| state.active)
    }
    #[allow(unused_variables)]
    pub async fn set_kill_switch(
        &self,
        active: bool,
        reason: Option<&str>,
        actor: &str,
    ) -> phoenix_core::Result<crate::workforce::KillSwitchRow> {
        self.repositories
            .bots
            .set_kill_switch(active, reason, actor)
            .await
    }
    #[allow(unused_variables)]
    pub async fn bot_usage_totals(
        &self,
        id: &str,
    ) -> phoenix_core::Result<crate::workforce::BotUsageTotals> {
        self.repositories.bots.bot_usage_totals(id).await
    }
    #[allow(unused_variables)]
    pub async fn create_swarm(
        &self,
        goal_id: phoenix_core::GoalId,
        name: Option<&str>,
        max_concurrency: u32,
        budget: Option<crate::workforce::SwarmBudget>,
        plan_summary: Option<&str>,
        members: &[(String, Option<String>)],
        actor: &str,
    ) -> phoenix_core::Result<crate::workforce::SwarmRow> {
        self.repositories
            .swarms
            .create_swarm(
                goal_id,
                crate::SwarmStrategy::default(),
                name,
                max_concurrency,
                budget,
                plan_summary,
                members,
                actor,
            )
            .await
    }
    #[allow(unused_variables)]
    pub async fn create_swarm_with_strategy(
        &self,
        goal_id: phoenix_core::GoalId,
        strategy: crate::workforce::SwarmStrategy,
        name: Option<&str>,
        max_concurrency: u32,
        budget: Option<crate::workforce::SwarmBudget>,
        plan_summary: Option<&str>,
        members: &[(String, Option<String>)],
        actor: &str,
    ) -> phoenix_core::Result<crate::workforce::SwarmRow> {
        self.repositories
            .swarms
            .create_swarm(
                goal_id,
                strategy,
                name,
                max_concurrency,
                budget,
                plan_summary,
                members,
                actor,
            )
            .await
    }
    #[allow(unused_variables)]
    pub async fn get_swarm(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::workforce::SwarmRow>> {
        self.repositories.swarms.get_swarm(id).await
    }
    #[allow(unused_variables)]
    pub async fn insert_swarm(
        &self,
        swarm: &crate::workforce::SwarmRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_swarm")
    }
    #[allow(unused_variables)]
    pub async fn task_swarm_budget(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Option<crate::workforce::SwarmBudgetState>> {
        self.repositories.tasks.task_swarm_budget(task_id).await
    }
    #[allow(unused_variables)]
    pub async fn list_swarms(
        &self,
        goal_id: Option<phoenix_core::GoalId>,
        state: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workforce::SwarmRow>> {
        self.repositories
            .swarms
            .list_swarms(goal_id, state, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_swarm_plan_revisions(
        &self,
        swarm_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workforce::SwarmPlanRevisionRow>> {
        self.repositories
            .swarms
            .list_swarm_plan_revisions(swarm_id, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn propose_swarm_plan(
        &self,
        swarm_id: &str,
        base_version: i64,
        plan_json: &str,
        rationale: &str,
        proposer: &str,
    ) -> phoenix_core::Result<crate::workforce::SwarmPlanRevisionRow> {
        self.repositories
            .swarms
            .propose_swarm_plan(swarm_id, base_version, plan_json, rationale, proposer)
            .await
    }
    #[allow(unused_variables)]
    pub async fn review_swarm_plan(
        &self,
        swarm_id: &str,
        revision_id: &str,
        approve: bool,
        reviewer: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<crate::workforce::SwarmPlanRevisionRow> {
        self.repositories
            .swarms
            .review_swarm_plan(swarm_id, revision_id, approve, reviewer, note)
            .await
    }
    #[allow(unused_variables)]
    pub async fn approve_swarm_plan_with_tasks(
        &self,
        swarm_id: &str,
        revision_id: &str,
        reviewer: &str,
        note: Option<&str>,
        goal_id: phoenix_core::GoalId,
        plan_json: String,
        tasks: Vec<crate::TaskRow>,
        dependencies: Vec<(phoenix_core::TaskId, Vec<phoenix_core::TaskId>)>,
    ) -> phoenix_core::Result<crate::workforce::SwarmPlanRevisionRow> {
        let swarm = self
            .repositories
            .swarms
            .get_swarm(swarm_id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "swarm",
                id: swarm_id.into(),
            })?;
        if swarm.goal_id != goal_id.to_string() {
            return Err(PhoenixError::Invalid(
                "swarm plan must address the swarm's own goal".into(),
            ));
        }
        self.repositories
            .swarms
            .approve_swarm_plan_with_tasks(
                swarm_id,
                revision_id,
                reviewer,
                note,
                plan_json,
                tasks,
                dependencies,
            )
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_swarm_members(
        &self,
        swarm_id: &str,
    ) -> phoenix_core::Result<Vec<crate::workforce::SwarmMemberRow>> {
        self.repositories.swarms.list_swarm_members(swarm_id).await
    }
    #[allow(unused_variables)]
    pub async fn add_swarm_member(
        &self,
        swarm_id: &str,
        bot_id: &str,
        role: Option<&str>,
        actor: &str,
    ) -> phoenix_core::Result<crate::workforce::SwarmMemberRow> {
        self.repositories
            .swarms
            .add_swarm_member(swarm_id, bot_id, role, actor)
            .await
    }
    #[allow(unused_variables)]
    pub async fn remove_swarm_member(
        &self,
        swarm_id: &str,
        bot_id: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .swarms
            .remove_swarm_member(swarm_id, bot_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn start_swarm(
        &self,
        swarm_id: &str,
        actor: &str,
    ) -> phoenix_core::Result<(crate::workforce::SwarmRow, usize)> {
        self.repositories.swarms.start_swarm(swarm_id, actor).await
    }
    #[allow(unused_variables)]
    pub async fn transition_swarm_state(
        &self,
        swarm_id: &str,
        next: phoenix_core::SwarmState,
        actor: &str,
        reason: Option<&str>,
    ) -> phoenix_core::Result<crate::workforce::SwarmRow> {
        self.repositories
            .swarms
            .transition_swarm_state(swarm_id, next, actor, reason)
            .await
    }
    #[allow(unused_variables)]
    pub async fn settle_swarms_for_goal(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<(String, phoenix_core::SwarmState)>> {
        self.repositories
            .swarms
            .settle_swarms_for_goal(goal_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn swarm_events(
        &self,
        swarm_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workforce::WorkforceEventRow>> {
        self.repositories.swarms.swarm_events(swarm_id, limit).await
    }
    #[allow(unused_variables)]
    pub async fn send_agent_message(
        &self,
        swarm_id: Option<&str>,
        topic: Option<&str>,
        from_bot: &str,
        to_bot: Option<&str>,
        kind: Option<&str>,
        content: &str,
        payload: Option<&serde_json::Value>,
        correlation_id: Option<&str>,
    ) -> phoenix_core::Result<crate::workforce::AgentMessageRow> {
        self.repositories
            .agent_messages
            .send_agent_message(
                swarm_id,
                topic,
                from_bot,
                to_bot,
                kind,
                content,
                payload,
                correlation_id,
            )
            .await
    }
    #[allow(unused_variables)]
    pub async fn list_agent_messages(
        &self,
        swarm_id: Option<&str>,
        to_bot: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workforce::AgentMessageRow>> {
        self.repositories
            .agent_messages
            .list_agent_messages(swarm_id, to_bot, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn bot_inbox(
        &self,
        bot_id: &str,
        unread_only: bool,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workforce::AgentMessageRow>> {
        self.repositories
            .agent_messages
            .bot_inbox(bot_id, unread_only, limit)
            .await
    }
    #[allow(unused_variables)]
    pub async fn bot_inbox_unread_count(&self, bot_id: &str) -> phoenix_core::Result<i64> {
        let count = self
            .repositories
            .bots
            .bot_inbox_unread_count(bot_id)
            .await?;
        i64::try_from(count).map_err(|_| PhoenixError::Storage("bot inbox count overflowed".into()))
    }
    #[allow(unused_variables)]
    pub async fn mark_agent_message_read(
        &self,
        message_id: &str,
        bot_id: &str,
    ) -> phoenix_core::Result<crate::workforce::AgentMessageRow> {
        self.repositories
            .agent_messages
            .mark_agent_message_read(message_id, bot_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn ack_agent_message(
        &self,
        message_id: &str,
        bot_id: &str,
    ) -> phoenix_core::Result<crate::workforce::AgentMessageRow> {
        self.repositories
            .agent_messages
            .ack_agent_message(message_id, bot_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn task_assigned_bot(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Option<String>> {
        self.repositories.tasks.task_assigned_bot(task_id).await
    }
    #[allow(unused_variables)]
    pub async fn goal_task_assignments(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<(String, Option<String>)>> {
        unavailable("goal_task_assignments")
    }
    #[allow(unused_variables)]
    pub async fn task_dispatch_blockers(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Vec<String>> {
        self.repositories
            .tasks
            .task_dispatch_blockers(task_id)
            .await
    }
    #[allow(unused_variables)]
    pub async fn set_run_agent(
        &self,
        run_id: phoenix_core::RunId,
        agent_id: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories.runs.set_run_agent(run_id, agent_id).await
    }
    #[allow(unused_variables)]
    pub async fn insert_bot_routine(
        &self,
        row: &crate::workforce_surface::BotRoutineRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.bot_config.insert_routine(row).await
    }
    #[allow(unused_variables)]
    pub async fn list_bot_routines(
        &self,
        bot_name: &str,
    ) -> phoenix_core::Result<Vec<crate::workforce_surface::BotRoutineRow>> {
        self.repositories.bot_config.list_routines(bot_name).await
    }
    #[allow(unused_variables)]
    pub async fn delete_bot_routine(
        &self,
        bot_name: &str,
        name: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .bot_config
            .delete_routine(bot_name, name)
            .await
    }
    #[allow(unused_variables)]
    pub async fn set_bot_model_config(
        &self,
        row: &crate::workforce_surface::BotModelConfigRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.bot_config.set_model_config(row).await
    }
    #[allow(unused_variables)]
    pub async fn get_bot_model_config(
        &self,
        bot_name: &str,
    ) -> phoenix_core::Result<Option<crate::workforce_surface::BotModelConfigRow>> {
        self.repositories
            .bot_config
            .get_model_config(bot_name)
            .await
    }
    #[allow(unused_variables)]
    pub async fn delete_bot_model_config(&self, bot_name: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .bot_config
            .delete_model_config(bot_name)
            .await
    }
    #[allow(unused_variables)]
    pub async fn insert_swarm_incident(
        &self,
        row: &crate::workforce_surface::SwarmIncidentRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_swarm_incident")
    }
    #[allow(unused_variables)]
    pub async fn list_swarm_incidents(
        &self,
        swarm_id: &str,
    ) -> phoenix_core::Result<Vec<crate::workforce_surface::SwarmIncidentRow>> {
        unavailable("list_swarm_incidents")
    }
    #[allow(unused_variables)]
    pub async fn upsert_managed_subagent(
        &self,
        row: &crate::workforce_surface::ManagedSubagentRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.managed_subagents.upsert(row).await
    }
    #[allow(unused_variables)]
    pub async fn get_managed_subagent(
        &self,
        name: &str,
    ) -> phoenix_core::Result<Option<crate::workforce_surface::ManagedSubagentRow>> {
        self.repositories.managed_subagents.get(name).await
    }
    #[allow(unused_variables)]
    pub async fn list_managed_subagents(
        &self,
    ) -> phoenix_core::Result<Vec<crate::workforce_surface::ManagedSubagentRow>> {
        self.repositories.managed_subagents.list().await
    }
    #[allow(unused_variables)]
    pub async fn set_managed_subagent_state(
        &self,
        name: &str,
        state: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .managed_subagents
            .set_state(name, state)
            .await
    }
    #[allow(unused_variables)]
    pub async fn set_managed_subagent_checkpoint(
        &self,
        name: &str,
        checkpoint: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .managed_subagents
            .set_checkpoint(name, checkpoint)
            .await
    }
    #[allow(unused_variables)]
    pub async fn set_managed_subagent_result(
        &self,
        name: &str,
        result: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .managed_subagents
            .set_result(name, result)
            .await
    }
}

#[async_trait::async_trait]
impl crate::AgentMessageRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn crate::AgentMessageRepository> {
        self.repositories.agent_messages.scoped_to(owner_id)
    }
    async fn send_agent_message(
        &self,
        swarm_id: Option<&str>,
        topic: Option<&str>,
        from_bot: &str,
        to_bot: Option<&str>,
        kind: Option<&str>,
        content: &str,
        payload: Option<&serde_json::Value>,
        correlation_id: Option<&str>,
    ) -> phoenix_core::Result<crate::AgentMessageRow> {
        self.repositories
            .agent_messages
            .send_agent_message(
                swarm_id,
                topic,
                from_bot,
                to_bot,
                kind,
                content,
                payload,
                correlation_id,
            )
            .await
    }
    async fn list_agent_messages(
        &self,
        swarm_id: Option<&str>,
        to_bot: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::AgentMessageRow>> {
        self.repositories
            .agent_messages
            .list_agent_messages(swarm_id, to_bot, limit)
            .await
    }
    async fn bot_inbox(
        &self,
        bot_id: &str,
        unread_only: bool,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::AgentMessageRow>> {
        self.repositories
            .agent_messages
            .bot_inbox(bot_id, unread_only, limit)
            .await
    }
    async fn mark_agent_message_read(
        &self,
        message_id: &str,
        bot_id: &str,
    ) -> phoenix_core::Result<crate::AgentMessageRow> {
        self.repositories
            .agent_messages
            .mark_agent_message_read(message_id, bot_id)
            .await
    }
    async fn ack_agent_message(
        &self,
        message_id: &str,
        bot_id: &str,
    ) -> phoenix_core::Result<crate::AgentMessageRow> {
        self.repositories
            .agent_messages
            .ack_agent_message(message_id, bot_id)
            .await
    }
    async fn insert_owner_message(
        &self,
        message: &crate::AgentMessageRow,
    ) -> phoenix_core::Result<crate::AgentMessageRow> {
        self.repositories
            .agent_messages
            .insert_owner_message(message)
            .await
    }
    async fn list_owner_messages(
        &self,
        group_id: Option<&str>,
        participant: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::AgentMessageRow>> {
        self.repositories
            .agent_messages
            .list_owner_messages(group_id, participant, limit)
            .await
    }
    async fn get_owner_message(
        &self,
        message_id: &str,
    ) -> phoenix_core::Result<Option<crate::AgentMessageRow>> {
        self.repositories
            .agent_messages
            .get_owner_message(message_id)
            .await
    }
    async fn replace_owner_message(
        &self,
        message: &crate::AgentMessageRow,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .agent_messages
            .replace_owner_message(message)
            .await
    }
    async fn delete_owner_message(&self, message_id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .agent_messages
            .delete_owner_message(message_id)
            .await
    }
}

#[async_trait::async_trait]
impl crate::ApprovalRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn ApprovalRepository> {
        self.repositories.approvals.scoped_to(owner_id)
    }
    async fn create_approval(&self, approval: &crate::ApprovalRow) -> phoenix_core::Result<()> {
        self.repositories.approvals.create_approval(approval).await
    }
    async fn get_approval(&self, id: &str) -> phoenix_core::Result<Option<crate::ApprovalRow>> {
        self.repositories.approvals.get_approval(id).await
    }
    async fn get_approval_for_call(
        &self,
        run_id: &str,
        call_id: &str,
    ) -> phoenix_core::Result<Option<crate::ApprovalRow>> {
        self.repositories
            .approvals
            .get_approval_for_call(run_id, call_id)
            .await
    }
    async fn list_pending_approvals(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::ApprovalRow>> {
        self.repositories
            .approvals
            .list_pending_approvals(limit)
            .await
    }

    async fn list_resumable_approvals(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::ApprovalRow>> {
        self.repositories
            .approvals
            .list_resumable_approvals(limit)
            .await
    }
    async fn decide_tool_approval(
        &self,
        approval_id: &str,
        allow: bool,
        actor: &str,
        note: Option<&str>,
        scope: Option<&str>,
    ) -> phoenix_core::Result<crate::ApprovalRow> {
        self.repositories
            .approvals
            .decide_tool_approval(approval_id, allow, actor, note, scope)
            .await
    }
    async fn consume_tool_approval(
        &self,
        approval_id: &str,
    ) -> phoenix_core::Result<crate::ApprovalRow> {
        self.repositories
            .approvals
            .consume_tool_approval(approval_id)
            .await
    }
    async fn expire_tool_approval(&self, approval_id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .approvals
            .expire_tool_approval(approval_id)
            .await
    }
    async fn revoke_tool_approval(
        &self,
        approval_id: &str,
        reason: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .approvals
            .revoke_tool_approval(approval_id, reason)
            .await
    }
    async fn create_tool_approval(
        &self,
        approval: &crate::ApprovalRow,
        checkpoint_json: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .approvals
            .create_tool_approval(approval, checkpoint_json)
            .await
    }
}

#[async_trait::async_trait]
impl crate::ArtifactRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn ArtifactRepository> {
        self.repositories.artifacts.scoped_to(owner_id)
    }
    async fn record_artifact_lineage(
        &self,
        thread_id: Option<phoenix_core::ThreadId>,
        run_id: Option<phoenix_core::RunId>,
        path: &str,
        kind: &str,
        content: &[u8],
        tool: Option<&str>,
    ) -> phoenix_core::Result<crate::artifacts::ArtifactLineage> {
        self.repositories
            .artifacts
            .record_artifact_lineage(thread_id, run_id, path, kind, content, tool)
            .await
    }
    async fn latest_artifact_digest(&self, path: &str) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .artifacts
            .latest_artifact_digest(path)
            .await
    }
    async fn contains_artifact_digest(
        &self,
        path: &str,
        digest: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .artifacts
            .contains_artifact_digest(path, digest)
            .await
    }
    async fn list_artifact_lineage(
        &self,
        path: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::artifacts::ArtifactLineage>> {
        self.repositories
            .artifacts
            .list_artifact_lineage(path, limit)
            .await
    }
    async fn list_run_artifacts(
        &self,
        run_id: phoenix_core::RunId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::artifacts::ArtifactLineage>> {
        self.repositories
            .artifacts
            .list_run_artifacts(run_id, limit)
            .await
    }
}

#[async_trait::async_trait]
impl crate::AssessmentRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn AssessmentRepository> {
        self.repositories.assessments.scoped_to(owner_id)
    }
    async fn upsert_assessment(
        &self,
        goal_id: &str,
        metric: &str,
        direction: &str,
        baseline: f64,
        target: f64,
        stop_rule: &str,
    ) -> phoenix_core::Result<crate::assessment::Assessment> {
        self.repositories
            .assessments
            .upsert_assessment(goal_id, metric, direction, baseline, target, stop_rule)
            .await
    }
    async fn get_assessment(
        &self,
        goal_id: &str,
    ) -> phoenix_core::Result<Option<crate::assessment::Assessment>> {
        self.repositories.assessments.get_assessment(goal_id).await
    }
    async fn record_iteration(
        &self,
        goal_id: &str,
        baseline: f64,
        target: f64,
        evidence: &str,
        action: &str,
        measured: f64,
    ) -> phoenix_core::Result<crate::assessment::AssessmentIteration> {
        self.repositories
            .assessments
            .record_iteration(goal_id, baseline, target, evidence, action, measured)
            .await
    }
    async fn mark_converged(
        &self,
        goal_id: &str,
        reason: Option<&str>,
    ) -> phoenix_core::Result<crate::assessment::Assessment> {
        self.repositories
            .assessments
            .mark_converged(goal_id, reason)
            .await
    }
    async fn list_iterations(
        &self,
        goal_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::assessment::AssessmentIteration>> {
        self.repositories
            .assessments
            .list_iterations(goal_id, limit)
            .await
    }
    async fn recover_state(
        &self,
        goal_id: &str,
    ) -> phoenix_core::Result<Option<crate::assessment::Assessment>> {
        self.repositories.assessments.recover_state(goal_id).await
    }
}

#[async_trait::async_trait]
impl crate::AssistantRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn AssistantRepository> {
        self.repositories.assistants.scoped_to(owner_id)
    }
    async fn create_assistant(
        &self,
        model: Option<&str>,
        name: Option<&str>,
        instructions: Option<&str>,
    ) -> phoenix_core::Result<crate::assistants::AssistantCompatRow> {
        self.repositories
            .assistants
            .create_assistant(model, name, instructions)
            .await
    }
    async fn list_assistants(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::assistants::AssistantCompatRow>> {
        self.repositories.assistants.list_assistants(limit).await
    }
    async fn get_assistant(
        &self,
        compat_id: &str,
    ) -> phoenix_core::Result<Option<crate::assistants::AssistantCompatRow>> {
        self.repositories.assistants.get_assistant(compat_id).await
    }
    async fn delete_assistant(&self, compat_id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .assistants
            .delete_assistant(compat_id)
            .await
    }
    async fn open_compat_thread(
        &self,
        assistant_id: Option<&str>,
    ) -> phoenix_core::Result<crate::assistants::CompatThreadRow> {
        self.repositories
            .assistants
            .open_compat_thread(assistant_id)
            .await
    }
    async fn get_compat_thread(
        &self,
        compat_id: &str,
    ) -> phoenix_core::Result<Option<crate::assistants::CompatThreadRow>> {
        self.repositories
            .assistants
            .get_compat_thread(compat_id)
            .await
    }
    async fn list_compat_threads(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::assistants::CompatThreadRow>> {
        self.repositories
            .assistants
            .list_compat_threads(limit)
            .await
    }
    async fn add_compat_message(
        &self,
        thread_id: &str,
        role: &str,
        text: &str,
    ) -> phoenix_core::Result<(String, String)> {
        self.repositories
            .assistants
            .add_compat_message(thread_id, role, text)
            .await
    }
    async fn list_compat_messages(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<(String, String, String, String)>> {
        self.repositories
            .assistants
            .list_compat_messages(thread_id, limit)
            .await
    }
    async fn open_compat_run(
        &self,
        thread_id: &str,
        assistant_id: Option<&str>,
        input: &str,
    ) -> phoenix_core::Result<crate::assistants::CompatRunRow> {
        self.repositories
            .assistants
            .open_compat_run(thread_id, assistant_id, input)
            .await
    }
    async fn list_compat_runs(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::assistants::CompatRunRow>> {
        self.repositories
            .assistants
            .list_compat_runs(thread_id, limit)
            .await
    }
    async fn compat_run_state(
        &self,
        compat_id: &str,
    ) -> phoenix_core::Result<Option<(crate::assistants::CompatRunRow, String)>> {
        self.repositories
            .assistants
            .compat_run_state(compat_id)
            .await
    }
}

#[async_trait::async_trait]
impl crate::AuditReadRepository for Store {
    async fn append(
        &self,
        owner_id: &str,
        event: &phoenix_core::AuditEvent,
    ) -> phoenix_core::Result<i64> {
        self.repositories.audit.append(owner_id, event).await
    }
    async fn list_after(
        &self,
        after: i64,
        limit: usize,
        kind: Option<phoenix_core::AuditKind>,
    ) -> phoenix_core::Result<Vec<crate::AuditRow>> {
        self.repositories.audit.list_after(after, limit, kind).await
    }
    async fn list_recent(&self, limit: usize) -> phoenix_core::Result<Vec<crate::AuditRow>> {
        self.repositories.audit.list_recent(limit).await
    }
    async fn latest_cursor(&self) -> phoenix_core::Result<i64> {
        self.repositories.audit.latest_cursor().await
    }
    async fn get(&self, id: &str) -> phoenix_core::Result<Option<crate::AuditRow>> {
        self.repositories.audit.get(id).await
    }
}

#[async_trait::async_trait]
impl crate::AutomationRepository for Store {
    async fn insert_automation(
        &self,
        job: &crate::automations::AutomationRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.automations.insert_automation(job).await
    }
    async fn get_automation(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::automations::AutomationRow>> {
        self.repositories.automations.get_automation(id).await
    }
    async fn list_automations(
        &self,
        owner: Option<&str>,
        include_disabled: bool,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::automations::AutomationRow>> {
        self.repositories
            .automations
            .list_automations(owner, include_disabled, limit)
            .await
    }
    async fn update_automation(
        &self,
        job: &crate::automations::AutomationRow,
    ) -> phoenix_core::Result<bool> {
        self.repositories.automations.update_automation(job).await
    }
    async fn delete_automation(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.automations.delete_automation(id).await
    }
    async fn claim_due_automations(
        &self,
        now: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::automations::AutomationRow>> {
        self.repositories
            .automations
            .claim_due_automations(now, limit)
            .await
    }
    async fn insert_automation_run(
        &self,
        run: &crate::automations::AutomationRunRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .automations
            .insert_automation_run(run)
            .await
    }
    async fn update_automation_run(
        &self,
        run: &crate::automations::AutomationRunRow,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .automations
            .update_automation_run(run)
            .await
    }
    async fn list_automation_runs(
        &self,
        job_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::automations::AutomationRunRow>> {
        self.repositories
            .automations
            .list_automation_runs(job_id, limit)
            .await
    }
    async fn list_automation_runs_recent(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::automations::AutomationRunRow>> {
        self.repositories
            .automations
            .list_automation_runs_recent(limit)
            .await
    }
    async fn take_automation_receipt(
        &self,
        job_id: &str,
        occurrence_at: &str,
    ) -> phoenix_core::Result<crate::automations::AutomationReceiptRow> {
        self.repositories
            .automations
            .take_automation_receipt(job_id, occurrence_at)
            .await
    }
    async fn complete_automation_receipt(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .automations
            .complete_automation_receipt(id)
            .await
    }
    async fn get_automation_receipt(
        &self,
        job_id: &str,
        occurrence_at: &str,
    ) -> phoenix_core::Result<Option<crate::automations::AutomationReceiptRow>> {
        self.repositories
            .automations
            .get_automation_receipt(job_id, occurrence_at)
            .await
    }
}

#[async_trait::async_trait]
impl crate::BotConfigRepository for Store {
    async fn mark_routine_run(&self, bot_name: &str, name: &str, ran_at: &str) -> phoenix_core::Result<()> {
        self.repositories
            .bot_config
            .mark_routine_run(bot_name, name, ran_at)
            .await
    }
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn crate::BotConfigRepository> {
        self.repositories.bot_config.scoped_to(owner_id)
    }
    async fn get_model_config(
        &self,
        bot_name: &str,
    ) -> phoenix_core::Result<Option<crate::BotModelConfigRow>> {
        self.repositories
            .bot_config
            .get_model_config(bot_name)
            .await
    }
    async fn set_model_config(&self, row: &crate::BotModelConfigRow) -> phoenix_core::Result<()> {
        self.repositories.bot_config.set_model_config(row).await
    }
    async fn delete_model_config(&self, bot_name: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .bot_config
            .delete_model_config(bot_name)
            .await
    }
    async fn insert_routine(&self, row: &crate::BotRoutineRow) -> phoenix_core::Result<()> {
        self.repositories.bot_config.insert_routine(row).await
    }
    async fn list_routines(
        &self,
        bot_name: &str,
    ) -> phoenix_core::Result<Vec<crate::BotRoutineRow>> {
        self.repositories.bot_config.list_routines(bot_name).await
    }
    async fn delete_routine(&self, bot_name: &str, name: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .bot_config
            .delete_routine(bot_name, name)
            .await
    }
}

#[async_trait::async_trait]
impl crate::BotRepository for Store {
    async fn create_bot_profile_proposal(
        &self,
        bot_id: &str,
        base_version: i64,
        proposed_soul: Option<&str>,
        rationale: &str,
        evidence: Option<&str>,
        proposer: &str,
    ) -> phoenix_core::Result<crate::BotProfileProposalRow> {
        self.repositories
            .bots
            .create_bot_profile_proposal(bot_id, base_version, proposed_soul, rationale, evidence, proposer)
            .await
    }
    async fn list_bot_profile_proposals(
        &self,
        bot_id: &str,
        state: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::BotProfileProposalRow>> {
        self.repositories
            .bots
            .list_bot_profile_proposals(bot_id, state, limit)
            .await
    }
    async fn review_bot_profile_proposal(
        &self,
        bot_id: &str,
        proposal_id: &str,
        approve: bool,
        reviewer: &str,
        review_note: Option<&str>,
    ) -> phoenix_core::Result<crate::BotProfileProposalRow> {
        self.repositories
            .bots
            .review_bot_profile_proposal(bot_id, proposal_id, approve, reviewer, review_note)
            .await
    }
    async fn rollback_bot_profile(
        &self,
        bot_id: &str,
        target_revision: i64,
        actor: &str,
        reason: &str,
    ) -> phoenix_core::Result<(crate::BotRow, crate::BotProfileRevisionRow)> {
        self.repositories
            .bots
            .rollback_bot_profile(bot_id, target_revision, actor, reason)
            .await
    }
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn BotRepository> {
        self.repositories.bots.scoped_to(owner_id)
    }
    async fn create_bot(
        &self,
        name: &str,
        display_name: Option<&str>,
        role: &str,
        soul: Option<&str>,
        model: Option<&str>,
        department: Option<&str>,
        capabilities: &[String],
        toolsets: &[String],
        skills: &[String],
        budget: Option<phoenix_core::Budget>,
        max_concurrency: u32,
        metadata: Option<&serde_json::Value>,
        actor: &str,
    ) -> phoenix_core::Result<crate::BotRow> {
        self.repositories
            .bots
            .create_bot(
                name,
                display_name,
                role,
                soul,
                model,
                department,
                capabilities,
                toolsets,
                skills,
                budget,
                max_concurrency,
                metadata,
                actor,
            )
            .await
    }
    async fn get_bot(&self, id: &str) -> phoenix_core::Result<Option<crate::BotRow>> {
        self.repositories.bots.get_bot(id).await
    }
    async fn get_bot_by_name(&self, name: &str) -> phoenix_core::Result<Option<crate::BotRow>> {
        self.repositories.bots.get_bot_by_name(name).await
    }
    async fn list_bots(
        &self,
        state: Option<&str>,
        department: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::BotRow>> {
        self.repositories
            .bots
            .list_bots(state, department, limit)
            .await
    }
    async fn patch_bot(
        &self,
        id: &str,
        patch: crate::BotPatch,
        actor: &str,
    ) -> phoenix_core::Result<crate::BotRow> {
        self.repositories.bots.patch_bot(id, patch, actor).await
    }
    async fn heartbeat_bot(
        &self,
        id: &str,
        task_id: Option<&str>,
        details: Option<&str>,
    ) -> phoenix_core::Result<crate::BotRow> {
        self.repositories
            .bots
            .heartbeat_bot(id, task_id, details)
            .await
    }
    async fn pause_bot(
        &self,
        id: &str,
        reason: &str,
        actor: &str,
    ) -> phoenix_core::Result<crate::BotRow> {
        self.repositories.bots.pause_bot(id, reason, actor).await
    }
    async fn resume_bot(&self, id: &str, actor: &str) -> phoenix_core::Result<crate::BotRow> {
        self.repositories.bots.resume_bot(id, actor).await
    }
    async fn wake_bot(&self, id: &str, actor: &str) -> phoenix_core::Result<crate::BotRow> {
        self.repositories.bots.wake_bot(id, actor).await
    }
    async fn archive_bot(
        &self,
        id: &str,
        reason: &str,
        actor: &str,
    ) -> phoenix_core::Result<crate::BotRow> {
        self.repositories.bots.archive_bot(id, reason, actor).await
    }
    async fn delete_bot(&self, id: &str, actor: &str) -> phoenix_core::Result<bool> {
        self.repositories.bots.delete_bot(id, actor).await
    }
    async fn list_bot_profile_revisions(
        &self,
        bot_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::BotProfileRevisionRow>> {
        self.repositories
            .bots
            .list_bot_profile_revisions(bot_id, limit)
            .await
    }
    async fn bot_usage_totals(&self, bot_id: &str) -> phoenix_core::Result<crate::BotUsageTotals> {
        self.repositories.bots.bot_usage_totals(bot_id).await
    }
    async fn bot_inbox_unread_count(&self, bot_id: &str) -> phoenix_core::Result<u64> {
        self.repositories.bots.bot_inbox_unread_count(bot_id).await
    }
    async fn bot_events(
        &self,
        bot_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::WorkforceEventRow>> {
        self.repositories.bots.bot_events(bot_id, limit).await
    }
    async fn get_kill_switch(&self) -> phoenix_core::Result<crate::KillSwitchRow> {
        self.repositories.bots.get_kill_switch().await
    }
    async fn set_kill_switch(
        &self,
        active: bool,
        reason: Option<&str>,
        actor: &str,
    ) -> phoenix_core::Result<crate::KillSwitchRow> {
        self.repositories
            .bots
            .set_kill_switch(active, reason, actor)
            .await
    }
}

#[async_trait::async_trait]
impl crate::CapabilityLedger for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn CapabilityLedger> {
        self.repositories.capability_ledger.scoped_to(owner_id)
    }
    async fn put(
        &self,
        collection: &str,
        record_id: &str,
        state: &str,
        body: serde_json::Value,
        expected_version: Option<u64>,
    ) -> phoenix_core::Result<crate::capability_ledger::LedgerRecord> {
        self.repositories
            .capability_ledger
            .put(collection, record_id, state, body, expected_version)
            .await
    }
    async fn put_and_append_event(
        &self,
        collection: &str,
        record_id: &str,
        state: &str,
        body: serde_json::Value,
        expected_version: Option<u64>,
        event_kind: &str,
        event_body: serde_json::Value,
    ) -> phoenix_core::Result<(
        crate::capability_ledger::LedgerRecord,
        crate::capability_ledger::LedgerEvent,
    )> {
        self.repositories
            .capability_ledger
            .put_and_append_event(
                collection,
                record_id,
                state,
                body,
                expected_version,
                event_kind,
                event_body,
            )
            .await
    }
    async fn get(
        &self,
        collection: &str,
        record_id: &str,
    ) -> phoenix_core::Result<Option<crate::capability_ledger::LedgerRecord>> {
        self.repositories
            .capability_ledger
            .get(collection, record_id)
            .await
    }
    async fn list(
        &self,
        collection: &str,
        state: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::capability_ledger::LedgerRecord>> {
        self.repositories
            .capability_ledger
            .list(collection, state, limit)
            .await
    }
    async fn list_all_owners_for_recovery(
        &self,
        _collection: &str,
        _state: &str,
        _offset: usize,
        _limit: usize,
    ) -> phoenix_core::Result<Vec<crate::capability_ledger::LedgerRecord>> {
        self.repositories
            .capability_ledger
            .list_all_owners_for_recovery(_collection, _state, _offset, _limit)
            .await
    }
    async fn list_by_thread_id(
        &self,
        collection: &str,
        thread_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::capability_ledger::LedgerRecord>> {
        self.repositories
            .capability_ledger
            .list_by_thread_id(collection, thread_id, limit)
            .await
    }
    async fn delete(&self, collection: &str, record_id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .capability_ledger
            .delete(collection, record_id)
            .await
    }
    async fn append_event(
        &self,
        collection: &str,
        record_id: &str,
        kind: &str,
        body: serde_json::Value,
    ) -> phoenix_core::Result<crate::capability_ledger::LedgerEvent> {
        self.repositories
            .capability_ledger
            .append_event(collection, record_id, kind, body)
            .await
    }
    async fn events(
        &self,
        collection: &str,
        record_id: &str,
        after_seq: u64,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::capability_ledger::LedgerEvent>> {
        self.repositories
            .capability_ledger
            .events(collection, record_id, after_seq, limit)
            .await
    }
    async fn record_event(
        &self,
        collection: &str,
        record_id: &str,
        kind: &str,
        body: serde_json::Value,
    ) -> phoenix_core::Result<crate::capability_ledger::RecordWithEvents> {
        self.repositories
            .capability_ledger
            .record_event(collection, record_id, kind, body)
            .await
    }
}

#[async_trait::async_trait]
impl crate::CapabilityRepository for Store {
    async fn get_profile(
        &self,
        bot_name: &str,
    ) -> phoenix_core::Result<Option<crate::CapabilityProfileRow>> {
        self.repositories.capabilities.get_profile(bot_name).await
    }
    async fn set_profile(
        &self,
        bot_name: &str,
        capabilities: &str,
        calibration: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .capabilities
            .set_profile(bot_name, capabilities, calibration)
            .await
    }
    async fn upsert_record(&self, record: &crate::CapabilityRecordRow) -> phoenix_core::Result<()> {
        self.repositories.capabilities.upsert_record(record).await
    }
    async fn list_records(
        &self,
        bot_name: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::CapabilityRecordRow>> {
        self.repositories.capabilities.list_records(bot_name).await
    }
    async fn insert_composition(
        &self,
        composition: &crate::CapabilityCompositionRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .capabilities
            .insert_composition(composition)
            .await
    }
    async fn list_compositions(
        &self,
    ) -> phoenix_core::Result<Vec<crate::CapabilityCompositionRow>> {
        self.repositories.capabilities.list_compositions().await
    }
    async fn get_composition(
        &self,
        name: &str,
    ) -> phoenix_core::Result<Option<crate::CapabilityCompositionRow>> {
        self.repositories.capabilities.get_composition(name).await
    }
}

#[async_trait::async_trait]
impl crate::CompanyOsRepository for Store {
    async fn get_company_doc(
        &self,
        owner_id: &str,
        company_id: &str,
    ) -> phoenix_core::Result<Option<crate::company_os::CompanyDoc>> {
        self.repositories
            .company_os
            .get_company_doc(owner_id, company_id)
            .await
    }
    async fn list_company_ids(&self, owner_id: &str) -> phoenix_core::Result<Vec<String>> {
        self.repositories
            .company_os
            .list_company_ids(owner_id)
            .await
    }
    async fn save_company_doc(
        &self,
        doc: &crate::company_os::CompanyDoc,
    ) -> phoenix_core::Result<()> {
        self.repositories.company_os.save_company_doc(doc).await
    }
    async fn delete_company_doc(&self, owner_id: &str, company_id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .company_os
            .delete_company_doc(owner_id, company_id)
            .await
    }
    async fn append_company_tick(
        &self,
        owner_id: &str,
        tick: &crate::company_os::TickRecord,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .company_os
            .append_company_tick(owner_id, tick)
            .await
    }
    async fn list_company_ticks(
        &self,
        owner_id: &str,
        company_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::company_os::TickRecord>> {
        self.repositories
            .company_os
            .list_company_ticks(owner_id, company_id, limit)
            .await
    }
    async fn append_company_figure(
        &self,
        owner_id: &str,
        figure: &crate::companies::CompanyFigureRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .company_os
            .append_company_figure(owner_id, figure)
            .await
    }
    async fn list_company_figures(
        &self,
        owner_id: &str,
        company_id: &str,
        basis: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::companies::CompanyFigureRow>> {
        self.repositories
            .company_os
            .list_company_figures(owner_id, company_id, basis, limit)
            .await
    }
}

#[async_trait::async_trait]
impl crate::ContextWindowRepository for Store {
    async fn next_context_window_seq(&self, thread_id: &str) -> phoenix_core::Result<i64> {
        self.repositories
            .context_windows
            .next_context_window_seq(thread_id)
            .await
    }
    async fn count_thread_messages(&self, thread_id: &str) -> phoenix_core::Result<i64> {
        self.repositories
            .context_windows
            .count_thread_messages(thread_id)
            .await
    }
    async fn insert_context_window(
        &self,
        window: &crate::context_windows::ContextWindowRow,
        messages: &[crate::context_windows::ContextWindowMessageRow],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .context_windows
            .insert_context_window(window, messages)
            .await
    }
    async fn list_context_windows(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::context_windows::ContextWindowRow>> {
        self.repositories
            .context_windows
            .list_context_windows(thread_id, limit)
            .await
    }
    async fn get_context_window(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::context_windows::ContextWindowRow>> {
        self.repositories
            .context_windows
            .get_context_window(id)
            .await
    }
    async fn get_context_window_at(
        &self,
        thread_id: &str,
        seq: i64,
    ) -> phoenix_core::Result<Option<crate::context_windows::ContextWindowRow>> {
        self.repositories
            .context_windows
            .get_context_window_at(thread_id, seq)
            .await
    }
    async fn list_context_window_messages(
        &self,
        window_id: &str,
        offset: usize,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::context_windows::ContextWindowMessageRow>> {
        self.repositories
            .context_windows
            .list_context_window_messages(window_id, offset, limit)
            .await
    }
    async fn count_context_window_messages(&self, window_id: &str) -> phoenix_core::Result<i64> {
        self.repositories
            .context_windows
            .count_context_window_messages(window_id)
            .await
    }
    async fn search_context_window_messages(
        &self,
        thread_id: Option<&str>,
        query: &str,
        limit: usize,
    ) -> phoenix_core::Result<(Vec<crate::context_windows::ContextWindowHit>, &'static str)> {
        self.repositories
            .context_windows
            .search_context_window_messages(thread_id, query, limit)
            .await
    }
    async fn prune_context_windows(
        &self,
        thread_id: &str,
        keep: usize,
    ) -> phoenix_core::Result<usize> {
        self.repositories
            .context_windows
            .prune_context_windows(thread_id, keep)
            .await
    }
}

#[async_trait::async_trait]
impl crate::ConversationRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn ConversationRepository> {
        self.repositories.conversations.scoped_to(owner_id)
    }
    async fn create_thread(
        &self,
        id: phoenix_core::ThreadId,
        title: Option<&str>,
        workspace: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .create_thread(id, title, workspace)
            .await
    }
    async fn get_thread(
        &self,
        id: phoenix_core::ThreadId,
    ) -> phoenix_core::Result<Option<crate::ThreadRow>> {
        self.repositories.conversations.get_thread(id).await
    }
    async fn set_thread_bot(
        &self,
        id: phoenix_core::ThreadId,
        bot_id: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .set_thread_bot(id, bot_id)
            .await
    }
    async fn list_threads(&self, limit: usize) -> phoenix_core::Result<Vec<crate::ThreadRow>> {
        self.repositories.conversations.list_threads(limit).await
    }
    async fn list_threads_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::ThreadRow>> {
        self.repositories
            .conversations
            .list_threads_page(offset, limit)
            .await
    }
    async fn thread_mode(&self, id: phoenix_core::ThreadId) -> phoenix_core::Result<String> {
        self.repositories.conversations.thread_mode(id).await
    }
    async fn set_thread_mode(
        &self,
        id: phoenix_core::ThreadId,
        mode: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .set_thread_mode(id, mode)
            .await
    }
    async fn thread_session_name(
        &self,
        id: phoenix_core::ThreadId,
    ) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .conversations
            .thread_session_name(id)
            .await
    }
    async fn set_thread_session_name(
        &self,
        id: phoenix_core::ThreadId,
        name: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .set_thread_session_name(id, name)
            .await
    }
    async fn update_thread(
        &self,
        id: phoenix_core::ThreadId,
        title: Option<&str>,
        workspace: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .update_thread(id, title, workspace)
            .await
    }
    async fn fork_thread(
        &self,
        source: phoenix_core::ThreadId,
        new_id: phoenix_core::ThreadId,
        name: Option<&str>,
        at_message_id: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .fork_thread(source, new_id, name, at_message_id)
            .await
    }
    async fn delete_thread(&self, id: phoenix_core::ThreadId) -> phoenix_core::Result<bool> {
        self.repositories.conversations.delete_thread(id).await
    }
    async fn insert_message(&self, message: &crate::MessageRow) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_message(message)
            .await
    }
    async fn list_messages(
        &self,
        id: phoenix_core::ThreadId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MessageRow>> {
        self.repositories
            .conversations
            .list_messages(id, limit)
            .await
    }
    async fn list_recent_messages(
        &self,
        id: phoenix_core::ThreadId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MessageRow>> {
        self.repositories
            .conversations
            .list_recent_messages(id, limit)
            .await
    }
    async fn list_run_messages(
        &self,
        run_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MessageRow>> {
        self.repositories
            .conversations
            .list_run_messages(run_id, limit)
            .await
    }
    async fn list_thread_state(
        &self,
        id: phoenix_core::ThreadId,
    ) -> phoenix_core::Result<Vec<crate::ThreadStateRow>> {
        self.repositories.conversations.list_thread_state(id).await
    }
    async fn set_thread_state(
        &self,
        id: phoenix_core::ThreadId,
        key: &str,
        value: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .set_thread_state(id, key, value)
            .await
    }
    async fn list_thread_history(
        &self,
        id: phoenix_core::ThreadId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::ThreadHistoryRow>> {
        self.repositories
            .conversations
            .list_thread_history(id, limit)
            .await
    }
    async fn append_thread_history(
        &self,
        row: &crate::ThreadHistoryRow,
    ) -> phoenix_core::Result<i64> {
        self.repositories
            .conversations
            .append_thread_history(row)
            .await
    }
    async fn insert_thread_branch(&self, row: &crate::ThreadBranchRow) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_thread_branch(row)
            .await
    }
    async fn insert_thread_artifact(
        &self,
        row: &crate::ThreadArtifactRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_thread_artifact(row)
            .await
    }
    async fn list_thread_artifacts(
        &self,
        thread_id: &str,
        run_id: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::ThreadArtifactRow>> {
        self.repositories
            .conversations
            .list_thread_artifacts(thread_id, run_id)
            .await
    }
    async fn insert_thread_feedback(
        &self,
        row: &crate::ThreadFeedbackRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_thread_feedback(row)
            .await
    }
    async fn list_thread_feedback(
        &self,
        thread_id: &str,
        run_id: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::ThreadFeedbackRow>> {
        self.repositories
            .conversations
            .list_thread_feedback(thread_id, run_id)
            .await
    }
    async fn delete_thread_feedback(
        &self,
        thread_id: &str,
        feedback_id: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .delete_thread_feedback(thread_id, feedback_id)
            .await
    }
    async fn insert_thread_upload(&self, row: &crate::ThreadUploadRow) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_thread_upload(row)
            .await
    }
    async fn list_thread_uploads(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Vec<crate::ThreadUploadRow>> {
        self.repositories
            .conversations
            .list_thread_uploads(thread_id)
            .await
    }
    async fn delete_thread_upload(
        &self,
        thread_id: &str,
        filename: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .conversations
            .delete_thread_upload(thread_id, filename)
            .await
    }
    async fn insert_thread_agent_message(
        &self,
        row: &crate::ThreadAgentMessageRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_thread_agent_message(row)
            .await
    }
    async fn list_thread_agent_messages(
        &self,
        thread_id: &str,
        agent: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::ThreadAgentMessageRow>> {
        self.repositories
            .conversations
            .list_thread_agent_messages(thread_id, agent)
            .await
    }
    async fn list_thread_suggestions(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Vec<crate::ThreadSuggestionRow>> {
        self.repositories
            .conversations
            .list_thread_suggestions(thread_id)
            .await
    }
    async fn insert_thread_scheduled_task(
        &self,
        row: &crate::ThreadScheduledTaskRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .insert_thread_scheduled_task(row)
            .await
    }
    async fn list_thread_scheduled_tasks(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Vec<crate::ThreadScheduledTaskRow>> {
        self.repositories
            .conversations
            .list_thread_scheduled_tasks(thread_id)
            .await
    }
    async fn upsert_thread_agent_roster(
        &self,
        thread_id: &str,
        agent_name: &str,
        role: Option<&str>,
        status: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .conversations
            .upsert_thread_agent_roster(thread_id, agent_name, role, status)
            .await
    }
    async fn list_thread_agent_roster(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Vec<crate::ThreadAgentRosterRow>> {
        self.repositories
            .conversations
            .list_thread_agent_roster(thread_id)
            .await
    }
    async fn queue_message(
        &self,
        id: phoenix_core::ThreadId,
        content: &str,
    ) -> phoenix_core::Result<crate::QueuedMessage> {
        self.repositories
            .conversations
            .queue_message(id, content)
            .await
    }
    async fn list_queued_messages(
        &self,
        id: phoenix_core::ThreadId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::QueuedMessage>> {
        self.repositories
            .conversations
            .list_queued_messages(id, limit)
            .await
    }
    async fn take_queued_messages(
        &self,
        id: phoenix_core::ThreadId,
    ) -> phoenix_core::Result<Vec<crate::QueuedMessage>> {
        self.repositories
            .conversations
            .take_queued_messages(id)
            .await
    }
}

#[async_trait::async_trait]
impl crate::CronRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn CronRepository> {
        self.repositories.cron.scoped_to(owner_id)
    }
    async fn create_cron_job(
        &self,
        job: crate::NewCronJob,
    ) -> phoenix_core::Result<crate::CronJobRow> {
        self.repositories.cron.create_cron_job(job).await
    }
    async fn list_cron_jobs(&self, limit: usize) -> phoenix_core::Result<Vec<crate::CronJobRow>> {
        self.repositories.cron.list_cron_jobs(limit).await
    }
    async fn get_cron_job(&self, id: &str) -> phoenix_core::Result<Option<crate::CronJobRow>> {
        self.repositories.cron.get_cron_job(id).await
    }
    async fn update_cron_job(
        &self,
        id: &str,
        update: crate::CronJobUpdate,
    ) -> phoenix_core::Result<crate::CronJobRow> {
        self.repositories.cron.update_cron_job(id, update).await
    }
    async fn delete_cron_job(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.cron.delete_cron_job(id).await
    }
    async fn due_cron_jobs(
        &self,
        now: chrono::DateTime<chrono::Utc>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::CronJobRow>> {
        self.repositories.cron.due_cron_jobs(now, limit).await
    }
    async fn record_cron_run(
        &self,
        job_id: &str,
        thread_id: Option<phoenix_core::ThreadId>,
        run_id: Option<String>,
        status: &str,
        error: Option<&str>,
        next_run_at: Option<String>,
    ) -> phoenix_core::Result<crate::CronJobRunRow> {
        self.repositories
            .cron
            .record_cron_run(job_id, thread_id, run_id, status, error, next_run_at)
            .await
    }
    async fn list_cron_runs(
        &self,
        job_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::CronJobRunRow>> {
        self.repositories.cron.list_cron_runs(job_id, limit).await
    }
}

#[async_trait::async_trait]
impl crate::CrossSessionRepository for Store {
    fn supports_transcript_receipts(&self) -> bool {
        self.repositories
            .cross_session
            .supports_transcript_receipts()
    }

    async fn consume_session_message_into_history(
        &self,
        input_id: &str,
        message: &crate::MessageRow,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .cross_session
            .consume_session_message_into_history(input_id, message)
            .await
    }

    async fn session_input_receipt(
        &self,
        input_id: &str,
    ) -> phoenix_core::Result<Option<crate::SessionInputReceipt>> {
        self.repositories
            .cross_session
            .session_input_receipt(input_id)
            .await
    }

    fn scoped_to(&self, _owner_id: &str) -> std::sync::Arc<dyn CrossSessionRepository> {
        self.repositories.cross_session.scoped_to(_owner_id)
    }
    async fn register_session_peer(
        &self,
        peer: &crate::cross_session::SessionPeerRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .cross_session
            .register_session_peer(peer)
            .await
    }
    async fn list_session_peers(
        &self,
        only_bound: bool,
    ) -> phoenix_core::Result<Vec<crate::cross_session::SessionPeerRow>> {
        self.repositories
            .cross_session
            .list_session_peers(only_bound)
            .await
    }
    async fn resolve_session_peer(
        &self,
        name: &str,
    ) -> phoenix_core::Result<crate::cross_session::PeerResolution> {
        self.repositories
            .cross_session
            .resolve_session_peer(name)
            .await
    }
    async fn touch_session_peer(&self, name: &str, status: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .cross_session
            .touch_session_peer(name, status)
            .await
    }
    async fn unregister_session_peer(&self, name: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .cross_session
            .unregister_session_peer(name)
            .await
    }
    async fn reap_stale_session_peers(&self, older_than: &str) -> phoenix_core::Result<usize> {
        self.repositories
            .cross_session
            .reap_stale_session_peers(older_than)
            .await
    }
    async fn insert_session_message(
        &self,
        message: &crate::cross_session::SessionMessageRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .cross_session
            .insert_session_message(message)
            .await
    }
    async fn list_session_messages(
        &self,
        to_session_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::cross_session::SessionMessageRow>> {
        self.repositories
            .cross_session
            .list_session_messages(to_session_id, limit)
            .await
    }
    async fn list_unread_session_messages(
        &self,
        to_session_id: &str,
    ) -> phoenix_core::Result<Vec<crate::cross_session::SessionMessageRow>> {
        self.repositories
            .cross_session
            .list_unread_session_messages(to_session_id)
            .await
    }
    async fn set_session_message_status(
        &self,
        id: &str,
        status: crate::cross_session::MessageStatus,
        reason: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .cross_session
            .set_session_message_status(id, status, reason)
            .await
    }
    async fn mark_session_message_read(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .cross_session
            .mark_session_message_read(id)
            .await
    }
    async fn expire_held_session_messages(&self, now: &str) -> phoenix_core::Result<usize> {
        self.repositories
            .cross_session
            .expire_held_session_messages(now)
            .await
    }
    async fn count_held_session_messages(&self, to_session_id: &str) -> phoenix_core::Result<i64> {
        self.repositories
            .cross_session
            .count_held_session_messages(to_session_id)
            .await
    }
}

#[async_trait::async_trait]
impl crate::EstopRepository for Store {
    async fn raise_estop(
        &self,
        scope: &str,
        reason: &str,
        raised_by: &str,
    ) -> phoenix_core::Result<crate::estop::Estop> {
        self.repositories
            .estops
            .raise_estop(scope, reason, raised_by)
            .await
    }
    async fn active_estop(&self, scope: &str) -> phoenix_core::Result<Option<crate::estop::Estop>> {
        self.repositories.estops.active_estop(scope).await
    }
    async fn global_estop(&self) -> phoenix_core::Result<Option<crate::estop::Estop>> {
        self.repositories.estops.global_estop().await
    }
    async fn is_estopped(&self) -> phoenix_core::Result<bool> {
        self.repositories.estops.is_estopped().await
    }
    async fn clear_estop(
        &self,
        id: &str,
        cleared_by: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<Option<crate::estop::Estop>> {
        self.repositories
            .estops
            .clear_estop(id, cleared_by, note)
            .await
    }
    async fn list_estops(&self, limit: usize) -> phoenix_core::Result<Vec<crate::estop::Estop>> {
        self.repositories.estops.list_estops(limit).await
    }
}

#[async_trait::async_trait]
impl crate::EvolutionRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn EvolutionRepository> {
        self.repositories.evolution.scoped_to(owner_id)
    }
    async fn create_evolution_experiment(
        &self,
        id: &str,
        target_kind: &str,
        target_name: &str,
        config_json: &str,
        dataset_source: Option<&str>,
        owner_id: Option<&str>,
    ) -> phoenix_core::Result<crate::evolution::EvolutionExperimentRow> {
        self.repositories
            .evolution
            .create_evolution_experiment(
                id,
                target_kind,
                target_name,
                config_json,
                dataset_source,
                owner_id,
            )
            .await
    }
    async fn get_evolution_experiment(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::evolution::EvolutionExperimentRow>> {
        self.repositories
            .evolution
            .get_evolution_experiment(id)
            .await
    }
    async fn set_evolution_experiment_stage(
        &self,
        id: &str,
        stage: &str,
        iteration: i64,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .evolution
            .set_evolution_experiment_stage(id, stage, iteration)
            .await
    }
    async fn finish_evolution_experiment(
        &self,
        id: &str,
        status: &str,
        stage: &str,
        baseline_score: Option<f64>,
        best_score: Option<f64>,
        error: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .evolution
            .finish_evolution_experiment(id, status, stage, baseline_score, best_score, error)
            .await
    }
    async fn list_evolution_experiments(
        &self,
        target_kind: Option<&str>,
        target_name: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::evolution::EvolutionExperimentRow>> {
        self.repositories
            .evolution
            .list_evolution_experiments(target_kind, target_name, limit)
            .await
    }
    async fn insert_evolution_candidate(
        &self,
        id: &str,
        experiment_id: &str,
        iteration: i64,
        target_kind: &str,
        target_name: &str,
        body: &str,
        parent_id: Option<&str>,
        state: &str,
        score_json: Option<&str>,
        composite: Option<f64>,
        constraints_json: &str,
        rejection_reason: Option<&str>,
        rationale: Option<&str>,
    ) -> phoenix_core::Result<crate::evolution::EvolutionCandidateRow> {
        self.repositories
            .evolution
            .insert_evolution_candidate(
                id,
                experiment_id,
                iteration,
                target_kind,
                target_name,
                body,
                parent_id,
                state,
                score_json,
                composite,
                constraints_json,
                rejection_reason,
                rationale,
            )
            .await
    }
    async fn list_evolution_candidates(
        &self,
        experiment_id: &str,
    ) -> phoenix_core::Result<Vec<crate::evolution::EvolutionCandidateRow>> {
        self.repositories
            .evolution
            .list_evolution_candidates(experiment_id)
            .await
    }
    async fn set_evolution_candidate_state(
        &self,
        id: &str,
        state: &str,
        composite: Option<f64>,
        score_json: Option<&str>,
        rejection_reason: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .evolution
            .set_evolution_candidate_state(id, state, composite, score_json, rejection_reason)
            .await
    }
    async fn insert_evolution_evaluation(
        &self,
        id: &str,
        experiment_id: &str,
        candidate_id: Option<&str>,
        dataset_name: &str,
        split: &str,
        examples: i64,
        score: f64,
        metrics_json: &str,
        report_json: Option<&str>,
    ) -> phoenix_core::Result<crate::evolution::EvolutionEvaluationRow> {
        self.repositories
            .evolution
            .insert_evolution_evaluation(
                id,
                experiment_id,
                candidate_id,
                dataset_name,
                split,
                examples,
                score,
                metrics_json,
                report_json,
            )
            .await
    }
    async fn list_evolution_evaluations(
        &self,
        experiment_id: &str,
    ) -> phoenix_core::Result<Vec<crate::evolution::EvolutionEvaluationRow>> {
        self.repositories
            .evolution
            .list_evolution_evaluations(experiment_id)
            .await
    }
    async fn insert_evolution_examples(
        &self,
        experiment_id: &str,
        dataset_name: &str,
        examples: &[(String, String, String, String, String)],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .evolution
            .insert_evolution_examples(experiment_id, dataset_name, examples)
            .await
    }
    async fn list_evolution_examples(
        &self,
        experiment_id: &str,
    ) -> phoenix_core::Result<Vec<crate::evolution::EvolutionExampleRow>> {
        self.repositories
            .evolution
            .list_evolution_examples(experiment_id)
            .await
    }
    async fn insert_evolution_traces(
        &self,
        experiment_id: &str,
        candidate_id: Option<&str>,
        traces: &[(String, Option<String>, bool, f64, u64, String)],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .evolution
            .insert_evolution_traces(experiment_id, candidate_id, traces)
            .await
    }
    async fn list_evolution_traces(
        &self,
        experiment_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<(String, Option<String>, bool, f64, u64, String)>> {
        self.repositories
            .evolution
            .list_evolution_traces(experiment_id, limit)
            .await
    }
    async fn push_evolution_version(
        &self,
        id: &str,
        target_kind: &str,
        target_name: &str,
        body: &str,
        source_candidate_id: Option<&str>,
        note: Option<&str>,
    ) -> phoenix_core::Result<crate::evolution::EvolutionVersionRow> {
        self.repositories
            .evolution
            .push_evolution_version(
                id,
                target_kind,
                target_name,
                body,
                source_candidate_id,
                note,
            )
            .await
    }
    async fn list_evolution_versions(
        &self,
        target_kind: &str,
        target_name: &str,
    ) -> phoenix_core::Result<Vec<crate::evolution::EvolutionVersionRow>> {
        self.repositories
            .evolution
            .list_evolution_versions(target_kind, target_name)
            .await
    }
    async fn set_evolution_live_version(
        &self,
        target_kind: &str,
        target_name: &str,
        version: i64,
    ) -> phoenix_core::Result<Option<crate::evolution::EvolutionVersionRow>> {
        self.repositories
            .evolution
            .set_evolution_live_version(target_kind, target_name, version)
            .await
    }
    async fn insert_evolution_decision(
        &self,
        id: &str,
        experiment_id: &str,
        candidate_id: Option<&str>,
        decision: &str,
        reason: Option<&str>,
        decided_by: Option<&str>,
    ) -> phoenix_core::Result<crate::evolution::EvolutionDecisionRow> {
        self.repositories
            .evolution
            .insert_evolution_decision(
                id,
                experiment_id,
                candidate_id,
                decision,
                reason,
                decided_by,
            )
            .await
    }
    async fn list_evolution_decisions(
        &self,
        experiment_id: &str,
    ) -> phoenix_core::Result<Vec<crate::evolution::EvolutionDecisionRow>> {
        self.repositories
            .evolution
            .list_evolution_decisions(experiment_id)
            .await
    }
}

#[async_trait::async_trait]
impl crate::ExpertRepository for Store {
    async fn initialize_experts(
        &self,
        defaults: &[crate::expert_repository::ExpertCatalogRow],
    ) -> phoenix_core::Result<()> {
        self.repositories.experts.initialize_experts(defaults).await
    }
    async fn list_experts(
        &self,
    ) -> phoenix_core::Result<Vec<crate::expert_repository::ExpertCatalogRow>> {
        self.repositories.experts.list_experts().await
    }
    async fn upsert_expert(
        &self,
        expert: &crate::expert_repository::ExpertCatalogRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.experts.upsert_expert(expert).await
    }
    async fn remove_expert(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.experts.remove_expert(id).await
    }
}

#[async_trait::async_trait]
impl crate::FileIntentRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn FileIntentRepository> {
        self.repositories.file_intents.scoped_to(owner_id)
    }
    async fn begin_file_write(
        &self,
        thread_id: Option<phoenix_core::ThreadId>,
        run_id: Option<phoenix_core::RunId>,
        path: &str,
        operation: &str,
        tool: &str,
    ) -> phoenix_core::Result<String> {
        self.repositories
            .file_intents
            .begin_file_write(thread_id, run_id, path, operation, tool)
            .await
    }
    async fn finish_file_write(
        &self,
        intent_id: &str,
        succeeded: bool,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .file_intents
            .finish_file_write(intent_id, succeeded)
            .await
    }
    async fn renew_file_write(&self, intent_id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .file_intents
            .renew_file_write(intent_id)
            .await
    }
    async fn list_file_write_intents(
        &self,
        active_only: bool,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::file_intent_repository::FileWriteIntentRow>> {
        self.repositories
            .file_intents
            .list_file_write_intents(active_only, limit)
            .await
    }
    async fn reconcile_file_write_intent(
        &self,
        intent_id: &str,
        succeeded: bool,
        actor: &str,
        reason: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .file_intents
            .reconcile_file_write_intent(intent_id, succeeded, actor, reason)
            .await
    }
}

#[async_trait::async_trait]
impl crate::GoalContractRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn GoalContractRepository> {
        self.repositories.goal_contracts.scoped_to(owner_id)
    }
    async fn set_goal_contract(
        &self,
        goal_id: phoenix_core::GoalId,
        criteria: &str,
        verification: Option<&str>,
    ) -> phoenix_core::Result<crate::GoalContract> {
        self.repositories
            .goal_contracts
            .set_goal_contract(goal_id, criteria, verification)
            .await
    }
    async fn list_goal_contracts(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<crate::GoalContract>> {
        self.repositories
            .goal_contracts
            .list_goal_contracts(goal_id)
            .await
    }
    async fn check_goal_integrity(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<crate::GoalIntegrity> {
        self.repositories
            .goal_contracts
            .check_goal_integrity(goal_id)
            .await
    }
    async fn create_goal_assessment(
        &self,
        _goal_id: phoenix_core::GoalId,
        _name: &str,
        _metric: &str,
        _direction: &str,
        _baseline: f64,
        _target: f64,
        _tolerance: f64,
        _min_improvement: f64,
        _max_iterations: u32,
        _patience: u32,
    ) -> phoenix_core::Result<crate::GoalAssessment> {
        self.repositories
            .goal_contracts
            .create_goal_assessment(
                _goal_id,
                _name,
                _metric,
                _direction,
                _baseline,
                _target,
                _tolerance,
                _min_improvement,
                _max_iterations,
                _patience,
            )
            .await
    }
    async fn list_goal_assessments(
        &self,
        _goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<crate::GoalAssessment>> {
        self.repositories
            .goal_contracts
            .list_goal_assessments(_goal_id)
            .await
    }
    async fn goal_assessment_belongs_to(
        &self,
        _goal_id: phoenix_core::GoalId,
        _assessment_id: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .goal_contracts
            .goal_assessment_belongs_to(_goal_id, _assessment_id)
            .await
    }
    async fn record_goal_assessment_iteration(
        &self,
        _assessment_id: &str,
        _value: f64,
        _evidence: &serde_json::Value,
    ) -> phoenix_core::Result<crate::GoalAssessmentIteration> {
        self.repositories
            .goal_contracts
            .record_goal_assessment_iteration(_assessment_id, _value, _evidence)
            .await
    }
    async fn list_goal_assessment_iterations(
        &self,
        _assessment_id: &str,
        _limit: usize,
    ) -> phoenix_core::Result<Vec<crate::GoalAssessmentIteration>> {
        self.repositories
            .goal_contracts
            .list_goal_assessment_iterations(_assessment_id, _limit)
            .await
    }
}

#[async_trait::async_trait]
impl crate::GoalRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn GoalRepository> {
        self.repositories.goals.scoped_to(owner_id)
    }
    async fn create_goal_loop(
        &self,
        thread_id: &str,
        objective: &str,
        acceptance: &[String],
        max_turns: u32,
        owner_id: Option<&str>,
    ) -> phoenix_core::Result<String> {
        self.repositories
            .goals
            .create_goal_loop(thread_id, objective, acceptance, max_turns, owner_id)
            .await
    }
    async fn active_goal_loop(
        &self,
        thread_id: &str,
    ) -> phoenix_core::Result<Option<crate::GoalLoop>> {
        self.repositories.goals.active_goal_loop(thread_id).await
    }
    async fn get_goal_loop(&self, id: &str) -> phoenix_core::Result<Option<crate::GoalLoop>> {
        self.repositories.goals.get_goal_loop(id).await
    }
    async fn list_goal_loops(&self, thread_id: &str) -> phoenix_core::Result<Vec<crate::GoalLoop>> {
        self.repositories.goals.list_goal_loops(thread_id).await
    }
    async fn record_goal_turn(
        &self,
        goal_id: &str,
        turn: u32,
        run_id: Option<&str>,
        judgement: &crate::Judgement,
        acceptance_met: bool,
    ) -> phoenix_core::Result<crate::GoalState> {
        self.repositories
            .goals
            .record_goal_turn(goal_id, turn, run_id, judgement, acceptance_met)
            .await
    }
    async fn set_goal_state(
        &self,
        goal_id: &str,
        state: crate::GoalState,
    ) -> phoenix_core::Result<crate::GoalState> {
        self.repositories.goals.set_goal_state(goal_id, state).await
    }
    async fn list_goal_turns(
        &self,
        goal_id: &str,
    ) -> phoenix_core::Result<Vec<crate::GoalLoopTurn>> {
        self.repositories.goals.list_goal_turns(goal_id).await
    }
}

#[async_trait::async_trait]
impl crate::GroupGraphRepository for Store {
    async fn get_group_by_name_for_owner(
        &self,
        name: &str,
        owner_id: &str,
    ) -> phoenix_core::Result<Option<crate::groups::GroupRow>> {
        self.repositories
            .group_graph
            .get_group_by_name_for_owner(name, owner_id)
            .await
    }
    async fn list_groups_for_owner(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupRow>> {
        self.repositories
            .group_graph
            .list_groups_for_owner(owner_id, limit)
            .await
    }
    async fn insert_group(&self, group: &crate::groups::GroupRow) -> phoenix_core::Result<()> {
        self.repositories.group_graph.insert_group(group).await
    }
    async fn get_group_by_name(
        &self,
        name: &str,
    ) -> phoenix_core::Result<Option<crate::groups::GroupRow>> {
        self.repositories.group_graph.get_group_by_name(name).await
    }
    async fn list_groups(
        &self,
        parent_id: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupRow>> {
        self.repositories
            .group_graph
            .list_groups(parent_id, limit)
            .await
    }
    async fn list_groups_by_project(
        &self,
        project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupRow>> {
        self.repositories
            .group_graph
            .list_groups_by_project(project_id)
            .await
    }
    async fn update_group(
        &self,
        id: &str,
        name: Option<&str>,
        description: Option<&str>,
        policy: Option<&str>,
        state: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .update_group(id, name, description, policy, state)
            .await
    }
    async fn set_group_project(
        &self,
        id: &str,
        project_id: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .set_group_project(id, project_id)
            .await
    }
    async fn move_group(&self, id: &str, parent_id: Option<&str>) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .move_group(id, parent_id)
            .await
    }
    async fn delete_group(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.group_graph.delete_group(id).await
    }
    async fn is_descendant(&self, candidate: &str, ancestor: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .is_descendant(candidate, ancestor)
            .await
    }
    async fn group_ancestors(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupRow>> {
        self.repositories.group_graph.group_ancestors(id).await
    }
    async fn group_descendants(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupRow>> {
        self.repositories.group_graph.group_descendants(id).await
    }
    async fn add_group_member(
        &self,
        group_id: &str,
        bot_name: &str,
        role: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .add_group_member(group_id, bot_name, role)
            .await
    }
    async fn remove_group_member(
        &self,
        group_id: &str,
        bot_name: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .remove_group_member(group_id, bot_name)
            .await
    }
    async fn exclude_group_member(
        &self,
        group_id: &str,
        bot_name: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .exclude_group_member(group_id, bot_name)
            .await
    }
    async fn list_group_members(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupMemberRow>> {
        self.repositories
            .group_graph
            .list_group_members(group_id)
            .await
    }
    async fn is_group_member(&self, group_id: &str, bot_name: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .is_group_member(group_id, bot_name)
            .await
    }
    async fn insert_group_message(
        &self,
        message: &crate::groups::GroupMessageRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .insert_group_message(message)
            .await
    }
    async fn list_group_messages(
        &self,
        group_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupMessageRow>> {
        self.repositories
            .group_graph
            .list_group_messages(group_id, limit)
            .await
    }
    async fn get_group_message(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::groups::GroupMessageRow>> {
        self.repositories.group_graph.get_group_message(id).await
    }
    async fn update_group_message_content(
        &self,
        id: &str,
        content: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .update_group_message_content(id, content)
            .await
    }
    async fn update_group_message(
        &self,
        id: &str,
        status: Option<&str>,
        pinned: Option<bool>,
        read_at: Option<Option<String>>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .update_group_message(id, status, pinned, read_at)
            .await
    }
    async fn delete_group_message(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.group_graph.delete_group_message(id).await
    }
    async fn count_group_unread(
        &self,
        group_id: &str,
        bot_name: &str,
    ) -> phoenix_core::Result<usize> {
        self.repositories
            .group_graph
            .count_group_unread(group_id, bot_name)
            .await
    }
    async fn react_to_group_message(
        &self,
        message_id: &str,
        bot_name: &str,
        reaction: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .react_to_group_message(message_id, bot_name, reaction)
            .await
    }
    async fn group_message_reactions(
        &self,
        message_id: &str,
    ) -> phoenix_core::Result<Vec<(String, String)>> {
        self.repositories
            .group_graph
            .group_message_reactions(message_id)
            .await
    }
    async fn mark_group_message_read(
        &self,
        message_id: &str,
        bot_name: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .mark_group_message_read(message_id, bot_name)
            .await
    }
    async fn group_message_readers(&self, message_id: &str) -> phoenix_core::Result<Vec<String>> {
        self.repositories
            .group_graph
            .group_message_readers(message_id)
            .await
    }
    async fn set_group_presence(
        &self,
        group_id: &str,
        bot_name: &str,
        status: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .set_group_presence(group_id, bot_name, status, note)
            .await
    }
    async fn list_group_presence(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupPresenceRow>> {
        self.repositories
            .group_graph
            .list_group_presence(group_id)
            .await
    }
    async fn insert_group_activity(
        &self,
        activity: &crate::groups::GroupActivityRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .insert_group_activity(activity)
            .await
    }
    async fn list_group_activity(
        &self,
        group_id: &str,
        bot_name: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupActivityRow>> {
        self.repositories
            .group_graph
            .list_group_activity(group_id, bot_name, limit)
            .await
    }
    async fn claim_group_resource(
        &self,
        id: &str,
        group_id: &str,
        bot_name: &str,
        resource: &str,
        detail: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .claim_group_resource(id, group_id, bot_name, resource, detail)
            .await
    }
    async fn release_group_claim(
        &self,
        group_id: &str,
        resource: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .release_group_claim(group_id, resource)
            .await
    }
    async fn list_group_claims(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupClaimRow>> {
        self.repositories
            .group_graph
            .list_group_claims(group_id)
            .await
    }
    async fn claim_resource(
        &self,
        group_id: &str,
        claim_id: &str,
        resource: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .claim_resource(group_id, claim_id, resource)
            .await
    }
    async fn insert_group_rule(
        &self,
        rule: &crate::groups::GroupRuleRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.group_graph.insert_group_rule(rule).await
    }
    async fn list_group_rules(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupRuleRow>> {
        self.repositories
            .group_graph
            .list_group_rules(group_id)
            .await
    }
    async fn delete_group_rule(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.group_graph.delete_group_rule(id).await
    }
    async fn insert_group_link(
        &self,
        link: &crate::groups::GroupLinkRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.group_graph.insert_group_link(link).await
    }
    async fn list_group_links(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupLinkRow>> {
        self.repositories
            .group_graph
            .list_group_links(group_id)
            .await
    }
    async fn reorder_group_links(
        &self,
        group_id: &str,
        ordered_ids: &[String],
    ) -> phoenix_core::Result<Vec<crate::groups::GroupLinkRow>> {
        self.repositories
            .group_graph
            .reorder_group_links(group_id, ordered_ids)
            .await
    }
    async fn delete_group_link(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.group_graph.delete_group_link(id).await
    }
    async fn insert_group_goal(
        &self,
        goal: &crate::groups::GroupGoalRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.group_graph.insert_group_goal(goal).await
    }
    async fn list_group_goals(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupGoalRow>> {
        self.repositories
            .group_graph
            .list_group_goals(group_id)
            .await
    }
    async fn update_group_goal_state(&self, id: &str, state: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .update_group_goal_state(id, state)
            .await
    }
    async fn append_group_event(
        &self,
        event: &crate::groups::GroupEventRow,
    ) -> phoenix_core::Result<i64> {
        self.repositories
            .group_graph
            .append_group_event(event)
            .await
    }
    async fn list_group_events(
        &self,
        group_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupEventRow>> {
        self.repositories
            .group_graph
            .list_group_events(group_id, limit)
            .await
    }
    async fn add_group_parent(
        &self,
        group_id: &str,
        parent_id: &str,
        kind: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .add_group_parent(group_id, parent_id, kind)
            .await
    }
    async fn remove_group_parent(
        &self,
        group_id: &str,
        parent_id: &str,
        kind: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .remove_group_parent(group_id, parent_id, kind)
            .await
    }
    async fn list_group_parents(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::nested::GroupParentRow>> {
        self.repositories
            .group_graph
            .list_group_parents(group_id)
            .await
    }
    async fn authority_parent(&self, group_id: &str) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .group_graph
            .authority_parent(group_id)
            .await
    }
    async fn visibility_parents(&self, group_id: &str) -> phoenix_core::Result<Vec<String>> {
        self.repositories
            .group_graph
            .visibility_parents(group_id)
            .await
    }
    async fn list_group_relays(
        &self,
        message_id: &str,
    ) -> phoenix_core::Result<Vec<crate::nested::GroupRelayRow>> {
        self.repositories
            .group_graph
            .list_group_relays(message_id)
            .await
    }
    async fn relay_group_message(
        &self,
        message_id: &str,
        from_group_id: &str,
        to_group_id: &str,
        max_hops: usize,
    ) -> phoenix_core::Result<crate::nested::GroupRelayRow> {
        self.repositories
            .group_graph
            .relay_group_message(message_id, from_group_id, to_group_id, max_hops)
            .await
    }
}

#[async_trait::async_trait]
impl crate::IdentityRepository for Store {
    async fn create_user(
        &self,
        id: phoenix_security::identity::UserId,
        email: &str,
        display_name: Option<&str>,
        password_hash: &str,
        roles: &[String],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .identity
            .create_user(id, email, display_name, password_hash, roles)
            .await
    }
    async fn get_user(
        &self,
        id: phoenix_security::identity::UserId,
    ) -> phoenix_core::Result<Option<crate::identity::UserRow>> {
        self.repositories.identity.get_user(id).await
    }
    async fn get_user_by_email(
        &self,
        email: &str,
    ) -> phoenix_core::Result<Option<crate::identity::UserRow>> {
        self.repositories.identity.get_user_by_email(email).await
    }
    async fn count_users(&self) -> phoenix_core::Result<usize> {
        self.repositories.identity.count_users().await
    }
    async fn list_users(&self) -> phoenix_core::Result<Vec<crate::identity::UserRow>> {
        self.repositories.identity.list_users().await
    }
    async fn set_user_password(
        &self,
        id: phoenix_security::identity::UserId,
        password_hash: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .identity
            .set_user_password(id, password_hash)
            .await
    }
    async fn set_user_roles(
        &self,
        id: phoenix_security::identity::UserId,
        roles: &[String],
    ) -> phoenix_core::Result<()> {
        self.repositories.identity.set_user_roles(id, roles).await
    }
    async fn set_user_status(
        &self,
        id: phoenix_security::identity::UserId,
        status: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories.identity.set_user_status(id, status).await
    }
    async fn set_user_display_name(
        &self,
        id: phoenix_security::identity::UserId,
        display_name: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .identity
            .set_user_display_name(id, display_name)
            .await
    }
    async fn touch_user_login(&self, id: phoenix_security::identity::UserId) -> phoenix_core::Result<()> {
        self.repositories.identity.touch_user_login(id).await
    }
    async fn create_session(
        &self,
        id: phoenix_security::identity::SessionId,
        user_id: phoenix_security::identity::UserId,
        token_hash: &str,
        expires_at: &str,
        user_agent: Option<&str>,
        ip: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .identity
            .create_session(id, user_id, token_hash, expires_at, user_agent, ip)
            .await
    }
    async fn get_session_by_token_hash(
        &self,
        token_hash: &str,
    ) -> phoenix_core::Result<Option<crate::identity::SessionRow>> {
        self.repositories
            .identity
            .get_session_by_token_hash(token_hash)
            .await
    }
    async fn revoke_session(&self, id: phoenix_security::identity::SessionId) -> phoenix_core::Result<bool> {
        self.repositories.identity.revoke_session(id).await
    }
    async fn revoke_user_sessions(
        &self,
        user_id: phoenix_security::identity::UserId,
    ) -> phoenix_core::Result<usize> {
        self.repositories
            .identity
            .revoke_user_sessions(user_id)
            .await
    }
    async fn purge_expired_sessions(&self, before: &str) -> phoenix_core::Result<usize> {
        self.repositories
            .identity
            .purge_expired_sessions(before)
            .await
    }
    async fn create_personal_access_token(
        &self,
        id: phoenix_security::identity::TokenId,
        user_id: phoenix_security::identity::UserId,
        name: &str,
        token_hash: &str,
        scopes: &[String],
        expires_at: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .identity
            .create_personal_access_token(id, user_id, name, token_hash, scopes, expires_at)
            .await
    }
    async fn get_personal_access_token_by_hash(
        &self,
        token_hash: &str,
    ) -> phoenix_core::Result<Option<crate::identity::PersonalAccessTokenRow>> {
        self.repositories
            .identity
            .get_personal_access_token_by_hash(token_hash)
            .await
    }
    async fn touch_personal_access_token(
        &self,
        id: phoenix_security::identity::TokenId,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .identity
            .touch_personal_access_token(id)
            .await
    }
    async fn list_personal_access_tokens(
        &self,
        user_id: phoenix_security::identity::UserId,
    ) -> phoenix_core::Result<Vec<crate::identity::PersonalAccessTokenSummary>> {
        self.repositories
            .identity
            .list_personal_access_tokens(user_id)
            .await
    }
    async fn revoke_personal_access_token(
        &self,
        id: phoenix_security::identity::TokenId,
        user_id: phoenix_security::identity::UserId,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .identity
            .revoke_personal_access_token(id, user_id)
            .await
    }
    async fn kv_get(&self, key: &str) -> phoenix_core::Result<Option<String>> {
        self.repositories.identity.kv_get(key).await
    }
    async fn kv_set(&self, key: &str, value: &str) -> phoenix_core::Result<()> {
        self.repositories.identity.kv_set(key, value).await
    }
    async fn kv_del(&self, key: &str) -> phoenix_core::Result<bool> {
        self.repositories.identity.kv_del(key).await
    }
    async fn claim_legacy_rows(
        &self,
        owner: phoenix_security::identity::UserId,
    ) -> phoenix_core::Result<Vec<(crate::OwnedResource, usize)>> {
        self.repositories.identity.claim_legacy_rows(owner).await
    }
}

#[async_trait::async_trait]
impl crate::LearningRepository for Store {
    async fn record_feedback(
        &self,
        kind: crate::FeedbackKind,
        tool: Option<&str>,
        success: Option<bool>,
        error_kind: Option<&str>,
        message: Option<&str>,
        run_id: Option<&str>,
        thread_id: Option<&str>,
        digest: Option<&str>,
    ) -> phoenix_core::Result<crate::feedback::FeedbackEvent> {
        self.repositories
            .learning
            .record_feedback(
                kind, tool, success, error_kind, message, run_id, thread_id, digest,
            )
            .await
    }
    async fn list_feedback(
        &self,
        kind: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::feedback::FeedbackEvent>> {
        self.repositories.learning.list_feedback(kind, limit).await
    }
    async fn feedback_stats(
        &self,
        since_days: u64,
    ) -> phoenix_core::Result<crate::feedback::FeedbackStats> {
        self.repositories.learning.feedback_stats(since_days).await
    }
    async fn feedback_opportunities(
        &self,
        since_days: u64,
    ) -> phoenix_core::Result<Vec<crate::feedback::FeedbackOpportunity>> {
        self.repositories
            .learning
            .feedback_opportunities(since_days)
            .await
    }
    async fn store_decision(
        &self,
        decision: &crate::feedback::StoredDecision,
    ) -> phoenix_core::Result<()> {
        self.repositories.learning.store_decision(decision).await
    }
    async fn list_decisions(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::feedback::StoredDecision>> {
        self.repositories.learning.list_decisions(limit).await
    }
    async fn clear_decisions(&self) -> phoenix_core::Result<usize> {
        self.repositories.learning.clear_decisions().await
    }
    async fn store_belief(
        &self,
        belief: &crate::feedback::StoredBelief,
    ) -> phoenix_core::Result<()> {
        self.repositories.learning.store_belief(belief).await
    }
    async fn list_stored_beliefs(
        &self,
        confidence: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::feedback::StoredBelief>> {
        self.repositories
            .learning
            .list_stored_beliefs(confidence, limit)
            .await
    }
    async fn touch_belief(&self, key: &str) -> phoenix_core::Result<bool> {
        self.repositories.learning.touch_belief(key).await
    }
}

#[async_trait::async_trait]
impl crate::ManagedSubagentRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn crate::ManagedSubagentRepository> {
        self.repositories.managed_subagents.scoped_to(owner_id)
    }
    async fn upsert(&self, row: &crate::ManagedSubagentRow) -> phoenix_core::Result<()> {
        self.repositories.managed_subagents.upsert(row).await
    }
    async fn get(&self, name: &str) -> phoenix_core::Result<Option<crate::ManagedSubagentRow>> {
        self.repositories.managed_subagents.get(name).await
    }
    async fn list(&self) -> phoenix_core::Result<Vec<crate::ManagedSubagentRow>> {
        self.repositories.managed_subagents.list().await
    }
    async fn set_state(&self, name: &str, state: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .managed_subagents
            .set_state(name, state)
            .await
    }
    async fn set_checkpoint(&self, name: &str, checkpoint: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .managed_subagents
            .set_checkpoint(name, checkpoint)
            .await
    }
    async fn set_result(&self, name: &str, result: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .managed_subagents
            .set_result(name, result)
            .await
    }
}

#[async_trait::async_trait]
impl crate::McpTaskRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn McpTaskRepository> {
        self.repositories.mcp_tasks.scoped_to(owner_id)
    }
    async fn list_worker_owners(&self) -> phoenix_core::Result<Vec<String>> {
        self.repositories.mcp_tasks.list_worker_owners().await
    }
    async fn insert(
        &self,
        task: &crate::mcp_task_repository::McpTaskRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.mcp_tasks.insert(task).await
    }
    async fn get(
        &self,
        thread_id: &str,
        task_id: &str,
    ) -> phoenix_core::Result<Option<crate::mcp_task_repository::McpTaskRow>> {
        self.repositories.mcp_tasks.get(thread_id, task_id).await
    }
    async fn list(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::mcp_task_repository::McpTaskRow>> {
        self.repositories.mcp_tasks.list(thread_id, limit).await
    }
    async fn update_status(
        &self,
        thread_id: &str,
        task_id: &str,
        status: &str,
        result_json: Option<&str>,
        error: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .mcp_tasks
            .update_status(thread_id, task_id, status, result_json, error)
            .await
    }
    async fn request_cancel(&self, thread_id: &str, task_id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .mcp_tasks
            .request_cancel(thread_id, task_id)
            .await
    }
    async fn list_pollable(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::mcp_task_repository::McpTaskRow>> {
        self.repositories.mcp_tasks.list_pollable(limit).await
    }
    async fn claim_notification_work(
        &self,
        now: &str,
        lease_owner: &str,
        lease_expires_at: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::mcp_task_repository::McpTaskRow>> {
        self.repositories
            .mcp_tasks
            .claim_notification_work(now, lease_owner, lease_expires_at, limit)
            .await
    }
    async fn mark_notification_dispatched(
        &self,
        task_id: &str,
        lease_owner: &str,
        run_id: &str,
        next_notification_at: &str,
        dispatched_at: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .mcp_tasks
            .mark_notification_dispatched(
                task_id,
                lease_owner,
                run_id,
                next_notification_at,
                dispatched_at,
            )
            .await
    }
    async fn finish_notification_run(
        &self,
        task_id: &str,
        lease_owner: &str,
        delivered: bool,
        next_notification_at: Option<&str>,
        error: Option<&str>,
        observed_at: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .mcp_tasks
            .finish_notification_run(
                task_id,
                lease_owner,
                delivered,
                next_notification_at,
                error,
                observed_at,
            )
            .await
    }
    async fn defer_notification_run(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_notification_at: &str,
        observed_at: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .mcp_tasks
            .defer_notification_run(task_id, lease_owner, next_notification_at, observed_at)
            .await
    }
    async fn release_notification_claim(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_notification_at: &str,
        error: Option<&str>,
        count_failure: bool,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .mcp_tasks
            .release_notification_claim(
                task_id,
                lease_owner,
                next_notification_at,
                error,
                count_failure,
            )
            .await
    }
    async fn defer_notification_capacity(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_notification_at: &str,
        error: &str,
        deferred_at: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .mcp_tasks
            .defer_notification_capacity(
                task_id,
                lease_owner,
                next_notification_at,
                error,
                deferred_at,
            )
            .await
    }
    async fn dead_letter_notification(
        &self,
        task_id: &str,
        lease_owner: &str,
        error: &str,
        count_failure: bool,
        dead_lettered_at: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .mcp_tasks
            .dead_letter_notification(task_id, lease_owner, error, count_failure, dead_lettered_at)
            .await
    }
    async fn claim_due_tasks(
        &self,
        now: &str,
        lease_owner: &str,
        lease_expires_at: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::mcp_task_repository::McpTaskRow>> {
        self.repositories
            .mcp_tasks
            .claim_due_tasks(now, lease_owner, lease_expires_at, limit)
            .await
    }
    async fn apply_snapshot(
        &self,
        task_id: &str,
        lease_owner: &str,
        status: &str,
        result_json: Option<&str>,
        result_preview: Option<&str>,
        result_truncated: bool,
        result_artifact_json: Option<&str>,
        input_required_json: Option<&str>,
        error: Option<&str>,
        next_poll_at: Option<&str>,
        polled_at: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .mcp_tasks
            .apply_snapshot(
                task_id,
                lease_owner,
                status,
                result_json,
                result_preview,
                result_truncated,
                result_artifact_json,
                input_required_json,
                error,
                next_poll_at,
                polled_at,
            )
            .await
    }
    async fn release_claim(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_poll_at: &str,
        error: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .mcp_tasks
            .release_claim(task_id, lease_owner, next_poll_at, error)
            .await
    }
    async fn claim_cancel_requests(
        &self,
        now: &str,
        lease_owner: &str,
        lease_expires_at: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::mcp_task_repository::McpTaskRow>> {
        self.repositories
            .mcp_tasks
            .claim_cancel_requests(now, lease_owner, lease_expires_at, limit)
            .await
    }
    async fn apply_cancel_snapshot(
        &self,
        task_id: &str,
        lease_owner: &str,
        status: &str,
        result_json: Option<&str>,
        error: Option<&str>,
        completed_at: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .mcp_tasks
            .apply_cancel_snapshot(
                task_id,
                lease_owner,
                status,
                result_json,
                error,
                completed_at,
            )
            .await
    }
    async fn release_cancel_claim(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_cancel_at: &str,
        error: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .mcp_tasks
            .release_cancel_claim(task_id, lease_owner, next_cancel_at, error)
            .await
    }
}

#[async_trait::async_trait]
impl crate::MemoryRepository for Store {
    fn memory_substrate(&self) -> Option<crate::memory_substrate::MemorySubstrate> {
        self.repositories.memory.memory_substrate()
    }

    fn repository_owner_id(&self) -> Option<&str> {
        self.repositories.memory.repository_owner_id()
    }

    async fn remember_substrate_record(
        &self,
        request: &crate::memory_substrate::RememberRequest,
    ) -> phoenix_core::Result<String> {
        self.repositories
            .memory
            .remember_substrate_record(request)
            .await
    }

    async fn forget_substrate_record(&self, record_id: &str) -> phoenix_core::Result<Option<bool>> {
        self.repositories
            .memory
            .forget_substrate_record(record_id)
            .await
    }

    async fn trace_substrate_recall(
        &self,
        record_id: &str,
        session: Option<&str>,
        query: &str,
        rank: usize,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .trace_substrate_recall(record_id, session, query, rank)
            .await
    }

    async fn replace_working_context_record(
        &self,
        thread_id: &str,
        request: &crate::memory_substrate::RememberRequest,
    ) -> phoenix_core::Result<String> {
        self.repositories
            .memory
            .replace_working_context_record(thread_id, request)
            .await
    }

    async fn recall_substrate_records(
        &self,
        query: &crate::memory_substrate::RecallQuery,
    ) -> phoenix_core::Result<Option<Vec<crate::memory_substrate::RecallHit>>> {
        self.repositories
            .memory
            .recall_substrate_records(query)
            .await
    }

    async fn get_substrate_record(
        &self,
        record_id: &str,
    ) -> phoenix_core::Result<Option<crate::memory_substrate::MemoryRecord>> {
        self.repositories
            .memory
            .get_substrate_record(record_id)
            .await
    }

    async fn list_substrate_records(
        &self,
        workspace: Option<&str>,
        state: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Option<Vec<crate::memory_substrate::MemoryRecord>>> {
        self.repositories
            .memory
            .list_substrate_records(workspace, state, limit)
            .await
    }

    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn MemoryRepository> {
        self.repositories.memory.scoped_to(owner_id)
    }
    async fn insert_memory_record(
        &self,
        row: &crate::MemoryRow,
        index_body: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .insert_memory_record(row, index_body)
            .await
    }
    async fn insert_canonical_memory_row(
        &self,
        row: &crate::MemoryRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .insert_canonical_memory_row(row)
            .await
    }
    async fn list_memory_records(
        &self,
        filter: &crate::MemoryRecordFilter,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MemoryRow>> {
        self.repositories
            .memory
            .list_memory_records(filter, limit)
            .await
    }
    async fn count_memory_records_by_kind(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Vec<(String, usize)>> {
        self.repositories
            .memory
            .count_memory_records_by_kind(scope)
            .await
    }
    async fn count_memory_records(&self, kind: &str, scope: &str) -> phoenix_core::Result<usize> {
        self.repositories
            .memory
            .count_memory_records(kind, scope)
            .await
    }
    async fn oldest_memory_records(
        &self,
        kind: &str,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MemoryRow>> {
        self.repositories
            .memory
            .oldest_memory_records(kind, scope, limit)
            .await
    }
    async fn update_memory_record(
        &self,
        id: &str,
        patch: &crate::MemoryRecordPatch,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .update_memory_record(id, patch)
            .await
    }
    async fn reinforce_memory_record(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.reinforce_memory_record(id).await
    }
    async fn record_procedure_outcome(
        &self,
        id: &str,
        success: bool,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .record_procedure_outcome(id, success)
            .await
    }
    async fn supersede_memory_record(
        &self,
        id: &str,
        superseded_by: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .supersede_memory_record(id, superseded_by)
            .await
    }
    async fn touch_memory_record(&self, id: &str) -> phoenix_core::Result<()> {
        self.repositories.memory.touch_memory_record(id).await
    }
    async fn set_memory_record_embedding(
        &self,
        id: &str,
        embedding: &[f32],
        model: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .set_memory_record_embedding(id, embedding, model)
            .await
    }
    async fn delete_memory_record(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_memory_record(id).await
    }
    async fn search_memory_fts(
        &self,
        match_expression: &str,
        scope: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::LexicalHit>> {
        self.repositories
            .memory
            .search_memory_fts(match_expression, scope, limit)
            .await
    }
    async fn update_memory_fts(&self, record_id: &str, body: &str) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .update_memory_fts(record_id, body)
            .await
    }
    async fn delete_memory_fts(&self, record_id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_memory_fts(record_id).await
    }
    async fn rebuild_memory_fts(&self) -> phoenix_core::Result<usize> {
        self.repositories.memory.rebuild_memory_fts().await
    }
    async fn reindex_memory_record(&self, record_id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .reindex_memory_record(record_id)
            .await
    }
    async fn list_memory_vectors(
        &self,
        scope: Option<&str>,
        kinds: &[String],
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::VectorCandidate>> {
        self.repositories
            .memory
            .list_memory_vectors(scope, kinds, limit)
            .await
    }
    async fn insert_memory_relation(
        &self,
        row: &crate::MemoryRelationRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_memory_relation(row).await
    }
    async fn list_memory_relations(
        &self,
        from_id: &str,
    ) -> phoenix_core::Result<Vec<crate::MemoryRelationRow>> {
        self.repositories
            .memory
            .list_memory_relations(from_id)
            .await
    }
    async fn list_memory_relations_at(
        &self,
        from_id: &str,
        valid_at: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::MemoryRelationRow>> {
        self.repositories
            .memory
            .list_memory_relations_at(from_id, valid_at)
            .await
    }
    async fn upsert_memory_preference(
        &self,
        row: &crate::MemoryPreferenceRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.upsert_memory_preference(row).await
    }
    async fn list_memory_preferences(
        &self,
        scope: &str,
        subject: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::MemoryPreferenceRow>> {
        self.repositories
            .memory
            .list_memory_preferences(scope, subject)
            .await
    }
    async fn delete_memory_preference(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_memory_preference(id).await
    }
    async fn insert_memory_summary(
        &self,
        row: &crate::MemorySummaryRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_memory_summary(row).await
    }
    async fn list_memory_summaries(
        &self,
        scope: &str,
        thread_id: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MemorySummaryRow>> {
        self.repositories
            .memory
            .list_memory_summaries(scope, thread_id, limit)
            .await
    }
    async fn insert_memory_conflict(
        &self,
        row: &crate::MemoryConflictRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_memory_conflict(row).await
    }
    async fn list_memory_conflicts(
        &self,
        scope: &str,
        status: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MemoryConflictRow>> {
        self.repositories
            .memory
            .list_memory_conflicts(scope, status, limit)
            .await
    }
    async fn resolve_memory_conflict(
        &self,
        id: &str,
        status: &str,
        resolution: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .resolve_memory_conflict(id, status, resolution)
            .await
    }
    async fn expire_memory_records(&self) -> phoenix_core::Result<usize> {
        self.repositories.memory.expire_memory_records().await
    }
    async fn get_memory_record_by_key(
        &self,
        scope: &str,
        key: &str,
    ) -> phoenix_core::Result<Option<crate::MemoryRow>> {
        self.repositories
            .memory
            .get_memory_record_by_key(scope, key)
            .await
    }
    async fn memory_health(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<crate::MemoryHealthCounters> {
        self.repositories.memory.memory_health(scope).await
    }
    async fn memory_age_profile(&self, scope: &str) -> phoenix_core::Result<Vec<crate::MemoryAge>> {
        self.repositories.memory.memory_age_profile(scope).await
    }
    async fn memory_capture_profile(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MemoryCapture>> {
        self.repositories
            .memory
            .memory_capture_profile(scope, limit)
            .await
    }
    async fn insert_consolidation_proposal(
        &self,
        row: &crate::ConsolidationProposalRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .insert_consolidation_proposal(row)
            .await
    }
    async fn get_consolidation_proposal(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::ConsolidationProposalRow>> {
        self.repositories
            .memory
            .get_consolidation_proposal(id)
            .await
    }
    async fn list_consolidation_proposals(
        &self,
        scope: &str,
        status: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::ConsolidationProposalRow>> {
        self.repositories
            .memory
            .list_consolidation_proposals(scope, status, limit)
            .await
    }
    async fn resolve_consolidation_proposal(
        &self,
        id: &str,
        status: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .resolve_consolidation_proposal(id, status, note)
            .await
    }
    async fn insert_belief(&self, row: &crate::BeliefRow) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_belief(row).await
    }
    async fn get_belief(&self, id: &str) -> phoenix_core::Result<Option<crate::BeliefRow>> {
        self.repositories.memory.get_belief(id).await
    }
    async fn list_beliefs(
        &self,
        scope: &str,
        subject: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::BeliefRow>> {
        self.repositories
            .memory
            .list_beliefs(scope, subject, limit)
            .await
    }
    async fn list_all_beliefs(&self, limit: usize) -> phoenix_core::Result<Vec<crate::BeliefRow>> {
        self.repositories.memory.list_all_beliefs(limit).await
    }
    async fn revise_belief(
        &self,
        id: &str,
        confidence: f64,
        status: &str,
        evidence: &[String],
        contra_evidence: &[String],
        reason: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .revise_belief(id, confidence, status, evidence, contra_evidence, reason)
            .await
    }
    async fn insert_experience(&self, row: &crate::ExperienceRow) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_experience(row).await
    }
    async fn list_experiences(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::ExperienceRow>> {
        self.repositories
            .memory
            .list_experiences(scope, limit)
            .await
    }
    async fn list_all_experiences(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::ExperienceRow>> {
        self.repositories.memory.list_all_experiences(limit).await
    }
    async fn record_experience_outcome(
        &self,
        id: &str,
        success: bool,
        evidence: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .record_experience_outcome(id, success, evidence)
            .await
    }
    async fn retire_weak_experiences(&self, scope: &str) -> phoenix_core::Result<usize> {
        self.repositories
            .memory
            .retire_weak_experiences(scope)
            .await
    }
    async fn list_procedural(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Vec<crate::ProceduralRow>> {
        self.repositories.memory.list_procedural(scope).await
    }
    async fn list_episodic(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::EpisodicRow>> {
        self.repositories.memory.list_episodic(scope, limit).await
    }
    async fn insert_episodic(&self, row: &crate::EpisodicRow) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_episodic(row).await
    }
    async fn delete_episodic(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_episodic(id).await
    }
    async fn insert_semantic(&self, row: &crate::SemanticRow) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_semantic(row).await
    }
    async fn list_semantic(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::SemanticRow>> {
        self.repositories.memory.list_semantic(scope, limit).await
    }
    async fn update_semantic(
        &self,
        id: &str,
        state: &str,
        confidence: Option<f64>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .update_semantic(id, state, confidence)
            .await
    }
    async fn update_semantic_states(
        &self,
        scope: &str,
        updates: &[(String, String, String, Option<String>)],
        conflicts: &[crate::SemanticConflictRow],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .update_semantic_states(scope, updates, conflicts)
            .await
    }
    async fn list_semantic_conflicts(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::SemanticConflictRow>> {
        self.repositories
            .memory
            .list_semantic_conflicts(scope, limit)
            .await
    }
    async fn delete_semantic(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_semantic(id).await
    }
    async fn insert_procedural(&self, row: &crate::ProceduralRow) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_procedural(row).await
    }
    async fn delete_procedural(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_procedural(id).await
    }
    async fn set_working(
        &self,
        id: &str,
        scope: &str,
        task_id: &str,
        key: &str,
        value: &str,
        expires_at: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .set_working(id, scope, task_id, key, value, expires_at)
            .await
    }
    async fn list_working(&self, scope: &str) -> phoenix_core::Result<Vec<crate::WorkingRow>> {
        self.repositories.memory.list_working(scope).await
    }
    async fn clear_working(&self, scope: &str) -> phoenix_core::Result<usize> {
        self.repositories.memory.clear_working(scope).await
    }
    async fn delete_working(&self, scope: &str, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_working(scope, id).await
    }
    async fn insert_prospective(&self, row: &crate::ProspectiveRow) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_prospective(row).await
    }
    async fn list_prospective(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Vec<crate::ProspectiveRow>> {
        self.repositories.memory.list_prospective(scope).await
    }
    async fn resolve_prospective(&self, id: &str, state: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .resolve_prospective(id, state)
            .await
    }
    async fn cognitive_overview(&self, scope: &str) -> phoenix_core::Result<Vec<(String, usize)>> {
        self.repositories.memory.cognitive_overview(scope).await
    }
    async fn failure_counts(&self) -> phoenix_core::Result<Vec<(String, usize)>> {
        self.repositories.memory.failure_counts().await
    }
    async fn insert_pending_memory_proposal(
        &self,
        row: &crate::PendingMemoryProposalRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .insert_pending_memory_proposal(row)
            .await
    }
    async fn list_pending_memory_proposals(
        &self,
    ) -> phoenix_core::Result<Vec<crate::PendingMemoryProposalRow>> {
        self.repositories
            .memory
            .list_pending_memory_proposals()
            .await
    }
    async fn get_pending_memory_proposal(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::PendingMemoryProposalRow>> {
        self.repositories
            .memory
            .get_pending_memory_proposal(id)
            .await
    }
    async fn reject_pending_memory_proposal(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .reject_pending_memory_proposal(id)
            .await
    }
    async fn search_memory(
        &self,
        query: &str,
        scope: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MemoryRow>> {
        self.repositories
            .memory
            .search_memory(query, scope, limit)
            .await
    }
    async fn get_memory(&self, id: &str) -> phoenix_core::Result<Option<crate::MemoryRow>> {
        self.repositories.memory.get_memory(id).await
    }
    async fn search_memory_terms(
        &self,
        terms: &[String],
        scope: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MemoryRow>> {
        self.repositories
            .memory
            .search_memory_terms(terms, scope, limit)
            .await
    }
    async fn native_memory_recall(
        &self,
        query: &str,
        scope: Option<&str>,
        embedding: Option<&[f32]>,
        candidate_limit: usize,
    ) -> phoenix_core::Result<Option<Vec<crate::NativeMemoryHit>>> {
        self.repositories
            .memory
            .native_memory_recall(query, scope, embedding, candidate_limit)
            .await
    }
    fn has_native_memory_recall(&self) -> bool {
        self.repositories.memory.has_native_memory_recall()
    }
    async fn prune_expired_memories(&self) -> phoenix_core::Result<usize> {
        self.repositories.memory.prune_expired_memories().await
    }
    async fn prune_duplicate_memories(&self) -> phoenix_core::Result<usize> {
        self.repositories.memory.prune_duplicate_memories().await
    }
    async fn journal_recall(
        &self,
        scope: &str,
        query: &str,
        tiers: &[String],
        hits: &[String],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .journal_recall(scope, query, tiers, hits)
            .await
    }
    async fn journal_consolidation(
        &self,
        scope: &str,
        from_tier: &str,
        to_tier: &str,
        moved: usize,
        identifiers: &[String],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .journal_consolidation(scope, from_tier, to_tier, moved, identifiers)
            .await
    }
}

#[async_trait::async_trait]
impl crate::ModRepository for Store {
    async fn upsert_rule(
        &self,
        id: &str,
        name: &str,
        origin: &str,
        position: i64,
        command_pattern: &str,
        argument_contains: Option<&str>,
        action: &str,
        reason: &str,
    ) -> phoenix_core::Result<crate::mods::ModRule> {
        self.repositories
            .mods
            .upsert_rule(
                id,
                name,
                origin,
                position,
                command_pattern,
                argument_contains,
                action,
                reason,
            )
            .await
    }
    async fn list_rules(
        &self,
        enabled_only: bool,
    ) -> phoenix_core::Result<Vec<crate::mods::ModRule>> {
        self.repositories.mods.list_rules(enabled_only).await
    }
    async fn remove_rule(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.mods.remove_rule(id).await
    }
    async fn enqueue_hold(
        &self,
        command: &str,
        arguments: &str,
        rule_id: &str,
        reason: &str,
    ) -> phoenix_core::Result<crate::mods::ModHold> {
        self.repositories
            .mods
            .enqueue_hold(command, arguments, rule_id, reason)
            .await
    }
    async fn list_holds(
        &self,
        state: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::mods::ModHold>> {
        self.repositories.mods.list_holds(state, limit).await
    }
    async fn resolve_hold(
        &self,
        id: &str,
        resolved_by: &str,
        decision: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<Option<crate::mods::ModHold>> {
        self.repositories
            .mods
            .resolve_hold(id, resolved_by, decision, note)
            .await
    }
    async fn record_audit(
        &self,
        command: &str,
        decision: &str,
        rule_id: Option<&str>,
        reason: &str,
        actor: &str,
    ) -> phoenix_core::Result<crate::mods::ModAuditEntry> {
        self.repositories
            .mods
            .record_audit(command, decision, rule_id, reason, actor)
            .await
    }
    async fn list_audit(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::mods::ModAuditEntry>> {
        self.repositories.mods.list_audit(limit).await
    }
}

#[async_trait::async_trait]
impl crate::NotificationRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn NotificationRepository> {
        self.repositories.notifications.scoped_to(owner_id)
    }
    async fn insert_notification(&self, row: &crate::NotificationRow) -> phoenix_core::Result<()> {
        self.repositories
            .notifications
            .insert_notification(row)
            .await
    }
    async fn list_notifications(
        &self,
        state: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::NotificationRow>> {
        self.repositories
            .notifications
            .list_notifications(state, limit)
            .await
    }
    async fn read_notification(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.notifications.read_notification(id).await
    }
    async fn read_all_notifications(&self) -> phoenix_core::Result<usize> {
        self.repositories
            .notifications
            .read_all_notifications()
            .await
    }
    async fn count_unread_notifications(&self) -> phoenix_core::Result<usize> {
        self.repositories
            .notifications
            .count_unread_notifications()
            .await
    }
    async fn list_notification_preferences(
        &self,
    ) -> phoenix_core::Result<Vec<crate::NotificationPreferenceRow>> {
        self.repositories
            .notifications
            .list_notification_preferences()
            .await
    }
    async fn set_notification_preference(
        &self,
        kind: &str,
        enabled: bool,
        channel: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .notifications
            .set_notification_preference(kind, enabled, channel)
            .await
    }
}

#[async_trait::async_trait]
impl crate::OperationsRepository for Store {
    async fn list_benchmark_results(
        &self,
        suite: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::BenchmarkResultRow>> {
        self.repositories
            .operations
            .list_benchmark_results(suite, limit)
            .await
    }
    async fn insert_benchmark_result(
        &self,
        row: &crate::BenchmarkResultRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .operations
            .insert_benchmark_result(row)
            .await
    }
    async fn list_credential_requests(
        &self,
    ) -> phoenix_core::Result<Vec<crate::CredentialRequestRow>> {
        self.repositories
            .operations
            .list_credential_requests()
            .await
    }
    async fn insert_credential_request(
        &self,
        row: &crate::CredentialRequestRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .operations
            .insert_credential_request(row)
            .await
    }
    async fn resolve_credential_request(
        &self,
        id: &str,
        state: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .operations
            .resolve_credential_request(id, state)
            .await
    }
    async fn list_rsi_predictions(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::RecordedPrediction>> {
        self.repositories
            .operations
            .list_rsi_predictions(limit)
            .await
    }
    async fn record_rsi_prediction(
        &self,
        predicted: f64,
        run_id: Option<phoenix_core::RunId>,
    ) -> phoenix_core::Result<crate::RecordedPrediction> {
        self.repositories
            .operations
            .record_rsi_prediction(predicted, run_id)
            .await
    }
    async fn resolve_rsi_prediction(&self, id: &str, outcome: bool) -> phoenix_core::Result<bool> {
        self.repositories
            .operations
            .resolve_rsi_prediction(id, outcome)
            .await
    }
}

#[async_trait::async_trait]
impl crate::OvernightRunRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn OvernightRunRepository> {
        self.repositories.overnight_runs.scoped_to(owner_id)
    }
    async fn register(
        &self,
        run_id: &str,
        goal_id: Option<&str>,
        budget: &crate::overnight::RunBudget,
    ) -> phoenix_core::Result<crate::overnight::BackgroundRun> {
        self.repositories
            .overnight_runs
            .register(run_id, goal_id, budget)
            .await
    }
    async fn set_state(
        &self,
        background_run_id: &str,
        state: crate::overnight::RunControlState,
    ) -> phoenix_core::Result<crate::overnight::BackgroundRun> {
        self.repositories
            .overnight_runs
            .set_state(background_run_id, state)
            .await
    }
    async fn report_progress(
        &self,
        background_run_id: &str,
        steps: i64,
        tokens: i64,
        cost_micros: i64,
        message: Option<&str>,
    ) -> phoenix_core::Result<crate::overnight::ProgressReport> {
        self.repositories
            .overnight_runs
            .report_progress(background_run_id, steps, tokens, cost_micros, message)
            .await
    }
    async fn enforce_budget(
        &self,
        background_run_id: &str,
    ) -> phoenix_core::Result<Option<crate::overnight::RunControlState>> {
        self.repositories
            .overnight_runs
            .enforce_budget(background_run_id)
            .await
    }
    async fn get(
        &self,
        background_run_id: &str,
    ) -> phoenix_core::Result<Option<crate::overnight::BackgroundRun>> {
        self.repositories
            .overnight_runs
            .get(background_run_id)
            .await
    }
    async fn progress(
        &self,
        background_run_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::overnight::ProgressReport>> {
        self.repositories
            .overnight_runs
            .progress(background_run_id, limit)
            .await
    }
}

#[async_trait::async_trait]
impl crate::OwnershipRepository for Store {
    async fn resource_owner(
        &self,
        resource: crate::ownership::OwnedResource,
        id: &str,
    ) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .ownership
            .resource_owner(resource, id)
            .await
    }
    async fn check_ownership(
        &self,
        resource: crate::ownership::OwnedResource,
        id: &str,
        principal: &phoenix_security::identity::Principal,
    ) -> phoenix_core::Result<crate::ownership::Ownership> {
        self.repositories
            .ownership
            .check_ownership(resource, id, principal)
            .await
    }
    async fn set_resource_owner(
        &self,
        resource: crate::ownership::OwnedResource,
        id: &str,
        owner: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .ownership
            .set_resource_owner(resource, id, owner)
            .await
    }
    async fn claim_legacy_rows(
        &self,
        owner: phoenix_security::identity::UserId,
    ) -> phoenix_core::Result<Vec<(crate::ownership::OwnedResource, usize)>> {
        self.repositories.ownership.claim_legacy_rows(owner).await
    }
    async fn count_legacy_rows(&self) -> phoenix_core::Result<usize> {
        self.repositories.ownership.count_legacy_rows().await
    }
    async fn list_owned_ids(
        &self,
        resource: crate::ownership::OwnedResource,
        owner: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<String>> {
        self.repositories
            .ownership
            .list_owned_ids(resource, owner, limit)
            .await
    }
}

#[async_trait::async_trait]
impl crate::PeerRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn PeerRepository> {
        self.repositories.peers.scoped_to(owner_id)
    }
    async fn upsert_peer_identity(
        &self,
        fingerprint: &str,
        name: &str,
        addresses: &[String],
    ) -> phoenix_core::Result<crate::peers::PeerIdentityRow> {
        self.repositories
            .peers
            .upsert_peer_identity(fingerprint, name, addresses)
            .await
    }
    async fn peer_identity(
        &self,
        fingerprint: &str,
    ) -> phoenix_core::Result<Option<crate::peers::PeerIdentityRow>> {
        self.repositories.peers.peer_identity(fingerprint).await
    }
    async fn ensure_local_peer_identity(
        &self,
        _name: &str,
        _addresses: &[String],
    ) -> phoenix_core::Result<crate::peers::PeerIdentityRow> {
        self.repositories
            .peers
            .ensure_local_peer_identity(_name, _addresses)
            .await
    }
    async fn list_peer_identities(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::peers::PeerIdentityRow>> {
        self.repositories.peers.list_peer_identities(limit).await
    }
    async fn create_peer_invite(
        &self,
        suggested_name: &str,
        created_by: Option<&str>,
        ttl_secs: i64,
    ) -> phoenix_core::Result<crate::peers::PeerInviteRow> {
        self.repositories
            .peers
            .create_peer_invite(suggested_name, created_by, ttl_secs)
            .await
    }
    async fn latest_open_peer_invite(
        &self,
    ) -> phoenix_core::Result<Option<crate::peers::PeerInviteRow>> {
        self.repositories.peers.latest_open_peer_invite().await
    }
    async fn peer_invite_by_code(
        &self,
        code: &str,
    ) -> phoenix_core::Result<Option<crate::peers::PeerInviteRow>> {
        self.repositories.peers.peer_invite_by_code(code).await
    }
    async fn rotate_peer_invite(
        &self,
        _suggested_name: &str,
        _created_by: Option<&str>,
        _ttl_secs: i64,
    ) -> phoenix_core::Result<crate::peers::PeerInviteRow> {
        self.repositories
            .peers
            .rotate_peer_invite(_suggested_name, _created_by, _ttl_secs)
            .await
    }
    async fn accept_peer_invite(
        &self,
        code: &str,
        peer_id: &str,
        peer_name: &str,
    ) -> phoenix_core::Result<(crate::peers::PeerInviteRow, crate::peers::PeerPairingRow)> {
        self.repositories
            .peers
            .accept_peer_invite(code, peer_id, peer_name)
            .await
    }
    async fn accept_peer_invite_with_identity(
        &self,
        code: &str,
        peer_id: &str,
        peer_name: &str,
        addresses: &[String],
        inbound_token: &str,
    ) -> phoenix_core::Result<(crate::peers::PeerInviteRow, crate::peers::PeerPairingRow)> {
        self.repositories
            .peers
            .accept_peer_invite_with_identity(code, peer_id, peer_name, addresses, inbound_token)
            .await
    }
    async fn pair_with_peer(
        &self,
        peer_id: &str,
        scope: &str,
        hide_from_ui: bool,
    ) -> phoenix_core::Result<crate::peers::PeerPairingRow> {
        self.repositories
            .peers
            .pair_with_peer(peer_id, scope, hide_from_ui)
            .await
    }
    async fn establish_outbound_pairing(
        &self,
        peer_id: &str,
        peer_name: &str,
        addresses: &[String],
        scope: &str,
        hide_from_ui: bool,
        bearer: &str,
        conversation_owner: &str,
    ) -> phoenix_core::Result<crate::peers::PeerPairingRow> {
        self.repositories
            .peers
            .establish_outbound_pairing(
                peer_id,
                peer_name,
                addresses,
                scope,
                hide_from_ui,
                bearer,
                conversation_owner,
            )
            .await
    }
    async fn peer_pairing(
        &self,
        peer_id: &str,
    ) -> phoenix_core::Result<Option<crate::peers::PeerPairingRow>> {
        self.repositories.peers.peer_pairing(peer_id).await
    }
    async fn list_peer_pairings(&self) -> phoenix_core::Result<Vec<crate::peers::PeerPairingRow>> {
        self.repositories.peers.list_peer_pairings().await
    }
    async fn revoke_peer_pairing(&self, peer_id: &str) -> phoenix_core::Result<bool> {
        self.repositories.peers.revoke_peer_pairing(peer_id).await
    }
    async fn bind_peer_inbound_token(
        &self,
        _peer_id: &str,
        _token: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .peers
            .bind_peer_inbound_token(_peer_id, _token)
            .await
    }
    async fn peer_for_inbound_token(&self, _token: &str) -> phoenix_core::Result<Option<String>> {
        self.repositories.peers.peer_for_inbound_token(_token).await
    }
    async fn peer_outbound_token(&self, _peer_id: &str) -> phoenix_core::Result<Option<String>> {
        self.repositories.peers.peer_outbound_token(_peer_id).await
    }
    async fn peer_conversation_owner(
        &self,
        _peer_id: &str,
    ) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .peers
            .peer_conversation_owner(_peer_id)
            .await
    }
    async fn bind_peer_conversation_owner(
        &self,
        _peer_id: &str,
        _owner_id: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .peers
            .bind_peer_conversation_owner(_peer_id, _owner_id)
            .await
    }
    async fn record_peer_receipt(
        &self,
        message_id: &str,
        to_peer_id: &str,
        state: &str,
        detail: Option<&str>,
    ) -> phoenix_core::Result<crate::peers::PeerReceiptRow> {
        self.repositories
            .peers
            .record_peer_receipt(message_id, to_peer_id, state, detail)
            .await
    }
    async fn peer_receipt(
        &self,
        message_id: &str,
        to_peer_id: &str,
    ) -> phoenix_core::Result<Option<crate::peers::PeerReceiptRow>> {
        self.repositories
            .peers
            .peer_receipt(message_id, to_peer_id)
            .await
    }
}

#[async_trait::async_trait]
impl crate::PlanEvolutionRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn PlanEvolutionRepository> {
        self.repositories.plan_evolution.scoped_to(owner_id)
    }
    async fn propose_revision(
        &self,
        goal_id: &str,
        parent_revision_id: Option<&str>,
        changes: &crate::plan_evolution::PlanChangeSet,
    ) -> phoenix_core::Result<crate::plan_evolution::PlanRevision> {
        self.repositories
            .plan_evolution
            .propose_revision(goal_id, parent_revision_id, changes)
            .await
    }
    async fn apply_revision(
        &self,
        revision_id: &str,
    ) -> phoenix_core::Result<crate::plan_evolution::PlanRevision> {
        self.repositories
            .plan_evolution
            .apply_revision(revision_id)
            .await
    }
    async fn reject_revision(
        &self,
        revision_id: &str,
        reason: Option<&str>,
    ) -> phoenix_core::Result<crate::plan_evolution::PlanRevision> {
        self.repositories
            .plan_evolution
            .reject_revision(revision_id, reason)
            .await
    }
    async fn get_revision(
        &self,
        revision_id: &str,
    ) -> phoenix_core::Result<Option<crate::plan_evolution::PlanRevision>> {
        self.repositories
            .plan_evolution
            .get_revision(revision_id)
            .await
    }
    async fn list_revisions(
        &self,
        goal_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::plan_evolution::PlanRevision>> {
        self.repositories
            .plan_evolution
            .list_revisions(goal_id, limit)
            .await
    }
    async fn history(
        &self,
        goal_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::plan_evolution::PlanRevision>> {
        self.repositories
            .plan_evolution
            .history(goal_id, limit)
            .await
    }
}

#[async_trait::async_trait]
impl crate::ProactiveCandidateRepository for Store {
    async fn upsert(
        &self,
        input: &crate::proactive_candidates::ProactiveCandidateInput,
    ) -> phoenix_core::Result<crate::proactive_candidates::ProactiveCandidateUpsert> {
        self.repositories.proactive_candidates.upsert(input).await
    }
    async fn list(
        &self,
        owner_id: &str,
        status: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::proactive_candidates::ProactiveCandidate>> {
        self.repositories
            .proactive_candidates
            .list(owner_id, status, limit)
            .await
    }
    async fn get(
        &self,
        owner_id: &str,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::proactive_candidates::ProactiveCandidate>> {
        self.repositories
            .proactive_candidates
            .get(owner_id, id)
            .await
    }
    async fn decide(
        &self,
        owner_id: &str,
        id: &str,
        decision: crate::proactive_candidates::ProactiveCandidateDecision,
        reason: Option<&str>,
        snoozed_until: Option<&str>,
    ) -> phoenix_core::Result<Option<crate::proactive_candidates::ProactiveCandidate>> {
        self.repositories
            .proactive_candidates
            .decide(owner_id, id, decision, reason, snoozed_until)
            .await
    }
    async fn reserve_goal(
        &self,
        owner_id: &str,
        id: &str,
    ) -> phoenix_core::Result<
        Option<(
            crate::proactive_candidates::ProactiveCandidate,
            String,
            bool,
        )>,
    > {
        self.repositories
            .proactive_candidates
            .reserve_goal(owner_id, id)
            .await
    }
    async fn events(
        &self,
        owner_id: &str,
        candidate_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::proactive_candidates::ProactiveCandidateEvent>> {
        self.repositories
            .proactive_candidates
            .events(owner_id, candidate_id, limit)
            .await
    }
    async fn enqueue_signal(
        &self,
        input: &crate::proactive_candidates::ProactiveCandidateInput,
    ) -> phoenix_core::Result<crate::proactive_candidates::ProactiveSignalReceipt> {
        self.repositories
            .proactive_candidates
            .enqueue_signal(input)
            .await
    }
    async fn list_signals(
        &self,
        owner_id: &str,
        status: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::proactive_candidates::ProactiveSignalReceipt>> {
        self.repositories
            .proactive_candidates
            .list_signals(owner_id, status, limit)
            .await
    }
    async fn get_signal(
        &self,
        owner_id: &str,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::proactive_candidates::ProactiveSignalReceipt>> {
        self.repositories
            .proactive_candidates
            .get_signal(owner_id, id)
            .await
    }
    async fn retry_signal(
        &self,
        owner_id: &str,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::proactive_candidates::ProactiveSignalReceipt>> {
        self.repositories
            .proactive_candidates
            .retry_signal(owner_id, id)
            .await
    }
    async fn signal_events(
        &self,
        owner_id: &str,
        id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::proactive_candidates::ProactiveSignalEvent>> {
        self.repositories
            .proactive_candidates
            .signal_events(owner_id, id, limit)
            .await
    }
    async fn reconcile_candidates(
        &self,
    ) -> phoenix_core::Result<crate::proactive_candidates::ProactiveReconciliationReport> {
        self.repositories
            .proactive_candidates
            .reconcile_candidates()
            .await
    }
    async fn notification_preferences(
        &self,
        owner_id: &str,
    ) -> phoenix_core::Result<crate::proactive_candidates::ProactiveNotificationPreferences> {
        self.repositories
            .proactive_candidates
            .notification_preferences(owner_id)
            .await
    }
    async fn set_notification_preferences(
        &self,
        preferences: &crate::proactive_candidates::ProactiveNotificationPreferences,
    ) -> phoenix_core::Result<crate::proactive_candidates::ProactiveNotificationPreferences> {
        self.repositories
            .proactive_candidates
            .set_notification_preferences(preferences)
            .await
    }
    async fn enqueue_candidate_notifications(&self, limit: usize) -> phoenix_core::Result<usize> {
        self.repositories
            .proactive_candidates
            .enqueue_candidate_notifications(limit)
            .await
    }
    async fn list_notification_receipts(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::proactive_candidates::ProactiveNotificationReceipt>> {
        self.repositories
            .proactive_candidates
            .list_notification_receipts(owner_id, limit)
            .await
    }
    async fn claim_notification(
        &self,
        owner_id: &str,
    ) -> phoenix_core::Result<Option<crate::proactive_candidates::ProactiveNotificationReceipt>>
    {
        self.repositories
            .proactive_candidates
            .claim_notification(owner_id)
            .await
    }
    async fn complete_notification(
        &self,
        owner_id: &str,
        id: &str,
        delivered: bool,
        error: Option<&str>,
    ) -> phoenix_core::Result<Option<crate::proactive_candidates::ProactiveNotificationReceipt>>
    {
        self.repositories
            .proactive_candidates
            .complete_notification(owner_id, id, delivered, error)
            .await
    }
    async fn approve_plan(
        &self,
        owner_id: &str,
        candidate_id: &str,
        goal_id: &str,
        plan_digest: &str,
    ) -> phoenix_core::Result<crate::proactive_candidates::ProactivePlanApproval> {
        self.repositories
            .proactive_candidates
            .approve_plan(owner_id, candidate_id, goal_id, plan_digest)
            .await
    }
    async fn current_plan_digest(
        &self,
        owner_id: &str,
        candidate_id: &str,
        goal_id: &str,
    ) -> phoenix_core::Result<String> {
        self.repositories
            .proactive_candidates
            .current_plan_digest(owner_id, candidate_id, goal_id)
            .await
    }
    async fn activate_approved_plan(
        &self,
        owner_id: &str,
        candidate_id: &str,
        goal_id: &str,
        plan_digest: &str,
    ) -> phoenix_core::Result<crate::proactive_candidates::ProactivePlanApproval> {
        self.repositories
            .proactive_candidates
            .activate_approved_plan(owner_id, candidate_id, goal_id, plan_digest)
            .await
    }
    async fn goal_events(
        &self,
        _owner_id: &str,
        _goal_id: &str,
        _limit: usize,
    ) -> phoenix_core::Result<Vec<crate::proactive_candidates::ProactiveGoalEvent>> {
        self.repositories
            .proactive_candidates
            .goal_events(_owner_id, _goal_id, _limit)
            .await
    }
    async fn metrics(
        &self,
        _owner_id: &str,
    ) -> phoenix_core::Result<crate::proactive_candidates::ProactiveMetrics> {
        self.repositories
            .proactive_candidates
            .metrics(_owner_id)
            .await
    }
    async fn record_outcome(
        &self,
        _owner_id: &str,
        _candidate_id: &str,
        _input: &crate::proactive_candidates::ProactiveOutcomeInput,
    ) -> phoenix_core::Result<Option<crate::proactive_candidates::ProactiveOutcome>> {
        self.repositories
            .proactive_candidates
            .record_outcome(_owner_id, _candidate_id, _input)
            .await
    }
    async fn outcomes(
        &self,
        _owner_id: &str,
        _candidate_id: &str,
        _limit: usize,
    ) -> phoenix_core::Result<Vec<crate::proactive_candidates::ProactiveOutcome>> {
        self.repositories
            .proactive_candidates
            .outcomes(_owner_id, _candidate_id, _limit)
            .await
    }
    async fn process_pending_signals(&self, limit: usize) -> phoenix_core::Result<usize> {
        self.repositories
            .proactive_candidates
            .process_pending_signals(limit)
            .await
    }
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

#[async_trait::async_trait]
impl crate::ProviderDiagnosticsRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn ProviderDiagnosticsRepository> {
        self.repositories.provider_diagnostics.scoped_to(owner_id)
    }
    async fn record(
        &self,
        provider: &str,
        model: &str,
        failure_class: Option<crate::provider_diagnostics::FailureClass>,
        status: Option<i64>,
        latency_ms: i64,
        attempt: i64,
        recovered: bool,
        detail: Option<&str>,
    ) -> phoenix_core::Result<crate::provider_diagnostics::ProviderDiagnostic> {
        self.repositories
            .provider_diagnostics
            .record(
                provider,
                model,
                failure_class,
                status,
                latency_ms,
                attempt,
                recovered,
                detail,
            )
            .await
    }
    async fn set_route(
        &self,
        capability: &str,
        providers: &[String],
        max_attempts: i64,
    ) -> phoenix_core::Result<crate::provider_diagnostics::ProviderRoute> {
        self.repositories
            .provider_diagnostics
            .set_route(capability, providers, max_attempts)
            .await
    }
    async fn get_route(
        &self,
        capability: &str,
    ) -> phoenix_core::Result<Option<crate::provider_diagnostics::ProviderRoute>> {
        self.repositories
            .provider_diagnostics
            .get_route(capability)
            .await
    }
    async fn next_provider(
        &self,
        capability: &str,
        failed_provider: &str,
        failure_class: crate::provider_diagnostics::FailureClass,
    ) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .provider_diagnostics
            .next_provider(capability, failed_provider, failure_class)
            .await
    }
    async fn recent(
        &self,
        provider: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::provider_diagnostics::ProviderDiagnostic>> {
        self.repositories
            .provider_diagnostics
            .recent(provider, limit)
            .await
    }
}

#[async_trait::async_trait]
impl crate::RepairRepository for Store {
    async fn record_attempt(
        &self,
        loop_id: &str,
        iteration: i64,
        command: &str,
        outcome: &str,
        failure_class: Option<&str>,
        detail: &str,
    ) -> phoenix_core::Result<crate::RepairAttempt> {
        self.repositories
            .repair
            .record_attempt(loop_id, iteration, command, outcome, failure_class, detail)
            .await
    }
    async fn list_attempts(
        &self,
        loop_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::RepairAttempt>> {
        self.repositories.repair.list_attempts(loop_id, limit).await
    }
    async fn open_handoff(
        &self,
        loop_id: &str,
        reason: &str,
        summary: &str,
        attempts: i64,
    ) -> phoenix_core::Result<crate::RepairHandoff> {
        self.repositories
            .repair
            .open_handoff(loop_id, reason, summary, attempts)
            .await
    }
    async fn list_handoffs(
        &self,
        state_filter: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::RepairHandoff>> {
        self.repositories
            .repair
            .list_handoffs(state_filter, limit)
            .await
    }
    async fn resolve_handoff(
        &self,
        id: &str,
        owner_id: &str,
        resolution: &str,
    ) -> phoenix_core::Result<Option<crate::RepairHandoff>> {
        self.repositories
            .repair
            .resolve_handoff(id, owner_id, resolution)
            .await
    }
}

#[async_trait::async_trait]
impl crate::RoutingRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn RoutingRepository> {
        self.repositories.routing.scoped_to(owner_id)
    }
    async fn record_routing_decision(
        &self,
        decision: crate::RoutingDecision,
    ) -> phoenix_core::Result<String> {
        self.repositories
            .routing
            .record_routing_decision(decision)
            .await
    }
    async fn list_routing_decisions(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::RoutingDecisionRow>> {
        self.repositories
            .routing
            .list_routing_decisions(limit)
            .await
    }
}

#[async_trait::async_trait]
impl crate::RunRecoveryRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn RunRecoveryRepository> {
        self.repositories.run_recovery.scoped_to(owner_id)
    }
    async fn begin(
        &self,
        run_id: &str,
        checkpoint_id: Option<&str>,
    ) -> phoenix_core::Result<crate::run_recovery::RunRecovery> {
        self.repositories
            .run_recovery
            .begin(run_id, checkpoint_id)
            .await
    }
    async fn set_status(
        &self,
        recovery_id: &str,
        status: crate::run_recovery::RecoveryStatus,
        note: Option<&str>,
    ) -> phoenix_core::Result<crate::run_recovery::RunRecovery> {
        self.repositories
            .run_recovery
            .set_status(recovery_id, status, note)
            .await
    }
    async fn record_ambiguous(
        &self,
        run_id: &str,
        tool: &str,
        call_id: &str,
        observed: &str,
    ) -> phoenix_core::Result<crate::run_recovery::AmbiguousOutcome> {
        self.repositories
            .run_recovery
            .record_ambiguous(run_id, tool, call_id, observed)
            .await
    }
    async fn resolve_ambiguous(
        &self,
        outcome_id: &str,
        resolution: &str,
    ) -> phoenix_core::Result<crate::run_recovery::AmbiguousOutcome> {
        self.repositories
            .run_recovery
            .resolve_ambiguous(outcome_id, resolution)
            .await
    }
    async fn latest(
        &self,
        run_id: &str,
    ) -> phoenix_core::Result<Option<crate::run_recovery::RunRecovery>> {
        self.repositories.run_recovery.latest(run_id).await
    }
    async fn pending_ambiguous(
        &self,
        run_id: &str,
    ) -> phoenix_core::Result<Vec<crate::run_recovery::AmbiguousOutcome>> {
        self.repositories
            .run_recovery
            .pending_ambiguous(run_id)
            .await
    }
}

#[async_trait::async_trait]
impl crate::RunRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn RunRepository> {
        self.repositories.runs.scoped_to(owner_id)
    }
    async fn recover_in_flight_runs(&self) -> phoenix_core::Result<crate::RunRecoverySummary> {
        self.repositories.runs.recover_in_flight_runs().await
    }
    async fn create_run_with_parent(
        &self,
        id: phoenix_core::RunId,
        thread_id: phoenix_core::ThreadId,
        input: &str,
        parent_run_id: Option<phoenix_core::RunId>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .runs
            .create_run_with_parent(id, thread_id, input, parent_run_id)
            .await
    }
    async fn get_run(
        &self,
        id: phoenix_core::RunId,
    ) -> phoenix_core::Result<Option<crate::RunRow>> {
        self.repositories.runs.get_run(id).await
    }
    async fn list_runs(&self, limit: usize) -> phoenix_core::Result<Vec<crate::RunRow>> {
        self.repositories.runs.list_runs(limit).await
    }
    async fn list_runs_for_thread(
        &self,
        thread_id: phoenix_core::ThreadId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::RunRow>> {
        self.repositories
            .runs
            .list_runs_for_thread(thread_id, limit)
            .await
    }
    async fn list_active_runs(&self) -> phoenix_core::Result<Vec<crate::RunRow>> {
        self.repositories.runs.list_active_runs().await
    }
    async fn count_run_outcomes(&self) -> phoenix_core::Result<(i64, i64)> {
        self.repositories.runs.count_run_outcomes().await
    }
    async fn set_run_agent(
        &self,
        id: phoenix_core::RunId,
        agent_id: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories.runs.set_run_agent(id, agent_id).await
    }
    async fn set_run_model(
        &self,
        id: phoenix_core::RunId,
        model: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories.runs.set_run_model(id, model).await
    }
    async fn classify_run_failure(
        &self,
        id: phoenix_core::RunId,
        class: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories.runs.classify_run_failure(id, class).await
    }
    async fn transition_state(
        &self,
        id: phoenix_core::RunId,
        next_state: phoenix_core::RunState,
        error: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .runs
            .transition_state(id, next_state, error)
            .await
    }
    async fn complete_run_with_output(
        &self,
        id: phoenix_core::RunId,
        output: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .runs
            .complete_run_with_output(id, output)
            .await
    }
    async fn request_run_cancellation(&self, id: phoenix_core::RunId) -> phoenix_core::Result<()> {
        self.repositories.runs.request_run_cancellation(id).await
    }
    async fn append_event(&self, event: &crate::EventRow) -> phoenix_core::Result<i64> {
        self.repositories.runs.append_event(event).await
    }
    async fn list_events_after(
        &self,
        id: phoenix_core::RunId,
        after_seq: i64,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::EventRow>> {
        self.repositories
            .runs
            .list_events_after(id, after_seq, limit)
            .await
    }
    async fn latest_event_seq(&self, id: phoenix_core::RunId) -> phoenix_core::Result<i64> {
        self.repositories.runs.latest_event_seq(id).await
    }
    async fn latest_event_kind(
        &self,
        id: phoenix_core::RunId,
        kind: &str,
    ) -> phoenix_core::Result<Option<crate::EventRow>> {
        self.repositories.runs.latest_event_kind(id, kind).await
    }
    async fn list_child_run_activity(
        &self,
        id: phoenix_core::RunId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::ChildRunActivity>> {
        self.repositories
            .runs
            .list_child_run_activity(id, limit)
            .await
    }
    async fn list_child_run_activity_page(
        &self,
        id: phoenix_core::RunId,
        after: Option<(&str, &str)>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::ChildRunActivity>> {
        self.repositories
            .runs
            .list_child_run_activity_page(id, after, limit)
            .await
    }
    async fn subtree_tool_call_count(&self, id: phoenix_core::RunId) -> phoenix_core::Result<u64> {
        self.repositories.runs.subtree_tool_call_count(id).await
    }
    async fn append_agent_progress(
        &self,
        id: phoenix_core::RunId,
        note: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories.runs.append_agent_progress(id, note).await
    }
    async fn append_agent_heartbeat(
        &self,
        id: phoenix_core::RunId,
        note: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .runs
            .append_agent_heartbeat(id, note)
            .await
    }
}

#[async_trait::async_trait]
impl crate::ScheduledJobRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn crate::ScheduledJobRepository> {
        self.repositories.scheduled_jobs.scoped_to(owner_id)
    }

    async fn create_scheduled_job(
        &self,
        job: &crate::scheduled::NewScheduledJob,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .scheduled_jobs
            .create_scheduled_job(job)
            .await
    }
    async fn list_scheduled_jobs(
        &self,
    ) -> phoenix_core::Result<Vec<crate::scheduled::ScheduledJob>> {
        self.repositories.scheduled_jobs.list_scheduled_jobs().await
    }
    async fn get_scheduled_job(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::scheduled::ScheduledJob>> {
        self.repositories.scheduled_jobs.get_scheduled_job(id).await
    }
    async fn set_scheduled_job_state(
        &self,
        id: &str,
        state: crate::scheduled::JobState,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .scheduled_jobs
            .set_scheduled_job_state(id, state)
            .await
    }
    async fn queue_scheduled_job_now(&self, id: &str, now: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .scheduled_jobs
            .queue_scheduled_job_now(id, now)
            .await
    }
    async fn remove_scheduled_job(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .scheduled_jobs
            .remove_scheduled_job(id)
            .await
    }
    async fn claim_due_occurrence(
        &self,
        job_id: &str,
        now: &str,
        next_run_at: Option<&str>,
    ) -> phoenix_core::Result<Option<crate::scheduled::ClaimedOccurrence>> {
        self.repositories
            .scheduled_jobs
            .claim_due_occurrence(job_id, now, next_run_at)
            .await
    }
    async fn finish_scheduled_run(
        &self,
        job_id: &str,
        instant: &str,
        status: &str,
        run_id: Option<&str>,
        detail: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .scheduled_jobs
            .finish_scheduled_run(job_id, instant, status, run_id, detail)
            .await
    }
    async fn interrupt_stale_scheduled_runs(
        &self,
        older_than: &str,
        detail: &str,
    ) -> phoenix_core::Result<usize> {
        self.repositories
            .scheduled_jobs
            .interrupt_stale_scheduled_runs(older_than, detail)
            .await
    }
    async fn list_scheduled_runs(
        &self,
        job_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::scheduled::ScheduledRun>> {
        self.repositories
            .scheduled_jobs
            .list_scheduled_runs(job_id, limit)
            .await
    }
}

#[async_trait::async_trait]
impl crate::ScopeRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn ScopeRepository> {
        self.repositories.scopes.scoped_to(owner_id)
    }
    async fn grant(
        &self,
        scope_id: &str,
        kind: &str,
        target: &str,
        access: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<crate::scope::ScopeGrant> {
        self.repositories
            .scopes
            .grant(scope_id, kind, target, access, note)
            .await
    }
    async fn revoke(&self, grant_id: &str) -> phoenix_core::Result<()> {
        self.repositories.scopes.revoke(grant_id).await
    }
    async fn list_grants(
        &self,
        scope_id: &str,
    ) -> phoenix_core::Result<Vec<crate::scope::ScopeGrant>> {
        self.repositories.scopes.list_grants(scope_id).await
    }
    async fn check_path(
        &self,
        scope_id: &str,
        path: &str,
        access: &str,
    ) -> std::result::Result<crate::scope::ScopeGrant, crate::scope::ScopeViolation> {
        self.repositories
            .scopes
            .check_path(scope_id, path, access)
            .await
    }
    async fn check_external(
        &self,
        scope_id: &str,
        target: &str,
        access: &str,
    ) -> std::result::Result<crate::scope::ScopeGrant, crate::scope::ScopeViolation> {
        self.repositories
            .scopes
            .check_external(scope_id, target, access)
            .await
    }
}

#[async_trait::async_trait]
impl crate::ScorecardRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn ScorecardRepository> {
        self.repositories.scorecards.scoped_to(owner_id)
    }
    async fn record_scorecard(
        &self,
        scorecard: &crate::scorecard_repository::TurnScorecard,
    ) -> phoenix_core::Result<String> {
        self.repositories
            .scorecards
            .record_scorecard(scorecard)
            .await
    }
    async fn list_thread_scorecards(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::scorecard_repository::TurnScorecard>> {
        self.repositories
            .scorecards
            .list_thread_scorecards(thread_id, limit)
            .await
    }
    async fn recent_scorecards(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::scorecard_repository::TurnScorecard>> {
        self.repositories.scorecards.recent_scorecards(limit).await
    }
    async fn average_scores(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<crate::scorecard_repository::ScorecardAverages> {
        self.repositories.scorecards.average_scores(limit).await
    }
}

#[async_trait::async_trait]
impl crate::SessionSearchRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn SessionSearchRepository> {
        self.repositories.session_search.scoped_to(owner_id)
    }
    async fn search_sessions(
        &self,
        request: &crate::SearchQuery,
    ) -> phoenix_core::Result<crate::SearchResults> {
        self.repositories
            .session_search
            .search_sessions(request)
            .await
    }
}

#[async_trait::async_trait]
impl crate::SessionSnapshotRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn SessionSnapshotRepository> {
        self.repositories.session_snapshots.scoped_to(owner_id)
    }
    async fn save_snapshot(
        &self,
        session_id: &str,
        goal_id: Option<&str>,
        version: i64,
        state: &str,
    ) -> phoenix_core::Result<crate::session_snapshot::SessionSnapshot> {
        self.repositories
            .session_snapshots
            .save_snapshot(session_id, goal_id, version, state)
            .await
    }
    async fn current_snapshot(
        &self,
        session_id: &str,
    ) -> phoenix_core::Result<Option<crate::session_snapshot::SessionSnapshot>> {
        self.repositories
            .session_snapshots
            .current_snapshot(session_id)
            .await
    }
    async fn list_snapshots(
        &self,
        session_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::session_snapshot::SessionSnapshot>> {
        self.repositories
            .session_snapshots
            .list_snapshots(session_id, limit)
            .await
    }
    async fn record_import(
        &self,
        adapter: &str,
        external_id: Option<&str>,
        normalized_state: &str,
        findings: &[String],
    ) -> phoenix_core::Result<crate::session_snapshot::ImportRecord> {
        self.repositories
            .session_snapshots
            .record_import(adapter, external_id, normalized_state, findings)
            .await
    }
    async fn resolve_import(
        &self,
        import_id: &str,
        decision: &str,
    ) -> phoenix_core::Result<crate::session_snapshot::ImportRecord> {
        self.repositories
            .session_snapshots
            .resolve_import(import_id, decision)
            .await
    }
}

#[async_trait::async_trait]
impl crate::SkillRepository for Store {
    async fn list_skills(&self) -> phoenix_core::Result<Vec<crate::skills::SkillRow>> {
        self.repositories.skills.list_skills().await
    }
    async fn register_skill(
        &self,
        name: &str,
        description: &str,
        path: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .skills
            .register_skill(name, description, path)
            .await
    }
    async fn update_skill_description(
        &self,
        name: &str,
        description: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .skills
            .update_skill_description(name, description)
            .await
    }
    async fn remove_skill(&self, name: &str) -> phoenix_core::Result<bool> {
        self.repositories.skills.remove_skill(name).await
    }
    async fn get_skill_tier(
        &self,
        skill_name: &str,
    ) -> phoenix_core::Result<Option<crate::skills::SkillTierRow>> {
        self.repositories.skills.get_skill_tier(skill_name).await
    }
    async fn set_skill_tier(
        &self,
        skill_name: &str,
        tier: crate::skills::SkillTier,
        reason: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .skills
            .set_skill_tier(skill_name, tier, reason)
            .await
    }
    async fn list_skill_tiers(&self) -> phoenix_core::Result<Vec<crate::skills::SkillTierRow>> {
        self.repositories.skills.list_skill_tiers().await
    }
    async fn insert_skill_proposal(
        &self,
        proposal: &crate::skills::SkillProposalRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .skills
            .insert_skill_proposal(proposal)
            .await
    }
    async fn list_skill_proposals(
        &self,
        skill_name: Option<&str>,
        state: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::skills::SkillProposalRow>> {
        self.repositories
            .skills
            .list_skill_proposals(skill_name, state)
            .await
    }
    async fn get_skill_proposal(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::skills::SkillProposalRow>> {
        self.repositories.skills.get_skill_proposal(id).await
    }
    async fn review_skill_proposal(
        &self,
        id: &str,
        state: &str,
        reviewed_by: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .skills
            .review_skill_proposal(id, state, reviewed_by, note)
            .await
    }
    async fn record_skill_use(&self, skill_name: &str) -> phoenix_core::Result<()> {
        self.repositories.skills.record_skill_use(skill_name).await
    }
    async fn list_skill_usage(&self) -> phoenix_core::Result<Vec<crate::skills::SkillUsageRow>> {
        self.repositories.skills.list_skill_usage().await
    }
    async fn pin_skill(&self, skill_name: &str) -> phoenix_core::Result<()> {
        self.repositories.skills.pin_skill(skill_name).await
    }
    async fn unpin_skill(&self, skill_name: &str) -> phoenix_core::Result<bool> {
        self.repositories.skills.unpin_skill(skill_name).await
    }
    async fn list_pinned_skills(&self) -> phoenix_core::Result<Vec<String>> {
        self.repositories.skills.list_pinned_skills().await
    }
    async fn insert_skill_revision(
        &self,
        revision: &crate::skills::SkillRevisionRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .skills
            .insert_skill_revision(revision)
            .await
    }
    async fn list_skill_revisions(
        &self,
        skill_name: &str,
    ) -> phoenix_core::Result<Vec<crate::skills::SkillRevisionRow>> {
        self.repositories
            .skills
            .list_skill_revisions(skill_name)
            .await
    }
    async fn next_skill_version(&self, skill_name: &str) -> phoenix_core::Result<i64> {
        self.repositories
            .skills
            .next_skill_version(skill_name)
            .await
    }
    async fn insert_skill_graph_edge(
        &self,
        from_skill: &str,
        to_skill: &str,
        relation: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .skills
            .insert_skill_graph_edge(from_skill, to_skill, relation)
            .await
    }
    async fn list_skill_graph(&self) -> phoenix_core::Result<Vec<crate::skills::SkillGraphRow>> {
        self.repositories.skills.list_skill_graph().await
    }
    async fn insert_skill_curator_log(
        &self,
        row: &crate::skills::SkillCuratorRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.skills.insert_skill_curator_log(row).await
    }
    async fn list_skill_curator_log(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::skills::SkillCuratorRow>> {
        self.repositories.skills.list_skill_curator_log(limit).await
    }
}

#[async_trait::async_trait]
impl crate::StorageHealthRepository for Store {
    fn scoped_to(&self, _owner_id: &str) -> std::sync::Arc<dyn StorageHealthRepository> {
        self.repositories.health.scoped_to(_owner_id)
    }
    async fn health_check(&self) -> phoenix_core::Result<()> {
        self.repositories.health.health_check().await
    }
}

#[async_trait::async_trait]
impl crate::SwarmRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn SwarmRepository> {
        self.repositories.swarms.scoped_to(owner_id)
    }
    async fn create_swarm(
        &self,
        goal_id: phoenix_core::GoalId,
        strategy: crate::SwarmStrategy,
        name: Option<&str>,
        max_concurrency: u32,
        budget: Option<crate::SwarmBudget>,
        plan_summary: Option<&str>,
        members: &[(String, Option<String>)],
        actor: &str,
    ) -> phoenix_core::Result<crate::SwarmRow> {
        self.repositories
            .swarms
            .create_swarm(
                goal_id,
                strategy,
                name,
                max_concurrency,
                budget,
                plan_summary,
                members,
                actor,
            )
            .await
    }
    async fn get_swarm(&self, id: &str) -> phoenix_core::Result<Option<crate::SwarmRow>> {
        self.repositories.swarms.get_swarm(id).await
    }
    async fn list_swarms(
        &self,
        goal_id: Option<phoenix_core::GoalId>,
        state: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::SwarmRow>> {
        self.repositories
            .swarms
            .list_swarms(goal_id, state, limit)
            .await
    }
    async fn list_swarm_members(
        &self,
        swarm_id: &str,
    ) -> phoenix_core::Result<Vec<crate::SwarmMemberRow>> {
        self.repositories.swarms.list_swarm_members(swarm_id).await
    }
    async fn list_swarm_tasks(
        &self,
        swarm_id: &str,
    ) -> phoenix_core::Result<Vec<crate::SwarmTaskRow>> {
        self.repositories.swarms.list_swarm_tasks(swarm_id).await
    }
    async fn list_swarm_plan_revisions(
        &self,
        swarm_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::SwarmPlanRevisionRow>> {
        self.repositories
            .swarms
            .list_swarm_plan_revisions(swarm_id, limit)
            .await
    }
    async fn propose_swarm_plan(
        &self,
        swarm_id: &str,
        base_version: i64,
        plan_json: &str,
        rationale: &str,
        proposer: &str,
    ) -> phoenix_core::Result<crate::SwarmPlanRevisionRow> {
        self.repositories
            .swarms
            .propose_swarm_plan(swarm_id, base_version, plan_json, rationale, proposer)
            .await
    }
    async fn review_swarm_plan(
        &self,
        swarm_id: &str,
        revision_id: &str,
        approve: bool,
        reviewer: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<crate::SwarmPlanRevisionRow> {
        self.repositories
            .swarms
            .review_swarm_plan(swarm_id, revision_id, approve, reviewer, note)
            .await
    }
    async fn approve_swarm_plan_with_tasks(
        &self,
        swarm_id: &str,
        revision_id: &str,
        reviewer: &str,
        note: Option<&str>,
        plan_json: String,
        tasks: Vec<crate::TaskRow>,
        dependencies: Vec<(phoenix_core::TaskId, Vec<phoenix_core::TaskId>)>,
    ) -> phoenix_core::Result<crate::SwarmPlanRevisionRow> {
        self.repositories
            .swarms
            .approve_swarm_plan_with_tasks(
                swarm_id,
                revision_id,
                reviewer,
                note,
                plan_json,
                tasks,
                dependencies,
            )
            .await
    }
    async fn record_swarm_task_checkpoint(
        &self,
        swarm_id: &str,
        task_id: &str,
        actor: &str,
        summary: &str,
        artifacts: &serde_json::Value,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .swarms
            .record_swarm_task_checkpoint(swarm_id, task_id, actor, summary, artifacts)
            .await
    }
    async fn reassign_swarm_task(
        &self,
        swarm_id: &str,
        task_id: &str,
        bot_id: &str,
        actor: &str,
        reason: &str,
        salvage_exhausted: bool,
    ) -> phoenix_core::Result<crate::SwarmTaskHandoffRow> {
        self.repositories
            .swarms
            .reassign_swarm_task(swarm_id, task_id, bot_id, actor, reason, salvage_exhausted)
            .await
    }
    async fn add_swarm_member(
        &self,
        swarm_id: &str,
        bot_id: &str,
        role: Option<&str>,
        actor: &str,
    ) -> phoenix_core::Result<crate::SwarmMemberRow> {
        self.repositories
            .swarms
            .add_swarm_member(swarm_id, bot_id, role, actor)
            .await
    }
    async fn start_swarm(
        &self,
        id: &str,
        actor: &str,
    ) -> phoenix_core::Result<(crate::SwarmRow, usize)> {
        self.repositories.swarms.start_swarm(id, actor).await
    }
    async fn transition_swarm_state(
        &self,
        id: &str,
        next: phoenix_core::SwarmState,
        actor: &str,
        reason: Option<&str>,
    ) -> phoenix_core::Result<crate::SwarmRow> {
        self.repositories
            .swarms
            .transition_swarm_state(id, next, actor, reason)
            .await
    }
    async fn swarm_events(
        &self,
        id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::WorkforceEventRow>> {
        self.repositories.swarms.swarm_events(id, limit).await
    }
    async fn remove_swarm_member(&self, swarm_id: &str, bot_id: &str) -> phoenix_core::Result<()> {
        self.repositories
            .swarms
            .remove_swarm_member(swarm_id, bot_id)
            .await
    }
    async fn settle_swarms_for_goal(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<(String, phoenix_core::SwarmState)>> {
        self.repositories
            .swarms
            .settle_swarms_for_goal(goal_id)
            .await
    }
}

#[async_trait::async_trait]
impl crate::TaskRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn TaskRepository> {
        self.repositories.tasks.scoped_to(owner_id)
    }
    async fn insert_goal(&self, goal: &crate::GoalRow) -> phoenix_core::Result<()> {
        self.repositories.tasks.insert_goal(goal).await
    }
    async fn get_goal(
        &self,
        id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Option<crate::GoalRow>> {
        self.repositories.tasks.get_goal(id).await
    }
    async fn list_goals(&self, limit: usize) -> phoenix_core::Result<Vec<crate::GoalRow>> {
        self.repositories.tasks.list_goals(limit).await
    }
    async fn update_goal_state(
        &self,
        id: phoenix_core::GoalId,
        state: phoenix_core::GoalState,
    ) -> phoenix_core::Result<()> {
        self.repositories.tasks.update_goal_state(id, state).await
    }
    async fn list_tasks_by_goal(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<crate::TaskRow>> {
        self.repositories.tasks.list_tasks_by_goal(goal_id).await
    }
    async fn delete_task(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.tasks.delete_task(id).await
    }
    async fn get_task_by_record_id(
        &self,
        record_id: &str,
    ) -> phoenix_core::Result<Option<crate::TaskRow>> {
        self.repositories.tasks.get_task_by_record_id(record_id).await
    }
    async fn list_owner_task_events(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::TaskEventRow>> {
        self.repositories.tasks.list_owner_task_events(limit).await
    }
    async fn append_task_event(
        &self,
        event: &crate::TaskEventRow,
    ) -> phoenix_core::Result<i64> {
        self.repositories.tasks.append_task_event(event).await
    }
    async fn list_tasks_by_board(
        &self,
        board_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::TaskRow>> {
        self.repositories
            .tasks
            .list_tasks_by_board(board_id, limit)
            .await
    }
    async fn list_tasks_by_state(
        &self,
        state: phoenix_core::TaskState,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::TaskRow>> {
        self.repositories
            .tasks
            .list_tasks_by_state(state, limit)
            .await
    }
    async fn list_task_events(
        &self,
        task_id: phoenix_core::TaskId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::TaskEventRow>> {
        self.repositories
            .tasks
            .list_task_events(task_id, limit)
            .await
    }
    async fn link_task_run_claim(
        &self,
        task_id: phoenix_core::TaskId,
        worker_id: &str,
        run_id: phoenix_core::RunId,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tasks
            .link_task_run_claim(task_id, worker_id, run_id)
            .await
    }
    async fn list_task_run_ids(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Vec<phoenix_core::RunId>> {
        self.repositories.tasks.list_task_run_ids(task_id).await
    }
    async fn list_task_dependencies(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Vec<phoenix_core::TaskId>> {
        self.repositories
            .tasks
            .list_task_dependencies(task_id)
            .await
    }
    async fn completed_task_dependency_results(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Vec<crate::TaskDependencyResult>> {
        self.repositories
            .tasks
            .completed_task_dependency_results(task_id)
            .await
    }
    async fn task_assigned_bot(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Option<String>> {
        self.repositories.tasks.task_assigned_bot(task_id).await
    }
    async fn task_dispatch_blockers(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Vec<String>> {
        self.repositories
            .tasks
            .task_dispatch_blockers(task_id)
            .await
    }
    async fn task_swarm_budget(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Option<crate::SwarmBudgetState>> {
        self.repositories.tasks.task_swarm_budget(task_id).await
    }
    async fn task_goal_budget(
        &self,
        _task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Option<crate::task_repository::TaskGoalBudgetState>> {
        self.repositories.tasks.task_goal_budget(_task_id).await
    }
    async fn list_goal_task_graph_rows(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<crate::TaskGraphRow>> {
        self.repositories
            .tasks
            .list_goal_task_graph_rows(goal_id)
            .await
    }
    async fn list_goal_task_dependency_edges(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<(String, String)>> {
        self.repositories
            .tasks
            .list_goal_task_dependency_edges(goal_id)
            .await
    }
    async fn list_goal_task_routes(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<crate::TaskRouteRow>> {
        self.repositories.tasks.list_goal_task_routes(goal_id).await
    }
    async fn get_task(
        &self,
        id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Option<crate::TaskRow>> {
        self.repositories.tasks.get_task(id).await
    }
    async fn task_for_run(
        &self,
        run_id: phoenix_core::RunId,
    ) -> phoenix_core::Result<Option<crate::TaskRow>> {
        self.repositories.tasks.task_for_run(run_id).await
    }
    async fn insert_task(&self, task: &crate::TaskRow) -> phoenix_core::Result<()> {
        self.repositories.tasks.insert_task(task).await
    }
    async fn replace_task_dependencies(
        &self,
        task_id: phoenix_core::TaskId,
        dependencies: Vec<phoenix_core::TaskId>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tasks
            .replace_task_dependencies(task_id, dependencies)
            .await
    }
    async fn update_task_state(
        &self,
        id: phoenix_core::TaskId,
        state: phoenix_core::TaskState,
    ) -> phoenix_core::Result<()> {
        self.repositories.tasks.update_task_state(id, state).await
    }
    async fn apply_goal_task_plan(
        &self,
        goal_id: phoenix_core::GoalId,
        plan_json: String,
        tasks: Vec<crate::TaskRow>,
        dependencies: Vec<(phoenix_core::TaskId, Vec<phoenix_core::TaskId>)>,
        routes: Vec<crate::TaskRoute>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tasks
            .apply_goal_task_plan(goal_id, plan_json, tasks, dependencies, routes)
            .await
    }
    async fn claim_next_task(
        &self,
        worker_id: &str,
        max_concurrency: usize,
        lease_seconds: u64,
    ) -> phoenix_core::Result<Option<crate::TaskClaim>> {
        self.repositories
            .tasks
            .claim_next_task(worker_id, max_concurrency, lease_seconds)
            .await
    }
    async fn renew_task_lease(
        &self,
        task_id: phoenix_core::TaskId,
        worker_id: &str,
        lease_seconds: u64,
    ) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .tasks
            .renew_task_lease(task_id, worker_id, lease_seconds)
            .await
    }
    async fn recover_expired_task_leases(&self) -> phoenix_core::Result<usize> {
        self.repositories.tasks.recover_expired_task_leases().await
    }
    async fn fail_task_claim(
        &self,
        task_id: phoenix_core::TaskId,
        worker_id: &str,
        error: &str,
    ) -> phoenix_core::Result<phoenix_core::TaskState> {
        self.repositories
            .tasks
            .fail_task_claim(task_id, worker_id, error)
            .await
    }
    async fn park_task_claim_for_verification(
        &self,
        task_id: phoenix_core::TaskId,
        worker_id: &str,
        result: &str,
        report: &serde_json::Value,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tasks
            .park_task_claim_for_verification(task_id, worker_id, result, report)
            .await
    }
    async fn resolve_task_review(
        &self,
        task_id: phoenix_core::TaskId,
        decision: crate::TaskReviewDecision,
        reviewer: &str,
        reason: &str,
        evidence: &serde_json::Value,
    ) -> phoenix_core::Result<phoenix_core::TaskState> {
        self.repositories
            .tasks
            .resolve_task_review(task_id, decision, reviewer, reason, evidence)
            .await
    }
    async fn complete_task_claim(
        &self,
        task_id: phoenix_core::TaskId,
        worker_id: &str,
        result: &str,
        evidence: &serde_json::Value,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tasks
            .complete_task_claim(task_id, worker_id, result, evidence)
            .await
    }
    async fn request_task_cancellation(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<crate::TaskCancellationStatus> {
        self.repositories
            .tasks
            .request_task_cancellation(task_id)
            .await
    }
    async fn task_cancellation_requested(
        &self,
        task_id: phoenix_core::TaskId,
        worker_id: &str,
        attempt: i64,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .tasks
            .task_cancellation_requested(task_id, worker_id, attempt)
            .await
    }
    async fn finish_task_cancellation(
        &self,
        task_id: phoenix_core::TaskId,
        worker_id: &str,
        attempt: i64,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tasks
            .finish_task_cancellation(task_id, worker_id, attempt)
            .await
    }
}

#[async_trait::async_trait]
impl crate::ToolLedgerRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn ToolLedgerRepository> {
        self.repositories.tool_ledger.scoped_to(owner_id)
    }
    async fn begin_tool_invocation(
        &self,
        run_id: phoenix_core::ids::RunId,
        call_id: &str,
        tool: &str,
        args_digest: &str,
        retry_safe: bool,
    ) -> phoenix_core::Result<String> {
        self.repositories
            .tool_ledger
            .begin_tool_invocation(run_id, call_id, tool, args_digest, retry_safe)
            .await
    }
    async fn finish_tool_invocation(
        &self,
        run_id: phoenix_core::ids::RunId,
        call_id: &str,
        status: crate::tool_ledger::ToolInvocationStatus,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .tool_ledger
            .finish_tool_invocation(run_id, call_id, status)
            .await
    }
    async fn find_indeterminate_invocation(
        &self,
        run_id: phoenix_core::ids::RunId,
        tool: &str,
        args_digest: &str,
    ) -> phoenix_core::Result<Option<crate::tool_ledger::ToolInvocationRow>> {
        self.repositories
            .tool_ledger
            .find_indeterminate_invocation(run_id, tool, args_digest)
            .await
    }
    async fn latest_invocation_for_digest(
        &self,
        run_id: phoenix_core::ids::RunId,
        tool: &str,
        args_digest: &str,
    ) -> phoenix_core::Result<Option<crate::tool_ledger::ToolInvocationRow>> {
        self.repositories
            .tool_ledger
            .latest_invocation_for_digest(run_id, tool, args_digest)
            .await
    }
    async fn mark_pending_tool_invocations_indeterminate(&self) -> phoenix_core::Result<usize> {
        self.repositories
            .tool_ledger
            .mark_pending_tool_invocations_indeterminate()
            .await
    }
    async fn mark_pending_tool_invocations_indeterminate_for_run(
        &self,
        run_id: phoenix_core::ids::RunId,
    ) -> phoenix_core::Result<usize> {
        self.repositories
            .tool_ledger
            .mark_pending_tool_invocations_indeterminate_for_run(run_id)
            .await
    }
    async fn list_tool_invocations(
        &self,
        run_id: phoenix_core::ids::RunId,
    ) -> phoenix_core::Result<Vec<crate::tool_ledger::ToolInvocationRow>> {
        self.repositories
            .tool_ledger
            .list_tool_invocations(run_id)
            .await
    }
    async fn reconcile_indeterminate_invocation(
        &self,
        run_id: phoenix_core::ids::RunId,
        call_id: &str,
        disposition: &str,
        reviewer: &str,
        reason: &str,
        evidence: &serde_json::Value,
    ) -> phoenix_core::Result<crate::tool_ledger::ToolEffectReconciliation> {
        self.repositories
            .tool_ledger
            .reconcile_indeterminate_invocation(
                run_id,
                call_id,
                disposition,
                reviewer,
                reason,
                evidence,
            )
            .await
    }
    async fn list_tool_effect_reconciliations(
        &self,
        run_id: phoenix_core::ids::RunId,
        call_id: &str,
    ) -> phoenix_core::Result<Vec<crate::tool_ledger::ToolEffectReconciliation>> {
        self.repositories
            .tool_ledger
            .list_tool_effect_reconciliations(run_id, call_id)
            .await
    }
}

#[async_trait::async_trait]
impl crate::UsageRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn UsageRepository> {
        self.repositories.usage.scoped_to(owner_id)
    }
    async fn apply_provider_usage(
        &self,
        record: &crate::UsageRecord,
        steps: u64,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .usage
            .apply_provider_usage(record, steps)
            .await
    }
    async fn list_usage_records(
        &self,
        run_id: Option<String>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::UsageRecord>> {
        self.repositories
            .usage
            .list_usage_records(run_id, limit)
            .await
    }
    async fn usage_totals(
        &self,
        run_id: Option<String>,
    ) -> phoenix_core::Result<crate::UsageTotals> {
        self.repositories.usage.usage_totals(run_id).await
    }
    async fn dashboard(
        &self,
        since: Option<chrono::DateTime<chrono::Utc>>,
        session_limit: usize,
    ) -> phoenix_core::Result<crate::usage_repository::UsageDashboardData> {
        self.repositories
            .usage
            .dashboard(since, session_limit)
            .await
    }
}

#[async_trait::async_trait]
impl crate::WarRoomRepository for Store {
    async fn create_war_room(
        &self,
        question: &str,
        policy: &str,
    ) -> phoenix_core::Result<crate::war_rooms::WarRoom> {
        self.repositories
            .war_rooms
            .create_war_room(question, policy)
            .await
    }
    async fn get_war_room(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::war_rooms::WarRoom>> {
        self.repositories.war_rooms.get_war_room(id).await
    }
    async fn list_war_rooms(
        &self,
        state_filter: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::war_rooms::WarRoom>> {
        self.repositories
            .war_rooms
            .list_war_rooms(state_filter, limit)
            .await
    }
    async fn list_war_contributions(
        &self,
        room_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::war_rooms::WarContribution>> {
        self.repositories
            .war_rooms
            .list_war_contributions(room_id, limit)
            .await
    }
    async fn add_war_contribution(
        &self,
        room_id: &str,
        author: &str,
        stance: &str,
        body: &str,
    ) -> phoenix_core::Result<(
        crate::war_rooms::WarContribution,
        Option<crate::war_rooms::WarRoom>,
        bool,
    )> {
        self.repositories
            .war_rooms
            .add_war_contribution(room_id, author, stance, body)
            .await
    }
    async fn close_war_room(&self, id: &str) -> phoenix_core::Result<crate::war_rooms::WarRoom> {
        self.repositories.war_rooms.close_war_room(id).await
    }
    async fn import_legacy(
        &self,
        rooms: &[crate::war_rooms::WarRoom],
        contributions: &[crate::war_rooms::WarContribution],
    ) -> phoenix_core::Result<usize> {
        self.repositories
            .war_rooms
            .import_legacy(rooms, contributions)
            .await
    }
}

#[async_trait::async_trait]
impl crate::WorkflowRepository for Store {
    async fn insert_workflow(&self, row: &crate::WorkflowRow) -> phoenix_core::Result<()> {
        self.repositories.workflows.insert_workflow(row).await
    }
    async fn get_workflow(&self, id: &str) -> phoenix_core::Result<Option<crate::WorkflowRow>> {
        self.repositories.workflows.get_workflow(id).await
    }
    async fn list_workflows(&self, limit: usize) -> phoenix_core::Result<Vec<crate::WorkflowRow>> {
        self.repositories.workflows.list_workflows(limit).await
    }
    async fn delete_workflow(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.workflows.delete_workflow(id).await
    }
    async fn insert_workflow_plan(&self, row: &crate::WorkflowPlanRow) -> phoenix_core::Result<()> {
        self.repositories.workflows.insert_workflow_plan(row).await
    }
    async fn list_workflow_plans(
        &self,
        workflow_id: &str,
    ) -> phoenix_core::Result<Vec<crate::WorkflowPlanRow>> {
        self.repositories
            .workflows
            .list_workflow_plans(workflow_id)
            .await
    }
    async fn get_workflow_plan(
        &self,
        workflow_id: &str,
        version: i64,
    ) -> phoenix_core::Result<Option<crate::WorkflowPlanRow>> {
        self.repositories
            .workflows
            .get_workflow_plan(workflow_id, version)
            .await
    }
    async fn insert_workflow_run(&self, row: &crate::WorkflowRunRow) -> phoenix_core::Result<()> {
        self.repositories.workflows.insert_workflow_run(row).await
    }
    async fn get_workflow_run(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::WorkflowRunRow>> {
        self.repositories.workflows.get_workflow_run(id).await
    }
    async fn list_workflow_runs(
        &self,
        workflow_id: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::WorkflowRunRow>> {
        self.repositories
            .workflows
            .list_workflow_runs(workflow_id, limit)
            .await
    }
    async fn update_workflow_run(
        &self,
        id: &str,
        state: Option<&str>,
        current_node: Option<&str>,
        results: Option<&str>,
        signals: Option<&str>,
        events: Option<&str>,
        drift: Option<&str>,
        error: Option<Option<&str>>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .update_workflow_run(
                id,
                state,
                current_node,
                results,
                signals,
                events,
                drift,
                error,
            )
            .await
    }
    async fn append_workflow_run_event(
        &self,
        event: &crate::WorkflowRunEventRow,
    ) -> phoenix_core::Result<i64> {
        self.repositories
            .workflows
            .append_workflow_run_event(event)
            .await
    }
    async fn list_workflow_run_events(
        &self,
        run_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::WorkflowRunEventRow>> {
        self.repositories
            .workflows
            .list_workflow_run_events(run_id, limit)
            .await
    }
    async fn insert_workflow_trigger(
        &self,
        row: &crate::WorkflowTriggerRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .workflows
            .insert_workflow_trigger(row)
            .await
    }
    async fn list_workflow_triggers(
        &self,
        workflow_id: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::WorkflowTriggerRow>> {
        self.repositories
            .workflows
            .list_workflow_triggers(workflow_id)
            .await
    }
    async fn get_workflow_trigger(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::WorkflowTriggerRow>> {
        self.repositories.workflows.get_workflow_trigger(id).await
    }
    async fn set_workflow_trigger_state(
        &self,
        id: &str,
        state: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .set_workflow_trigger_state(id, state)
            .await
    }
    async fn mark_workflow_trigger_fired(
        &self,
        id: &str,
        due_at: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .mark_workflow_trigger_fired(id, due_at)
            .await
    }
    async fn delete_workflow_trigger(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .delete_workflow_trigger(id)
            .await
    }
    async fn insert_workflow_quarantine(
        &self,
        row: &crate::WorkflowQuarantineRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .workflows
            .insert_workflow_quarantine(row)
            .await
    }
    async fn list_workflow_quarantine(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::WorkflowQuarantineRow>> {
        self.repositories
            .workflows
            .list_workflow_quarantine(limit)
            .await
    }
    async fn get_workflow_quarantine(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::WorkflowQuarantineRow>> {
        self.repositories
            .workflows
            .get_workflow_quarantine(id)
            .await
    }
    async fn resolve_workflow_quarantine(
        &self,
        id: &str,
        state: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .resolve_workflow_quarantine(id, state)
            .await
    }
    async fn insert_workflow_worktree(
        &self,
        row: &crate::WorkflowWorktreeRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .workflows
            .insert_workflow_worktree(row)
            .await
    }
    async fn list_workflow_worktrees(
        &self,
        run_id: &str,
    ) -> phoenix_core::Result<Vec<crate::WorkflowWorktreeRow>> {
        self.repositories
            .workflows
            .list_workflow_worktrees(run_id)
            .await
    }
    async fn release_workflow_worktree(
        &self,
        run_id: &str,
        node: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .workflows
            .release_workflow_worktree(run_id, node)
            .await
    }
}

#[async_trait::async_trait]
impl crate::WorktreeRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn WorktreeRepository> {
        self.repositories.worktrees.scoped_to(owner_id)
    }
    async fn provision(
        &self,
        scope_id: &str,
        base_branch: &str,
        branch: &str,
        path: &str,
        assignee: Option<&str>,
    ) -> phoenix_core::Result<crate::worktree::Worktree> {
        self.repositories
            .worktrees
            .provision(scope_id, base_branch, branch, path, assignee)
            .await
    }
    async fn assign(
        &self,
        worktree_id: &str,
        assignee: &str,
    ) -> phoenix_core::Result<crate::worktree::Worktree> {
        self.repositories
            .worktrees
            .assign(worktree_id, assignee)
            .await
    }
    async fn set_status(
        &self,
        worktree_id: &str,
        status: crate::worktree::WorktreeStatus,
    ) -> phoenix_core::Result<crate::worktree::Worktree> {
        self.repositories
            .worktrees
            .set_status(worktree_id, status)
            .await
    }
    async fn record_changes(
        &self,
        worktree_id: &str,
        changes: &[crate::worktree::ChangedFileInput],
    ) -> phoenix_core::Result<Vec<crate::worktree::ChangedFile>> {
        self.repositories
            .worktrees
            .record_changes(worktree_id, changes)
            .await
    }
    async fn set_conflict(
        &self,
        worktree_id: &str,
        path: &str,
        conflicted: bool,
    ) -> phoenix_core::Result<Option<crate::worktree::ChangedFile>> {
        self.repositories
            .worktrees
            .set_conflict(worktree_id, path, conflicted)
            .await
    }
    async fn integrate(
        &self,
        worktree_id: &str,
        outcome: &str,
        summary: &str,
    ) -> phoenix_core::Result<crate::worktree::IntegrationReport> {
        self.repositories
            .worktrees
            .integrate(worktree_id, outcome, summary)
            .await
    }
    async fn get_worktree(
        &self,
        worktree_id: &str,
    ) -> phoenix_core::Result<Option<crate::worktree::Worktree>> {
        self.repositories.worktrees.get_worktree(worktree_id).await
    }
    async fn list_worktrees(
        &self,
        scope_id: &str,
    ) -> phoenix_core::Result<Vec<crate::worktree::Worktree>> {
        self.repositories.worktrees.list_worktrees(scope_id).await
    }
    async fn list_changes(
        &self,
        worktree_id: &str,
    ) -> phoenix_core::Result<Vec<crate::worktree::ChangedFile>> {
        self.repositories.worktrees.list_changes(worktree_id).await
    }
}
