use std::sync::Arc;

use phoenix_plugin_sdk::{PluginContext, PluginError, ServiceKey};

use crate::{
    AgentMessageRepository, ApprovalRepository, ArtifactRepository, AssessmentRepository,
    AssistantRepository, AuditReadRepository, AutomationRepository, BoardRepository,
    BotConfigRepository, BotRepository, CapabilityLedger, CapabilityRepository,
    CompanyOsRepository, ContextWindowRepository, ConversationRepository, CronRepository,
    CrossSessionRepository, DesktopRepository, EstopRepository, EvolutionRepository,
    ExpertRepository, FileIntentRepository, GoalContractRepository, GoalRepository,
    GroupGraphRepository, IdentityRepository, LearningRepository, ManagedSubagentRepository,
    McpTaskRepository, MemoryRepository, ModRepository, NotificationRepository,
    OperationsRepository, OvernightRunRepository, OwnershipRepository, PeerRepository,
    PlanEvolutionRepository, ProactiveCandidateRepository, ProjectRepository,
    ProviderDiagnosticsRepository, RepairRepository, RoutingRepository, RunRecoveryRepository,
    RunRepository, RuntimeConfigRepository, ScheduledJobRepository, ScopeRepository,
    ScorecardRepository, SessionSearchRepository, SessionSnapshotRepository, SkillRepository,
    StorageHealthRepository, SwarmRepository, TaskRepository, ToolLedgerRepository,
    UsageRepository, WarRoomRepository, WorkflowRepository, WorktreeRepository,
};

use crate::{
    SurrealAgentMessageRepository, SurrealApprovalRepository, SurrealArtifactRepository,
    SurrealAssessmentRepository, SurrealAssistantRepository, SurrealAuditRepository,
    SurrealAutomationRepository, SurrealBoardRepository, SurrealBotConfigRepository,
    SurrealBotRepository, SurrealCapabilityLedger, SurrealCapabilityRepository,
    SurrealCompanyOsRepository, SurrealConfig, SurrealContextWindowRepository,
    SurrealConversationRepository, SurrealCoreStore, SurrealCronRepository,
    SurrealCrossSessionRepository, SurrealDesktopRepository, SurrealEngine, SurrealEstopRepository,
    SurrealEvolutionRepository, SurrealExpertRepository, SurrealFileIntentRepository,
    SurrealGoalContractRepository, SurrealGoalRepository, SurrealGroupGraphRepository,
    SurrealIdentityRepository, SurrealLearningRepository, SurrealManagedSubagentRepository,
    SurrealMcpTaskRepository, SurrealMemoryStore, SurrealModRepository,
    SurrealNotificationRepository, SurrealOperationsRepository, SurrealOvernightRunRepository,
    SurrealPeerRepository, SurrealPlanEvolutionRepository, SurrealProactiveCandidateRepository,
    SurrealProjectRepository, SurrealProviderDiagnosticsRepository, SurrealRepairRepository,
    SurrealResult, SurrealRoutingRepository, SurrealRunRecoveryRepository, SurrealRunRepository,
    SurrealRuntimeConfigRepository, SurrealScheduledJobRepository, SurrealScopeRepository,
    SurrealScorecardRepository, SurrealSessionSearchRepository, SurrealSessionSnapshotRepository,
    SurrealSkillRepository, SurrealSwarmRepository, SurrealTaskRepository,
    SurrealToolLedgerRepository, SurrealUsageRepository, SurrealWarRoomRepository,
    SurrealWorkflowRepository, SurrealWorktreeRepository,
};

#[derive(Clone)]
pub struct SurrealRepositories {
    pub autopilot: Arc<dyn crate::autopilot::AutopilotRepository>,
    pub batches: Arc<dyn crate::batches::BatchRepository>,
    pub board: Arc<dyn BoardRepository>,
    pub effects: Arc<dyn crate::effects::EffectsRepository>,
    pub jobs: Arc<dyn crate::contracts::JobRepository>,
    pub engine: SurrealEngine,
    pub health: Arc<dyn StorageHealthRepository>,
    pub experts: Arc<dyn ExpertRepository>,
    pub core: SurrealCoreStore,
    pub memory_store: SurrealMemoryStore,
    pub memory: Arc<dyn MemoryRepository>,
    pub conversations: Arc<dyn ConversationRepository>,
    pub cross_session: Arc<dyn CrossSessionRepository>,
    pub session_search: Arc<dyn SessionSearchRepository>,
    pub context_windows: Arc<dyn ContextWindowRepository>,
    pub runs: Arc<dyn RunRepository>,
    pub bots: Arc<dyn BotRepository>,
    pub swarms: Arc<dyn SwarmRepository>,
    pub agent_messages: Arc<dyn AgentMessageRepository>,
    pub bot_config: Arc<dyn BotConfigRepository>,
    pub managed_subagents: Arc<dyn ManagedSubagentRepository>,
    pub delegation: Arc<dyn crate::DelegationRepository>,
    pub desktop: Arc<dyn DesktopRepository>,
    pub tasks: Arc<dyn TaskRepository>,
    pub mcp_tasks: Arc<dyn McpTaskRepository>,
    pub war_rooms: Arc<dyn WarRoomRepository>,
    pub capability_ledger: Arc<dyn CapabilityLedger>,
    pub routing: Arc<dyn RoutingRepository>,
    pub goals: Arc<dyn GoalRepository>,
    pub scorecards: Arc<dyn ScorecardRepository>,
    pub goal_contracts: Arc<dyn GoalContractRepository>,
    pub tool_ledger: Arc<dyn ToolLedgerRepository>,
    pub unification: Arc<crate::SurrealUnificationRepository>,
    pub approvals: Arc<dyn ApprovalRepository>,
    pub audit: Arc<dyn AuditReadRepository>,
    pub artifacts: Arc<dyn ArtifactRepository>,
    pub file_intents: Arc<dyn FileIntentRepository>,
    pub scheduled_jobs: Arc<dyn ScheduledJobRepository>,
    pub cron: Arc<dyn CronRepository>,
    pub usage: Arc<dyn UsageRepository>,
    pub identity: Arc<dyn IdentityRepository>,
    pub learning: Arc<dyn LearningRepository>,
    pub ownership: Arc<dyn OwnershipRepository>,
    pub automations: Arc<dyn AutomationRepository>,
    pub notifications: Arc<dyn NotificationRepository>,
    pub operations: Arc<dyn OperationsRepository>,
    pub repair: Arc<dyn RepairRepository>,
    pub estops: Arc<dyn EstopRepository>,
    pub peers: Arc<dyn PeerRepository>,
    pub projects: Arc<dyn ProjectRepository>,
    pub proactive_candidates: Arc<dyn ProactiveCandidateRepository>,
    pub mods: Arc<dyn ModRepository>,
    pub skills: Arc<dyn SkillRepository>,
    pub evolution: Arc<dyn EvolutionRepository>,
    pub assistants: Arc<dyn AssistantRepository>,
    pub capabilities: Arc<dyn CapabilityRepository>,
    pub company_os: Arc<dyn CompanyOsRepository>,
    pub workflows: Arc<dyn WorkflowRepository>,
    pub group_graph: Arc<dyn GroupGraphRepository>,
    pub plan_evolution: Arc<dyn PlanEvolutionRepository>,
    pub assessments: Arc<dyn AssessmentRepository>,
    pub scopes: Arc<dyn ScopeRepository>,
    pub worktrees: Arc<dyn WorktreeRepository>,
    pub session_snapshots: Arc<dyn SessionSnapshotRepository>,
    pub provider_diagnostics: Arc<dyn ProviderDiagnosticsRepository>,
    pub run_recovery: Arc<dyn RunRecoveryRepository>,
    pub runtime_config: Arc<dyn RuntimeConfigRepository>,
    pub overnight_runs: Arc<dyn OvernightRunRepository>,
}

impl SurrealRepositories {
    /// Plugin-facing binding: only the owner-scoped group graph trait is
    /// exposed. Installation-wide operations were moved to
    /// `GroupGraphAdminRepository`, which is a separate capability-gated
    /// surface (`storage.admin.unscoped`) and is never bound here.
    ///
    /// ```compile_fail
    /// use std::sync::Arc;
    /// use phoenix_storage_facade::GroupGraphRepository;
    ///
    /// fn unscoped_is_unreachable(repo: &Arc<dyn GroupGraphRepository>) {
    ///     // No such method on the owner-scoped trait; it requires the admin
    ///     // capability and its own trait object.
    ///     let _ = repo.get_group_by_name("room");
    /// }
    /// ```
    pub fn storage_contracts(&self) -> crate::Repositories {
        crate::Repositories {
            engine: self.engine.clone(),
            autopilot: self.autopilot.clone(),
            batches: self.batches.clone(),
            board: self.board.clone(),
            effects: self.effects.clone(),
            jobs: self.jobs.clone(),
            agent_messages: self.agent_messages.clone(),
            approvals: self.approvals.clone(),
            artifacts: self.artifacts.clone(),
            assessments: self.assessments.clone(),
            assistants: self.assistants.clone(),
            audit: self.audit.clone(),
            automations: self.automations.clone(),
            bot_config: self.bot_config.clone(),
            bots: self.bots.clone(),
            capability_ledger: self.capability_ledger.clone(),
            capabilities: self.capabilities.clone(),
            company_os: self.company_os.clone(),
            context_windows: self.context_windows.clone(),
            conversations: self.conversations.clone(),
            cron: self.cron.clone(),
            cross_session: self.cross_session.clone(),
            desktop: self.desktop.clone(),
            estops: self.estops.clone(),
            evolution: self.evolution.clone(),
            experts: self.experts.clone(),
            file_intents: self.file_intents.clone(),
            goal_contracts: self.goal_contracts.clone(),
            goals: self.goals.clone(),
            group_graph: self.group_graph.clone(),
            identity: self.identity.clone(),
            learning: self.learning.clone(),
            managed_subagents: self.managed_subagents.clone(),
            mcp_tasks: self.mcp_tasks.clone(),
            memory: self.memory.clone(),
            mods: self.mods.clone(),
            notifications: self.notifications.clone(),
            operations: self.operations.clone(),
            overnight_runs: self.overnight_runs.clone(),
            ownership: self.ownership.clone(),
            peers: self.peers.clone(),
            plan_evolution: self.plan_evolution.clone(),
            proactive_candidates: self.proactive_candidates.clone(),
            projects: self.projects.clone(),
            provider_diagnostics: self.provider_diagnostics.clone(),
            repair: self.repair.clone(),
            routing: self.routing.clone(),
            run_recovery: self.run_recovery.clone(),
            runtime_config: self.runtime_config.clone(),
            runs: self.runs.clone(),
            scheduled_jobs: self.scheduled_jobs.clone(),
            scopes: self.scopes.clone(),
            scorecards: self.scorecards.clone(),
            session_search: self.session_search.clone(),
            session_snapshots: self.session_snapshots.clone(),
            skills: self.skills.clone(),
            health: self.health.clone(),
            swarms: self.swarms.clone(),
            tasks: self.tasks.clone(),
            tool_ledger: self.tool_ledger.clone(),
            unification: self.unification.clone(),
            usage: self.usage.clone(),
            war_rooms: self.war_rooms.clone(),
            workflows: self.workflows.clone(),
            worktrees: self.worktrees.clone(),
        }
    }

    pub fn store_for_owner(&self, owner_id: &str) -> crate::Store {
        let repositories = self.scoped_to(owner_id);
        crate::Store::from_repositories_for_owner(repositories.storage_contracts(), owner_id)
    }

    pub async fn open(config: &SurrealConfig, owner_id: impl Into<String>) -> SurrealResult<Self> {
        let engine = SurrealEngine::open(config).await?;
        Ok(Self::from_engine(engine, owner_id))
    }

    /// Open one isolated database on the external SurrealDB test service
    /// named by `PHOENIX_TEST_SURREAL_ENDPOINT`.
    ///
    /// Fails closed when the variable is unset: the pinned client has no
    /// embedded storage engine, so there is no in-memory fallback.
    pub async fn open_isolated(owner_id: impl Into<String>) -> SurrealResult<Self> {
        let engine = SurrealEngine::open_isolated().await?;
        Ok(Self::from_engine(engine, owner_id))
    }

    pub fn from_engine(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        let owner_id = owner_id.into();
        let core = SurrealCoreStore::new(engine.clone());
        let memory_store = SurrealMemoryStore::new(engine.clone());
        let identity_adapter = SurrealIdentityRepository::new(engine.clone());

        Self {
            autopilot: Arc::new(crate::SurrealAutopilotRepository::new(
                engine.clone(),
                owner_id.clone(),
            )),
            batches: Arc::new(crate::SurrealBatchRepository::new(
                engine.clone(),
                owner_id.clone(),
            )),
            board: Arc::new(SurrealBoardRepository::new(engine.clone())),
            effects: Arc::new(crate::SurrealEffectsRepository::new(
                engine.clone(),
                owner_id.clone(),
            )),
            jobs: Arc::new(crate::SurrealJobRepository::new(
                engine.clone(),
                owner_id.clone(),
            )),
            engine: engine.clone(),
            health: Arc::new(engine.clone()),
            experts: Arc::new(SurrealExpertRepository::new(engine.clone())),
            core: core.clone(),
            memory_store: memory_store.clone(),
            memory: memory_store.scoped_to(&owner_id),
            conversations: Arc::new(SurrealConversationRepository::new(
                core.clone(),
                owner_id.clone(),
            )),
            cross_session: SurrealCrossSessionRepository::new(core.clone()).scoped_to(&owner_id),
            session_search: Arc::new(SurrealSessionSearchRepository::new(
                engine.clone(),
                owner_id.clone(),
            )),
            context_windows: Arc::new(SurrealContextWindowRepository::new(engine.clone())),
            runs: Arc::new(SurrealRunRepository::new(core.clone(), owner_id.clone())),
            bots: Arc::new(SurrealBotRepository::new(core.clone(), owner_id.clone())),
            swarms: Arc::new(SurrealSwarmRepository::new(
                core.clone(),
                owner_id.clone(),
                Arc::new(SurrealTaskRepository::new(core.clone(), owner_id.clone())),
            )),
            agent_messages: Arc::new(SurrealAgentMessageRepository::new(
                core.clone(),
                owner_id.clone(),
            )),
            bot_config: Arc::new(SurrealBotConfigRepository::new(
                core.clone(),
                owner_id.clone(),
            )),
            managed_subagents: Arc::new(SurrealManagedSubagentRepository::new(
                core.clone(),
                owner_id.clone(),
            )),
            delegation: Arc::new(crate::SurrealDelegationRepository::new(
                engine.clone(),
                owner_id.clone(),
            )),
            desktop: Arc::new(SurrealDesktopRepository::new(
                engine.clone(),
                owner_id.clone(),
            )),
            tasks: Arc::new(SurrealTaskRepository::new(core.clone(), owner_id.clone())),
            mcp_tasks: Arc::new(SurrealMcpTaskRepository::new(
                engine.clone(),
                owner_id.clone(),
            )),
            war_rooms: Arc::new(SurrealWarRoomRepository::new(engine.clone())),
            capability_ledger: Arc::new(SurrealCapabilityLedger::new(
                engine.clone(),
                owner_id.clone(),
            )),
            routing: Arc::new(SurrealRoutingRepository::new(
                core.clone(),
                owner_id.clone(),
            )),
            goals: Arc::new(SurrealGoalRepository::new(core.clone(), owner_id.clone())),
            scorecards: Arc::new(SurrealScorecardRepository::new(
                engine.clone(),
                owner_id.clone(),
            )),
            goal_contracts: Arc::new(SurrealGoalContractRepository::new(
                core.clone(),
                owner_id.clone(),
            )),
            tool_ledger: Arc::new(SurrealToolLedgerRepository::new(
                core.clone(),
                owner_id.clone(),
            )),
            approvals: Arc::new(SurrealApprovalRepository::new(
                core.clone(),
                owner_id.clone(),
            )),
            audit: Arc::new(SurrealAuditRepository::new(core.clone())),
            artifacts: Arc::new(SurrealArtifactRepository::new(
                engine.clone(),
                owner_id.clone(),
            )),
            file_intents: Arc::new(SurrealFileIntentRepository::new(
                engine.clone(),
                owner_id.clone(),
            )),
            scheduled_jobs: Arc::new(SurrealScheduledJobRepository::new(engine.clone())),
            cron: Arc::new(SurrealCronRepository::new(engine.clone(), owner_id.clone())),
            usage: Arc::new(SurrealUsageRepository::new(core.clone(), owner_id.clone())),
            identity: Arc::new(identity_adapter.clone()),
            learning: Arc::new(SurrealLearningRepository::new(engine.clone())),
            ownership: Arc::new(identity_adapter),
            automations: Arc::new(SurrealAutomationRepository::new(
                engine.clone(),
                owner_id.clone(),
            )),
            notifications: Arc::new(SurrealNotificationRepository::new(
                core.clone(),
                owner_id.clone(),
            )),
            operations: Arc::new(SurrealOperationsRepository::new(engine.clone())),
            repair: Arc::new(SurrealRepairRepository::new(engine.clone())),
            estops: Arc::new(SurrealEstopRepository::new(engine.clone())),
            peers: Arc::new(SurrealPeerRepository::new(
                core.clone(),
                crate::peers::NETWORK_OWNER,
            )),
            projects: Arc::new(SurrealProjectRepository::new(
                engine.clone(),
                owner_id.clone(),
            )),
            proactive_candidates: Arc::new(SurrealProactiveCandidateRepository::new(
                engine.clone(),
            )),
            mods: Arc::new(SurrealModRepository::new(engine.clone())),
            skills: Arc::new(SurrealSkillRepository::new(engine.clone())),
            evolution: SurrealEvolutionRepository::new(engine.clone()).scoped_to(&owner_id),
            assistants: Arc::new(SurrealAssistantRepository::new(
                engine.clone(),
                owner_id.clone(),
                Arc::new(SurrealBotRepository::new(core.clone(), owner_id.clone())),
                Arc::new(SurrealConversationRepository::new(
                    core.clone(),
                    owner_id.clone(),
                )),
                Arc::new(SurrealRunRepository::new(core.clone(), owner_id.clone())),
            )),
            capabilities: Arc::new(SurrealCapabilityRepository::new(engine.clone())),
            company_os: Arc::new(SurrealCompanyOsRepository::new(engine.clone())),
            workflows: Arc::new(SurrealWorkflowRepository::new(engine.clone())),
            group_graph: Arc::new(SurrealGroupGraphRepository::new(
                engine.clone(),
                owner_id.clone(),
            )),
            plan_evolution: Arc::new(SurrealPlanEvolutionRepository::new(
                engine.clone(),
                owner_id.clone(),
            )),
            assessments: Arc::new(SurrealAssessmentRepository::new(
                engine.clone(),
                owner_id.clone(),
            )),
            scopes: Arc::new(SurrealScopeRepository::new(
                engine.clone(),
                owner_id.clone(),
            )),
            worktrees: Arc::new(SurrealWorktreeRepository::new(
                engine.clone(),
                owner_id.clone(),
            )),
            session_snapshots: Arc::new(SurrealSessionSnapshotRepository::new(
                engine.clone(),
                owner_id.clone(),
            )),
            provider_diagnostics: Arc::new(SurrealProviderDiagnosticsRepository::new(
                engine.clone(),
                owner_id.clone(),
            )),
            run_recovery: Arc::new(SurrealRunRecoveryRepository::new(
                engine.clone(),
                owner_id.clone(),
            )),
            runtime_config: Arc::new(SurrealRuntimeConfigRepository::new(core.clone())),
            overnight_runs: Arc::new(SurrealOvernightRunRepository::new(
                engine.clone(),
                owner_id.clone(),
            )),
            unification: Arc::new(crate::SurrealUnificationRepository::new(engine.clone())),
        }
    }

    pub fn scoped_to(&self, owner_id: &str) -> Self {
        let owner_id = owner_id.to_owned();
        let core = self.core.clone();
        let memory_store = self.memory_store.clone();

        Self {
            autopilot: self.autopilot.scoped_to(&owner_id),
            batches: self.batches.scoped_to(&owner_id),
            board: self.board.clone(),
            effects: self.effects.scoped_to(&owner_id),
            jobs: self.jobs.scoped_to(&owner_id),
            engine: self.engine.clone(),
            health: self.health.clone(),
            experts: self.experts.clone(),
            core,
            memory_store: memory_store.clone(),
            memory: memory_store.scoped_to(&owner_id),
            conversations: Arc::new(SurrealConversationRepository::new(
                self.core.clone(),
                owner_id.clone(),
            )),
            cross_session: self.cross_session.scoped_to(&owner_id),
            session_search: Arc::new(SurrealSessionSearchRepository::new(
                self.engine.clone(),
                owner_id.clone(),
            )),
            context_windows: self.context_windows.clone(),
            runs: Arc::new(SurrealRunRepository::new(
                self.core.clone(),
                owner_id.clone(),
            )),
            bots: Arc::new(SurrealBotRepository::new(
                self.core.clone(),
                owner_id.clone(),
            )),
            swarms: Arc::new(SurrealSwarmRepository::new(
                self.core.clone(),
                owner_id.clone(),
                Arc::new(SurrealTaskRepository::new(
                    self.core.clone(),
                    owner_id.clone(),
                )),
            )),
            agent_messages: Arc::new(SurrealAgentMessageRepository::new(
                self.core.clone(),
                owner_id.clone(),
            )),
            bot_config: Arc::new(SurrealBotConfigRepository::new(
                self.core.clone(),
                owner_id.clone(),
            )),
            managed_subagents: Arc::new(SurrealManagedSubagentRepository::new(
                self.core.clone(),
                owner_id.clone(),
            )),
            delegation: Arc::new(crate::SurrealDelegationRepository::new(
                self.engine.clone(),
                owner_id.clone(),
            )),
            desktop: self.desktop.scoped_to(&owner_id),
            tasks: Arc::new(SurrealTaskRepository::new(
                self.core.clone(),
                owner_id.clone(),
            )),
            routing: Arc::new(SurrealRoutingRepository::new(
                self.core.clone(),
                owner_id.clone(),
            )),
            goals: Arc::new(SurrealGoalRepository::new(
                self.core.clone(),
                owner_id.clone(),
            )),
            scorecards: Arc::new(SurrealScorecardRepository::new(
                self.engine.clone(),
                owner_id.clone(),
            )),
            goal_contracts: Arc::new(SurrealGoalContractRepository::new(
                self.core.clone(),
                owner_id.clone(),
            )),
            tool_ledger: Arc::new(SurrealToolLedgerRepository::new(
                self.core.clone(),
                owner_id.clone(),
            )),
            approvals: Arc::new(SurrealApprovalRepository::new(
                self.core.clone(),
                owner_id.clone(),
            )),
            audit: self.audit.clone(),
            artifacts: Arc::new(SurrealArtifactRepository::new(
                self.engine.clone(),
                owner_id.clone(),
            )),
            file_intents: Arc::new(SurrealFileIntentRepository::new(
                self.engine.clone(),
                owner_id.clone(),
            )),
            scheduled_jobs: self.scheduled_jobs.scoped_to(&owner_id),
            cron: Arc::new(SurrealCronRepository::new(
                self.engine.clone(),
                owner_id.clone(),
            )),
            usage: Arc::new(SurrealUsageRepository::new(
                self.core.clone(),
                owner_id.clone(),
            )),
            identity: self.identity.clone(),
            learning: self.learning.clone(),
            ownership: self.ownership.clone(),
            automations: Arc::new(SurrealAutomationRepository::new(
                self.engine.clone(),
                owner_id.clone(),
            )),
            notifications: Arc::new(SurrealNotificationRepository::new(
                self.core.clone(),
                owner_id.clone(),
            )),
            operations: self.operations.clone(),
            repair: self.repair.clone(),
            estops: self.estops.clone(),
            peers: self.peers.clone(),
            projects: Arc::new(SurrealProjectRepository::new(
                self.engine.clone(),
                owner_id.clone(),
            )),
            proactive_candidates: Arc::new(SurrealProactiveCandidateRepository::new(
                self.engine.clone(),
            )),
            mods: self.mods.clone(),
            skills: self.skills.clone(),
            evolution: self.evolution.scoped_to(&owner_id),
            assistants: Arc::new(SurrealAssistantRepository::new(
                self.engine.clone(),
                owner_id.clone(),
                self.bots.scoped_to(&owner_id),
                self.conversations.scoped_to(&owner_id),
                self.runs.scoped_to(&owner_id),
            )),
            capabilities: self.capabilities.clone(),
            company_os: Arc::new(SurrealCompanyOsRepository::new(self.engine.clone())),
            workflows: self.workflows.clone(),
            group_graph: Arc::new(SurrealGroupGraphRepository::new(
                self.engine.clone(),
                owner_id.clone(),
            )),
            plan_evolution: Arc::new(SurrealPlanEvolutionRepository::new(
                self.engine.clone(),
                owner_id.clone(),
            )),
            assessments: Arc::new(SurrealAssessmentRepository::new(
                self.engine.clone(),
                owner_id.clone(),
            )),
            scopes: Arc::new(SurrealScopeRepository::new(
                self.engine.clone(),
                owner_id.clone(),
            )),
            worktrees: Arc::new(SurrealWorktreeRepository::new(
                self.engine.clone(),
                owner_id.clone(),
            )),
            session_snapshots: Arc::new(SurrealSessionSnapshotRepository::new(
                self.engine.clone(),
                owner_id.clone(),
            )),
            provider_diagnostics: Arc::new(SurrealProviderDiagnosticsRepository::new(
                self.engine.clone(),
                owner_id.clone(),
            )),
            run_recovery: Arc::new(SurrealRunRecoveryRepository::new(
                self.engine.clone(),
                owner_id.clone(),
            )),
            runtime_config: self.runtime_config.clone(),
            overnight_runs: Arc::new(SurrealOvernightRunRepository::new(
                self.engine.clone(),
                owner_id.clone(),
            )),
            unification: self.unification.clone(),
            mcp_tasks: Arc::new(SurrealMcpTaskRepository::new(
                self.engine.clone(),
                owner_id.clone(),
            )),
            war_rooms: self.war_rooms.clone(),
            capability_ledger: Arc::new(SurrealCapabilityLedger::new(
                self.engine.clone(),
                owner_id.clone(),
            )),
        }
    }
}

/// Service name under which [`DesktopRepositoryHandle`] is registered.
///
/// A composition that owns the storage runtime registers the owner-scoped
/// desktop repository under this name, grants it to the desktop plugins in
/// their activation's `accessible_services`, and those plugins resolve it with
/// [`DESKTOP_REPOSITORY_SERVICE_KEY`].
pub const DESKTOP_REPOSITORY_SERVICE: &str = "phoenix.desktop.repository";

/// Typed key of the desktop record repository service.
pub const DESKTOP_REPOSITORY_SERVICE_KEY: ServiceKey<DesktopRepositoryHandle> =
    ServiceKey::new(DESKTOP_REPOSITORY_SERVICE);

/// Sized handle carrying `Arc<dyn DesktopRepository>` as a plugin service.
///
/// [`ServiceKey`] needs a sized service type and `dyn DesktopRepository` is
/// unsized, so the trait object travels inside this newtype - the same shape
/// as the other trait-object services in the plugin SDK (for example the
/// agent loop service).
#[derive(Clone)]
pub struct DesktopRepositoryHandle {
    repository: Arc<dyn DesktopRepository>,
}

impl DesktopRepositoryHandle {
    /// Wrap one owner-scoped desktop repository.
    #[must_use]
    pub fn new(repository: Arc<dyn DesktopRepository>) -> Self {
        Self { repository }
    }

    /// The wrapped owner-scoped repository.
    #[must_use]
    pub fn repository(&self) -> Arc<dyn DesktopRepository> {
        Arc::clone(&self.repository)
    }
}

impl std::fmt::Debug for DesktopRepositoryHandle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DesktopRepositoryHandle")
            .finish_non_exhaustive()
    }
}

/// Register `repository` on `context` for the desktop plugins to resolve.
///
/// # Errors
///
/// Returns the plugin error when the context lacks the `services.register`
/// permission, the service name is invalid, or a service of that name and
/// type is already registered.
pub fn register_desktop_repository(
    context: &PluginContext,
    repository: Arc<dyn DesktopRepository>,
) -> Result<(), PluginError> {
    context.register_service_key(
        &DESKTOP_REPOSITORY_SERVICE_KEY,
        Arc::new(DesktopRepositoryHandle::new(repository)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ExpertCatalogRow, MemoryRecordFilter, MemoryRow, NotificationRepository,
        OperationsRepository,
    };
    use std::any::{Any, TypeId};

    /// A normal plugin store receives only `Arc<dyn GroupGraphRepository>`.
    /// The admin trait is a distinct type, so none of its installation-wide
    /// methods can be called without explicitly binding it after checking the
    /// `storage.admin.unscoped` capability.
    #[tokio::test]
    async fn normal_plugin_store_never_binds_the_unscoped_group_graph_trait() {
        let repositories = SurrealRepositories::open_isolated("owner-a")
            .await
            .expect("repositories open over one isolated external database");
        let store = repositories.store_for_owner("owner-a");
        let normal: Arc<dyn GroupGraphRepository> = store.repositories().group_graph.clone();

        assert_eq!(
            normal.type_id(),
            TypeId::of::<Arc<dyn GroupGraphRepository>>()
        );
        assert_ne!(
            TypeId::of::<Arc<dyn GroupGraphRepository>>(),
            TypeId::of::<
                Arc<
                    dyn phoenix_storage_contracts::contracts::group_graph_repository::GroupGraphAdminRepository,
                >,
            >()
        );
        // The owner-scoped binding remains usable on the normal store path.
        assert!(normal
            .list_groups_for_owner("owner-a", 10)
            .await
            .expect("owner-scoped listing is available")
            .is_empty());
    }

    #[tokio::test]
    async fn surreal_expert_catalog_round_trips_ordered_configuration() {
        let repositories = SurrealRepositories::open_isolated(crate::LOCAL_OWNER_SCOPE)
            .await
            .expect("repositories open over one isolated external database");
        let expert = ExpertCatalogRow {
            id: "security".into(),
            name: "Security Reviewer".into(),
            domain: "security".into(),
            strengths: vec!["audit".into(), "threat modeling".into()],
            priority: 100,
            enabled: true,
            ordinal: 3,
        };
        repositories.experts.upsert_expert(&expert).await.unwrap();
        assert_eq!(
            repositories.experts.list_experts().await.unwrap(),
            vec![expert]
        );
        assert!(repositories
            .experts
            .remove_expert("security")
            .await
            .unwrap());
        assert!(repositories
            .experts
            .list_experts()
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn surreal_expert_catalog_initializes_only_once_even_when_emptied() {
        let repositories = SurrealRepositories::open_isolated(crate::LOCAL_OWNER_SCOPE)
            .await
            .expect("repositories open over one isolated external database");
        let default = ExpertCatalogRow {
            id: "compiler".into(),
            name: "Compiler Engineer".into(),
            domain: "compiler".into(),
            strengths: vec!["rust".into()],
            priority: 0,
            enabled: true,
            ordinal: 0,
        };
        repositories
            .experts
            .initialize_experts(std::slice::from_ref(&default))
            .await
            .unwrap();
        assert_eq!(
            repositories.experts.list_experts().await.unwrap(),
            vec![default.clone()]
        );
        repositories
            .experts
            .remove_expert("compiler")
            .await
            .unwrap();
        repositories
            .experts
            .initialize_experts(&[default])
            .await
            .unwrap();
        assert!(repositories
            .experts
            .list_experts()
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn isolated_composition_opens_one_schema_and_binds_memory_owner() {
        let repositories = SurrealRepositories::open_isolated("owner-a")
            .await
            .expect("repositories open over one isolated external database");

        let records = repositories
            .memory
            .list_memory_records(&MemoryRecordFilter::default(), 10)
            .await
            .expect("owner-bound memory repository can query its schema");
        assert!(records.is_empty());

        let native = repositories
            .memory_store
            .list("owner-a", "default", 10)
            .await
            .expect("native memory interface can query the same schema");
        assert!(native.is_empty());

        let _runs: Arc<dyn RunRepository> = repositories.runs.clone();
        let _bots: Arc<dyn BotRepository> = repositories.bots.clone();
        let _tasks: Arc<dyn TaskRepository> = repositories.tasks.clone();
        let _usage: Arc<dyn UsageRepository> = repositories.usage.clone();
        let _notifications: Arc<dyn NotificationRepository> = repositories.notifications.clone();
        let _operations: Arc<dyn OperationsRepository> = repositories.operations.clone();
        let _peers: Arc<dyn PeerRepository> = repositories.peers.clone();
        let _identity: Arc<dyn IdentityRepository> = repositories.identity.clone();
    }

    #[tokio::test]
    async fn scoped_compositions_share_engine_but_isolate_owner_data() {
        let installation = SurrealRepositories::open_isolated("bootstrap-owner")
            .await
            .expect("one installation database opens");
        let owner_a = installation.scoped_to("owner-a");
        let owner_b = installation.scoped_to("owner-b");

        let mut memory = MemoryRow::new(
            "owner-a-memory",
            "semantic",
            "default",
            "private owner a record",
        );
        memory.importance = 0.9;
        memory.salience = 0.8;
        owner_a
            .memory
            .insert_memory_record(&memory, "private owner a record")
            .await
            .expect("owner a can persist a memory record");

        assert_eq!(owner_a.engine.namespace(), owner_b.engine.namespace());
        assert_eq!(owner_a.engine.database(), owner_b.engine.database());
        assert!(Arc::ptr_eq(&installation.peers, &owner_a.peers));
        assert!(Arc::ptr_eq(&installation.peers, &owner_b.peers));
        assert_eq!(
            owner_a
                .memory
                .list_memory_records(&MemoryRecordFilter::default(), 10)
                .await
                .unwrap()
                .len(),
            1
        );
        assert!(owner_b
            .memory
            .list_memory_records(&MemoryRecordFilter::default(), 10)
            .await
            .unwrap()
            .is_empty());
        assert!(Arc::ptr_eq(&installation.identity, &owner_a.identity));
    }

    #[tokio::test]
    async fn delegated_run_heartbeats_use_the_owner_scoped_primary_run_repository() {
        let repositories = SurrealRepositories::open_isolated("heartbeat-owner")
            .await
            .expect("the primary SurrealDB repositories open");
        let thread = phoenix_core::ThreadId::new();
        repositories
            .conversations
            .create_thread(thread, Some("delegated run"), None)
            .await
            .expect("the run thread is owned by this repository");
        let run = phoenix_core::RunId::new();
        repositories
            .runs
            .create_run_with_parent(run, thread, "delegated task", None)
            .await
            .expect("the run is persisted in the primary run table");

        assert!(repositories
            .runs
            .append_agent_heartbeat(run, "delegated agent is still working")
            .await
            .expect("a heartbeat is persisted"));
        assert!(!repositories
            .runs
            .append_agent_heartbeat(run, "duplicate immediate heartbeat")
            .await
            .expect("the heartbeat rate limit is evaluated atomically"));
        let events = repositories
            .runs
            .list_events_after(run, 0, 20)
            .await
            .expect("the heartbeat is readable from the primary event journal");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, "agent.heartbeat");
    }

    #[tokio::test]
    async fn run_repository_counts_subtree_tool_calls_on_surreal() {
        let repositories = SurrealRepositories::open_isolated("budget-owner")
            .await
            .expect("the primary SurrealDB repositories open");
        let thread = phoenix_core::ThreadId::new();
        repositories
            .conversations
            .create_thread(thread, Some("budget tree"), None)
            .await
            .unwrap();
        let root = phoenix_core::RunId::new();
        repositories
            .runs
            .create_run_with_parent(root, thread, "parent", None)
            .await
            .unwrap();
        let child = phoenix_core::RunId::new();
        repositories
            .runs
            .create_run_with_parent(child, thread, "child", Some(root))
            .await
            .unwrap();
        let mut children = vec![child];
        for index in 0..130 {
            let child = phoenix_core::RunId::new();
            repositories
                .runs
                .create_run_with_parent(child, thread, &format!("child {index}"), Some(root))
                .await
                .unwrap();
            children.push(child);
        }

        for run_id in [root, child, *children.last().unwrap()] {
            repositories
                .runs
                .append_event(&crate::EventRow {
                    id: phoenix_core::EventId::new().to_string(),
                    run_id: run_id.to_string(),
                    seq: 0,
                    kind: "tool.requested".into(),
                    severity: "info".into(),
                    message: "tool request".into(),
                    payload: "{}".into(),
                    created_at: chrono::Utc::now().to_rfc3339(),
                })
                .await
                .unwrap();
        }
        repositories
            .runs
            .append_event(&crate::EventRow {
                id: phoenix_core::EventId::new().to_string(),
                run_id: child.to_string(),
                seq: 0,
                kind: "tool.completed".into(),
                severity: "info".into(),
                message: "tool completed".into(),
                payload: "{}".into(),
                created_at: chrono::Utc::now().to_rfc3339(),
            })
            .await
            .unwrap();

        assert_eq!(
            repositories
                .runs
                .subtree_tool_call_count(root)
                .await
                .unwrap(),
            3
        );
    }
}
