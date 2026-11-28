//! Composition root extracted from phoenix-storage-surrealdb.

#![allow(unused_imports, unused_mut, unused_variables, dead_code, ambiguous_glob_reexports)]

pub use phoenix_storage_contracts::*;
pub use phoenix_storage_core_repos::*;
pub use phoenix_storage_memory_graph::*;
pub use phoenix_storage_company_repos::*;
pub use phoenix_storage_evolution_repos::*;
pub use phoenix_storage_governance_repos::*;
pub use phoenix_storage_swarm_repos::*;
pub use phoenix_storage_work_repos::*;
pub use phoenix_storage_memory_records::*;
pub use phoenix_storage_misc_repos::*;
pub use phoenix_storage_continuity::*;
pub use phoenix_storage_persistence::*;
pub use phoenix_storage_artifacts::*;
pub use phoenix_storage_attachments::*;
pub use phoenix_storage_live::*;
pub use phoenix_storage_backup::*;
pub use phoenix_surreal_engine::*;
pub use phoenix_storage_records::records;
pub use phoenix_storage_schema::schema;

pub mod repositories {
    pub use phoenix_storage_contracts::repositories::*;
    pub use phoenix_storage_core_repos::repositories::*;
    pub use phoenix_storage_memory_graph::repositories::*;
    pub use phoenix_storage_company_repos::repositories::*;
    pub use phoenix_storage_evolution_repos::repositories::*;
    pub use phoenix_storage_governance_repos::repositories::*;
    pub use phoenix_storage_swarm_repos::repositories::*;
    pub use phoenix_storage_work_repos::repositories::*;
    pub use phoenix_storage_memory_records::repositories::*;
    pub use phoenix_storage_misc_repos::repositories::*;
}

pub use repositories::agent_message_repository::SurrealAgentMessageRepository;
pub use repositories::approval_repository::SurrealApprovalRepository;
pub use repositories::artifacts::SurrealArtifactRepository;
pub use repositories::assessment::SurrealAssessmentRepository;
pub use repositories::assistant_repository::SurrealAssistantRepository;
pub use repositories::audit_repository::SurrealAuditRepository;
pub use repositories::automation::SurrealAutomationRepository;
pub use repositories::autopilot_repository::SurrealAutopilotRepository;
pub use repositories::batch_repository::SurrealBatchRepository;
pub use repositories::board_repository::SurrealBoardRepository;
pub use repositories::bot_config_repository::SurrealBotConfigRepository;
pub use repositories::bot_repository::SurrealBotRepository;
pub use repositories::capability_ledger::SurrealCapabilityLedger;
pub use repositories::capability_repository::SurrealCapabilityRepository;
pub use repositories::company_os::SurrealCompanyOsRepository;
pub use repositories::context_windows::SurrealContextWindowRepository;
pub use repositories::conversation::SurrealConversationRepository;
pub use repositories::core::{
    ApprovalRecord, BotRecord, GoalLoopRecord, GoalLoopTurnRecord, GoalRecord, MessageRecord,
    ProjectCheckpointRecord, ProjectConflictRecord, ProjectCrewRecord, ProjectDecisionRecord,
    ProjectHandoffRecord, ProjectJournalRecord, ProjectLockRecord, ProjectLockRequestRecord,
    ProjectPresenceRecord, ProjectRecord, ProjectTrajectoryRecord, RoutingDecisionRecord,
    RunEventRecord, RunRecord, SurrealCoreStore, SwarmRecord, TaskDependencyEdgeRecord,
    TaskEventRecord, TaskRecord, TaskRouteRecord, ThreadRecord, ToolEffectReconciliationRecord,
    ToolInvocationRecord, UsageRecordRow, UsageTotalsRecord,
};
pub use repositories::cron_repository::SurrealCronRepository;
pub use repositories::cross_session::SurrealCrossSessionRepository;
pub use repositories::effects_repository::SurrealEffectsRepository;
pub use repositories::estop_repository::SurrealEstopRepository;
pub use repositories::evolution_repository::SurrealEvolutionRepository;
pub use repositories::expert_repository::SurrealExpertRepository;
pub use repositories::file_intents::SurrealFileIntentRepository;
pub use repositories::goal_contract_repository::SurrealGoalContractRepository;
pub use repositories::goal_repository::SurrealGoalRepository;
pub use repositories::graph_repository::{
    FusedGraphRow, GraphChunkRow, GraphClaimRow, GraphCommunityRow, GraphDocumentRow,
    GraphEntityRow, GraphRelationRow, GraphScope, GraphStats, MentionHitRow,
    SurrealGraphRepository,
};
pub use repositories::group_graph_repository::SurrealGroupGraphRepository;
// Root re-export so callers can import the capability-gated surface as
// `phoenix_storage_surrealdb::GroupGraphAdminRepository` (and the same path on
// this facade) without reaching into the contracts module.
pub use phoenix_storage_contracts::contracts::group_graph_repository::GroupGraphAdminRepository;
pub use repositories::identity::SurrealIdentityRepository;
pub use repositories::job_repository::SurrealJobRepository;
pub use repositories::learning_repository::SurrealLearningRepository;
pub use repositories::managed_subagent_repository::SurrealManagedSubagentRepository;
pub use repositories::mcp_task_repository::SurrealMcpTaskRepository;
pub use repositories::memory::{
    MemoryEdge, MemoryHit, MemoryRecord, RecallQuery, RecallResult, RecallTrace, SurrealMemoryStore,
};
pub use repositories::mod_repository::SurrealModRepository;
pub use repositories::notification_repository::SurrealNotificationRepository;
pub use repositories::operations_repository::SurrealOperationsRepository;
pub use repositories::overnight::SurrealOvernightRunRepository;
pub use repositories::peer_repository::SurrealPeerRepository;
pub use repositories::plan_evolution::SurrealPlanEvolutionRepository;
pub use repositories::proactive_repository::SurrealProactiveCandidateRepository;
pub use repositories::project_repository::SurrealProjectRepository;
pub use repositories::provider_diagnostics::SurrealProviderDiagnosticsRepository;
pub use repositories::repair_repository::SurrealRepairRepository;
pub use repositories::routing_repository::SurrealRoutingRepository;
pub use repositories::run_recovery::SurrealRunRecoveryRepository;
pub use repositories::run_repository::SurrealRunRepository;
pub use repositories::scheduled_repository::SurrealScheduledJobRepository;
pub use repositories::scope::SurrealScopeRepository;
pub use repositories::scorecard_repository::SurrealScorecardRepository;
pub use repositories::session_search::SurrealSessionSearchRepository;
pub use repositories::session_snapshot::SurrealSessionSnapshotRepository;
pub use repositories::skill_repository::SurrealSkillRepository;
pub use repositories::swarm_repository::SurrealSwarmRepository;
pub use repositories::task_repository::SurrealTaskRepository;
pub use repositories::tool_ledger::SurrealToolLedgerRepository;
pub use repositories::usage_repository::SurrealUsageRepository;
pub use repositories::war_room_repository::SurrealWarRoomRepository;
pub use repositories::workflow_repository::SurrealWorkflowRepository;
pub use repositories::worktree::SurrealWorktreeRepository;
pub use repositories::{
    automation, autopilot_repository, batch_repository, conversation, core, effects_repository,
    file_intents, graph_repository, job_repository, memory, proactive_repository,
    scheduled_repository, session_search, swarm_repository, unification, war_room_repository,
};
pub use repositories::unification::{
    OperatorPrefRecord, PluginStateRecord, PromptHistoryRecord, ReadCursorRecord, SkillDocRecord,
    SoulDocRecord, SurrealUnificationRepository,
};

pub use phoenix_storage_swarm_repos::delegation_repository;
pub use delegation_repository::SurrealDelegationRepository;
pub use runtime::SurrealRepositories;
pub use support::export;

pub mod compat {
    pub mod store;
}
pub use compat::store;
pub use compat::store::{Repositories, Store};

pub mod runtime;
pub mod support;

// `STORAGE_ADMIN_UNSCOPED_CAPABILITY` and `require_admin_group_graph` are
// re-exported from `phoenix_storage_contracts` via the glob above, so both
// `phoenix_storage_facade::require_admin_group_graph` and
// `phoenix_storage_surrealdb::require_admin_group_graph` resolve to the same
// single capability gate.
