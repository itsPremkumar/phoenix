#![allow(unused_imports, unused_mut, unused_variables, dead_code)]

pub use phoenix_storage_artifacts::artifact;
pub mod attachment_store;
pub mod backup;
pub mod bucket_store;
pub mod changefeed;
pub use phoenix_storage_artifacts::checkpoint;
pub mod company_project_recall;
pub mod config;
pub mod connection;
pub use connection as engine;
pub mod continuity;
pub mod error;
#[path = "schema/execution_schema.rs"]
mod execution_schema;
pub mod live_hub;
pub mod memory_substrate;
pub mod persistence;
pub mod recall;
pub use phoenix_storage_records::records;
pub mod runtime;
pub use phoenix_storage_schema::schema;
pub mod support;
pub mod working_memory;

pub use config::{SurrealConfig, SurrealEndpoint};
pub use engine::SurrealEngine;
pub use error::{SurrealError, SurrealResult};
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
pub use runtime::SurrealRepositories;

pub const ENGINE_VERSION: &str = "4.0.0";

pub mod compat;
pub mod contracts;
pub mod delegation_repository;
pub use delegation_repository::SurrealDelegationRepository;
pub mod repositories;
pub use contracts::*;

pub use recall::{
    recall_hybrid, RecallHit as HybridRecallHit, RecallQuery as HybridRecallQuery,
    RecallWeights as HybridRecallWeights,
};

pub use repositories::{
    automation, autopilot_repository, batch_repository, conversation, core, effects_repository,
    file_intents, graph_repository, job_repository, memory, proactive_repository,
    scheduled_repository, session_search, swarm_repository, unification, war_room_repository,
};
pub use repositories::unification::{
    OperatorPrefRecord, PluginStateRecord, PromptHistoryRecord, ReadCursorRecord, SkillDocRecord,
    SoulDocRecord, SurrealUnificationRepository,
};
