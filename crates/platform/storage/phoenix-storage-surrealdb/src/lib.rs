//! Phoenix persistence: contracts, records, native repositories, connection, schema, and recovery.
#![allow(unused_imports, unused_mut, unused_variables, dead_code)]
//!
//! SurrealDB supplies this crate's runtime datastore. Consumers share repository
//! dependencies from `SurrealRepositories`; storage never imports service crates.
//! The compatibility facade is transitional, and remaining parity gaps are explicit.
//!
//! The former `phoenix-persistence`, `phoenix-checkpoint`, `phoenix-attachment-store`,
//! `phoenix-artifact` and `phoenix-continuity` crates now live here as the
//! [`persistence`], [`checkpoint`], [`attachment_store`], [`artifact`] and
//! [`continuity`] modules (see `docs/CRATE_CONSOLIDATION_PLAN.md`, Tier 2 #6);
//! the old crate names remain as compatibility shims.

pub mod artifact;
pub mod attachment_store;
pub mod backup;
pub mod bucket_store;
pub mod changefeed;
pub mod checkpoint;
pub mod company_project_recall;
pub mod config;
pub mod connection;
/// Stable public name for the shared connection layer.
pub use connection as engine;
pub mod continuity;
pub mod error;
#[path = "schema/execution_schema.rs"]
mod execution_schema;
pub mod live_hub;
pub mod memory_substrate;
pub mod persistence;
pub mod recall;
pub mod records;
pub mod runtime;
pub mod schema;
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

/// The version of the engine this crate is written against.
pub const ENGINE_VERSION: &str = "4.0.0";

pub mod compat;
pub mod contracts;
pub mod repositories;
pub use contracts::*;

// The one-query hybrid recall (`src/recall.rs`, integration plan §4 Play 1 + Play 7).
// Re-exported under distinct names because `repositories::memory` already owns the
// unqualified `RecallQuery`/`RecallHit` names for the RRF recall.
pub use recall::{
    recall_hybrid, RecallHit as HybridRecallHit, RecallQuery as HybridRecallQuery,
    RecallWeights as HybridRecallWeights,
};

// Unambiguous public native module paths remain available during caller migration.
pub use repositories::{
    automation, autopilot_repository, batch_repository, conversation, core, effects_repository,
    file_intents, graph_repository, job_repository, memory, proactive_repository,
    scheduled_repository, session_search, swarm_repository, unification, war_room_repository,
};
pub use repositories::unification::{
    OperatorPrefRecord, PluginStateRecord, PromptHistoryRecord, ReadCursorRecord, SkillDocRecord,
    SoulDocRecord, SurrealUnificationRepository,
};
