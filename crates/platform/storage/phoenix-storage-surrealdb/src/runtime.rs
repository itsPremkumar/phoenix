//! One-engine composition for Phoenix's SurrealDB repositories.
//!
//! Opening each adapter independently is easy to get wrong: callers can end up with
//! different namespaces, databases, or even different local paths in one process.
//! This composition opens the schema exactly once and builds every currently
//! available adapter over that same engine. Owner-aware repositories are bound to
//! the supplied owner at construction time.
//!
//! A shared composition is not proof of complete application parity. Required
//! operations, ownership, concurrency, migration, and recovery behavior must pass
//! their release gates; incomplete operations remain explicit failures.

use std::sync::Arc;

use crate::{
    AgentMessageRepository, ApprovalRepository, ArtifactRepository, AssessmentRepository,
    AssistantRepository, AuditReadRepository, AutomationRepository, BotConfigRepository,
    BotRepository, BoardRepository, CapabilityLedger, CapabilityRepository, CompanyOsRepository,
    ContextWindowRepository, ConversationRepository, CronRepository, CrossSessionRepository,
    EstopRepository, EvolutionRepository, ExpertRepository, FileIntentRepository,
    GoalContractRepository, GoalRepository, GroupGraphRepository, IdentityRepository,
    LearningRepository, ManagedSubagentRepository, McpTaskRepository, MemoryRepository,
    ModRepository, NotificationRepository, OperationsRepository, OvernightRunRepository,
    OwnershipRepository, PeerRepository, PlanEvolutionRepository, ProactiveCandidateRepository,
    ProjectRepository, ProviderDiagnosticsRepository, RepairRepository, RoutingRepository,
    RunRecoveryRepository, RunRepository, ScheduledJobRepository, ScopeRepository,
    ScorecardRepository, SessionSearchRepository, SessionSnapshotRepository, SkillRepository,
    StorageHealthRepository, SwarmRepository, TaskRepository, ToolLedgerRepository,
    UsageRepository, WarRoomRepository, WorkflowRepository, WorktreeRepository,
};

use crate::{
    SurrealAgentMessageRepository, SurrealApprovalRepository, SurrealArtifactRepository,
    SurrealAssessmentRepository, SurrealAssistantRepository, SurrealAuditRepository,
    SurrealAutomationRepository, SurrealBotConfigRepository, SurrealBotRepository,
    SurrealCapabilityLedger, SurrealCapabilityRepository, SurrealCompanyOsRepository,
    SurrealConfig, SurrealContextWindowRepository, SurrealConversationRepository, SurrealCoreStore,
    SurrealCronRepository, SurrealCrossSessionRepository, SurrealEngine, SurrealEstopRepository,
    SurrealBoardRepository,
    SurrealEvolutionRepository, SurrealExpertRepository, SurrealFileIntentRepository,
    SurrealGoalContractRepository, SurrealGoalRepository, SurrealGroupGraphRepository,
    SurrealIdentityRepository, SurrealLearningRepository, SurrealManagedSubagentRepository,
    SurrealMcpTaskRepository, SurrealMemoryStore, SurrealModRepository,
    SurrealNotificationRepository, SurrealOperationsRepository, SurrealOvernightRunRepository,
    SurrealPeerRepository, SurrealPlanEvolutionRepository, SurrealProactiveCandidateRepository,
    SurrealProjectRepository, SurrealProviderDiagnosticsRepository, SurrealRepairRepository,
    SurrealResult, SurrealRoutingRepository, SurrealRunRecoveryRepository, SurrealRunRepository,
    SurrealScheduledJobRepository, SurrealScopeRepository, SurrealScorecardRepository,
    SurrealSessionSearchRepository, SurrealSessionSnapshotRepository, SurrealSkillRepository,
    SurrealSwarmRepository, SurrealTaskRepository, SurrealToolLedgerRepository,
    SurrealUsageRepository, SurrealWarRoomRepository, SurrealWorkflowRepository,
    SurrealWorktreeRepository,
};

/// Repository adapters that share one opened SurrealDB engine.
#[derive(Clone)]
pub struct SurrealRepositories {
    pub autopilot: Arc<dyn crate::autopilot::AutopilotRepository>,
    pub batches: Arc<dyn crate::batches::BatchRepository>,
    /// Inter-agent coordination-board messages.
    pub board: Arc<dyn BoardRepository>,
    pub effects: Arc<dyn crate::effects::EffectsRepository>,
    pub jobs: Arc<dyn crate::contracts::JobRepository>,
    /// The common database engine, useful for native SurrealQL and database features.
    pub engine: SurrealEngine,
    /// Database liveness/readiness checks on the same engine.
    pub health: Arc<dyn StorageHealthRepository>,
    /// Installation-level expert routing catalog.
    pub experts: Arc<dyn ExpertRepository>,
    /// The transactional storage facade used by the typed repositories.
    pub core: SurrealCoreStore,
    /// Native memory and graph API, including SurrealDB-specific hybrid retrieval.
    pub memory_store: SurrealMemoryStore,
    /// Backend-neutral, owner-bound memory repository for existing Phoenix services.
    pub memory: Arc<dyn MemoryRepository>,
    /// Owner-bound conversation persistence.
    pub conversations: Arc<dyn ConversationRepository>,
    /// Cross-session presence registry and durable message plane.
    pub cross_session: Arc<dyn CrossSessionRepository>,
    /// Owner-bound FULLTEXT/BM25 search over the conversation transcript.
    pub session_search: Arc<dyn SessionSearchRepository>,
    /// Context-window persistence.
    pub context_windows: Arc<dyn ContextWindowRepository>,
    /// Owner-bound run persistence.
    pub runs: Arc<dyn RunRepository>,
    /// Owner-bound workforce bot profiles, revisions, events, and usage views.
    pub bots: Arc<dyn BotRepository>,
    /// Owner-bound swarm lifecycle, membership, assigned-task, and event persistence.
    pub swarms: Arc<dyn SwarmRepository>,
    /// Owner-bound direct and swarm messages for the workforce control plane.
    pub agent_messages: Arc<dyn AgentMessageRepository>,
    /// Owner-bound bot model settings and routines.
    pub bot_config: Arc<dyn BotConfigRepository>,
    /// Owner-bound adopted-subagent checkpoints and results.
    pub managed_subagents: Arc<dyn ManagedSubagentRepository>,
    /// Owner-bound task persistence.
    pub tasks: Arc<dyn TaskRepository>,
    /// Owner-bound durable handles for remote ordinary-MCP tasks.
    pub mcp_tasks: Arc<dyn McpTaskRepository>,
    /// Installation-local war-room deliberation and transcript storage.
    pub war_rooms: Arc<dyn WarRoomRepository>,
    /// Durable capability ledger used by the Alpha-parity route modules.
    pub capability_ledger: Arc<dyn CapabilityLedger>,
    /// Owner-bound routing decision persistence.
    pub routing: Arc<dyn RoutingRepository>,
    /// Owner-bound goal loop persistence.
    pub goals: Arc<dyn GoalRepository>,
    /// Owner-bound turn scorecards: the self-review verdict and efficacy scores
    /// the review fork files after each reviewed turn.
    pub scorecards: Arc<dyn ScorecardRepository>,
    /// Owner-bound goal-integrity persistence.
    pub goal_contracts: Arc<dyn GoalContractRepository>,
    /// Owner-bound tool invocation ledger.
    pub tool_ledger: Arc<dyn ToolLedgerRepository>,
    /// Unified SurrealDB 4.0 repository for skills, souls, prompt history, preferences, and cursors.
    pub unification: Arc<crate::SurrealUnificationRepository>,
    /// Owner-bound approval persistence.
    pub approvals: Arc<dyn ApprovalRepository>,
    /// Cursor-addressable audit event reads from the same engine.
    pub audit: Arc<dyn AuditReadRepository>,
    /// Owner-bound artifact lineage and content-digest history.
    pub artifacts: Arc<dyn ArtifactRepository>,
    /// SurrealDB-only file write reservations and conflict history.
    pub file_intents: Arc<dyn FileIntentRepository>,
    /// Scheduled jobs and their at-most-once occurrence ledger.
    pub scheduled_jobs: Arc<dyn ScheduledJobRepository>,
    /// Owner-bound cron API jobs and execution history.
    pub cron: Arc<dyn CronRepository>,
    /// Owner-bound provider usage journal and run accounting.
    pub usage: Arc<dyn UsageRepository>,
    /// Identity and ownership use the same database and schema.
    pub identity: Arc<dyn IdentityRepository>,
    /// Feedback evidence, deterministic decisions, and installation-level beliefs.
    pub learning: Arc<dyn LearningRepository>,
    /// Ownership view from the same identity adapter.
    pub ownership: Arc<dyn OwnershipRepository>,
    /// Automation persistence over the same engine. The repository's contract accepts
    /// owner ids per row/query rather than binding one owner at construction.
    pub automations: Arc<dyn AutomationRepository>,
    /// Owner-bound operator notifications and preferences.
    pub notifications: Arc<dyn NotificationRepository>,
    /// Installation-level benchmark, credential-request, and RSI calibration records.
    pub operations: Arc<dyn OperationsRepository>,
    /// Durable operator repair attempts and handoffs.
    pub repair: Arc<dyn RepairRepository>,
    /// Global and owner-scope emergency-stop history.
    pub estops: Arc<dyn EstopRepository>,
    /// Owner-bound peer identity, invite, pairing and delivery-receipt persistence.
    pub peers: Arc<dyn PeerRepository>,
    /// Owner-scoped project CRUD persistence.
    pub projects: Arc<dyn ProjectRepository>,
    /// Owner-scoped proactive candidate agenda.
    pub proactive_candidates: Arc<dyn ProactiveCandidateRepository>,
    /// Ordered mod policy rules, the durable hold queue, and its audit ledger.
    pub mods: Arc<dyn ModRepository>,
    /// Installed skill metadata and its curation, version, usage and graph records.
    pub skills: Arc<dyn SkillRepository>,
    /// Self-evolution experiments, evidence, candidate lifecycle, and promotion history.
    pub evolution: Arc<dyn EvolutionRepository>,
    /// OpenAI-compatible assistant/thread/run mappings over native Phoenix records.
    pub assistants: Arc<dyn AssistantRepository>,
    /// Installation-level capability profiles, observations and compositions.
    pub capabilities: Arc<dyn CapabilityRepository>,
    /// Owner-scoped Company OS aggregate and append-only tick ledger.
    pub company_os: Arc<dyn CompanyOsRepository>,
    /// Installation-level durable workflow plans, runs, events and triggers.
    pub workflows: Arc<dyn WorkflowRepository>,
    /// Nested-group parent links and relay provenance.
    pub group_graph: Arc<dyn GroupGraphRepository>,
    /// Owner-bound versioned plan evolution during execution.
    pub plan_evolution: Arc<dyn PlanEvolutionRepository>,
    /// Owner-bound goal assessment and hill-climbing ledger.
    pub assessments: Arc<dyn AssessmentRepository>,
    /// Owner-bound declared file/artifact scope registry and enforcement.
    pub scopes: Arc<dyn ScopeRepository>,
    /// Owner-bound isolated worktree tracking and integration.
    pub worktrees: Arc<dyn WorktreeRepository>,
    /// Owner-bound durable session snapshots and import adapters.
    pub session_snapshots: Arc<dyn SessionSnapshotRepository>,
    /// Owner-bound provider diagnostics and routing.
    pub provider_diagnostics: Arc<dyn ProviderDiagnosticsRepository>,
    /// Owner-bound persistent run recovery and reconciliation.
    pub run_recovery: Arc<dyn RunRecoveryRepository>,
    /// Owner-bound background/overnight run control.
    pub overnight_runs: Arc<dyn OvernightRunRepository>,
}

impl SurrealRepositories {
    /// Compatibility callers use the same engine-backed adapters as typed services.
    /// This does not open a second connection or create a fallback datastore.
    pub fn storage_contracts(&self) -> crate::Repositories {
        crate::Repositories {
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

    /// Rebind every owner-aware adapter before constructing a facade.
    pub fn store_for_owner(&self, owner_id: &str) -> crate::Store {
        let repositories = self.scoped_to(owner_id);
        crate::Store::from_repositories_for_owner(repositories.storage_contracts(), owner_id)
    }

    /// Open the configured database, apply its schema, and bind owner-aware adapters.
    pub async fn open(config: &SurrealConfig, owner_id: impl Into<String>) -> SurrealResult<Self> {
        let engine = SurrealEngine::open(config).await?;
        Ok(Self::from_engine(engine, owner_id))
    }

    /// Open a fresh in-memory database for tests and ephemeral local operation.
    pub async fn open_in_memory(owner_id: impl Into<String>) -> SurrealResult<Self> {
        let engine = SurrealEngine::open_in_memory().await?;
        Ok(Self::from_engine(engine, owner_id))
    }

    /// Compose all currently implemented adapters over an already-open engine.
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
            automations: Arc::new(SurrealAutomationRepository::new(engine.clone())),
            notifications: Arc::new(SurrealNotificationRepository::new(
                core.clone(),
                owner_id.clone(),
            )),
            operations: Arc::new(SurrealOperationsRepository::new(engine.clone())),
            repair: Arc::new(SurrealRepairRepository::new(engine.clone())),
            estops: Arc::new(SurrealEstopRepository::new(engine.clone())),
            // The legacy peer tables describe the local installation, not a signed-in
            // account. Keep one stable owner across account-scoped API compositions.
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
            group_graph: Arc::new(SurrealGroupGraphRepository::new(engine.clone())),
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
            overnight_runs: Arc::new(SurrealOvernightRunRepository::new(
                engine.clone(),
                owner_id.clone(),
            )),
            unification: Arc::new(crate::SurrealUnificationRepository::new(engine.clone())),
        }
    }

    /// Bind a fresh set of owner-aware adapters to an authenticated Phoenix owner.
    ///
    /// Identity, ownership, automations, audit and the shared engine are installation
    /// scoped and therefore remain shared. Data repositories are rebuilt over the same
    /// engine and schema with the supplied owner, so callers do not have to reopen the
    /// local SurrealKV directory or accidentally create a second database connection.
    pub fn scoped_to(&self, owner_id: &str) -> Self {
        let owner_id = owner_id.to_owned();
        let core = self.core.clone();
        let memory_store = self.memory_store.clone();

        Self {
            autopilot: self.autopilot.scoped_to(&owner_id),
            batches: self.batches.scoped_to(&owner_id),
            // The board is installation scoped: agents coordinate across owners.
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
            cross_session: self.cross_session.clone(),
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
            automations: self.automations.clone(),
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
            group_graph: self.group_graph.clone(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ExpertCatalogRow, ExpertRepository, MemoryRecordFilter, MemoryRow, NotificationRepository,
        OperationsRepository,
    };

    #[tokio::test]
    async fn surreal_expert_catalog_round_trips_ordered_configuration() {
        let repositories = SurrealRepositories::open_in_memory(crate::LOCAL_OWNER_SCOPE)
            .await
            .expect("repositories open over one in-memory database");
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
        let repositories = SurrealRepositories::open_in_memory(crate::LOCAL_OWNER_SCOPE)
            .await
            .expect("repositories open over one in-memory database");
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
            .initialize_experts(&[default.clone()])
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
    async fn in_memory_composition_opens_one_schema_and_binds_memory_owner() {
        let repositories = SurrealRepositories::open_in_memory("owner-a")
            .await
            .expect("repositories open over one in-memory database");

        let records = repositories
            .memory
            .list_memory_records(&MemoryRecordFilter::default(), 10)
            .await
            .expect("owner-bound memory repository can query its schema");
        assert!(records.is_empty());

        // The native and generic memory interfaces intentionally share the same engine.
        let native = repositories
            .memory_store
            .list("owner-a", "default", 10)
            .await
            .expect("native memory interface can query the same schema");
        assert!(native.is_empty());

        // Assert the adapters remain usable through their backend-neutral contracts.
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
        let installation = SurrealRepositories::open_in_memory("bootstrap-owner")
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
        let repositories = SurrealRepositories::open_in_memory("heartbeat-owner")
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
        let repositories = SurrealRepositories::open_in_memory("budget-owner")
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
