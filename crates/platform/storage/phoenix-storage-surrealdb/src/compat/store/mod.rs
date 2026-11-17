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

mod memory;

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
    pub fn new_at_version(path: &std::path::Path, version: i64) -> phoenix_core::Result<Self> {
        unavailable("new_at_version")
    }
    #[allow(unused_variables)]
    pub fn new(path: &std::path::Path) -> phoenix_core::Result<Self> {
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
