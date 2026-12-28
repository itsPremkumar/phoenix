#![forbid(unsafe_code)]

pub use phoenix_storage_artifacts::artifact;
pub use phoenix_storage_artifacts::checkpoint;
pub use phoenix_storage_attachments::*;
pub use phoenix_storage_backup::*;
pub use phoenix_storage_company_repos::company_project_recall;
pub use phoenix_storage_continuity::continuity;
pub use phoenix_storage_contracts::memory_substrate;
pub use phoenix_storage_facade::runtime;
pub use phoenix_storage_facade::support;
pub use phoenix_storage_facade::SurrealAgentMessageRepository;
pub use phoenix_storage_facade::SurrealApprovalRepository;
pub use phoenix_storage_facade::SurrealArtifactRepository;
pub use phoenix_storage_facade::SurrealAssessmentRepository;
pub use phoenix_storage_facade::SurrealAssistantRepository;
pub use phoenix_storage_facade::SurrealAuditRepository;
pub use phoenix_storage_facade::SurrealAutomationRepository;
pub use phoenix_storage_facade::SurrealAutopilotRepository;
pub use phoenix_storage_facade::SurrealBatchRepository;
pub use phoenix_storage_facade::SurrealBoardRepository;
pub use phoenix_storage_facade::SurrealBotConfigRepository;
pub use phoenix_storage_facade::SurrealBotRepository;
pub use phoenix_storage_facade::SurrealCapabilityLedger;
pub use phoenix_storage_facade::SurrealCapabilityRepository;
pub use phoenix_storage_facade::SurrealCompanyOsRepository;
pub use phoenix_storage_facade::SurrealContextWindowRepository;
pub use phoenix_storage_facade::SurrealConversationRepository;
pub use phoenix_storage_facade::SurrealCronRepository;
pub use phoenix_storage_facade::SurrealCrossSessionRepository;
pub use phoenix_storage_facade::SurrealEffectsRepository;
pub use phoenix_storage_facade::SurrealEstopRepository;
pub use phoenix_storage_facade::SurrealEvolutionRepository;
pub use phoenix_storage_facade::SurrealExpertRepository;
pub use phoenix_storage_facade::SurrealFileIntentRepository;
pub use phoenix_storage_facade::SurrealGoalContractRepository;
pub use phoenix_storage_facade::SurrealGoalRepository;
pub use phoenix_storage_facade::SurrealGroupGraphRepository;
pub use phoenix_storage_facade::{
    ApprovalRecord, BotRecord, GoalLoopRecord, GoalLoopTurnRecord, GoalRecord, MessageRecord,
    ProjectCheckpointRecord, ProjectConflictRecord, ProjectCrewRecord, ProjectDecisionRecord,
    ProjectHandoffRecord, ProjectJournalRecord, ProjectLockRecord, ProjectLockRequestRecord,
    ProjectPresenceRecord, ProjectRecord, ProjectTrajectoryRecord, RoutingDecisionRecord,
    RunEventRecord, RunRecord, SurrealCoreStore, SwarmRecord, TaskDependencyEdgeRecord,
    TaskEventRecord, TaskRecord, TaskRouteRecord, ThreadRecord, ToolEffectReconciliationRecord,
    ToolInvocationRecord, UsageRecordRow, UsageTotalsRecord,
};
pub use phoenix_storage_facade::{
    FusedGraphRow, GraphChunkRow, GraphClaimRow, GraphCommunityRow, GraphDocumentRow,
    GraphEntityRow, GraphRelationRow, GraphScope, GraphStats, MentionHitRow,
    SurrealGraphRepository,
};
pub use phoenix_storage_facade::{
    MemoryEdge, MemoryHit, MemoryRecord, RecallQuery, RecallResult, RecallTrace, SurrealMemoryStore,
};
pub use phoenix_storage_facade::{
    SurrealIdentityRepository, SurrealJobRepository, SurrealLearningRepository,
    SurrealManagedSubagentRepository, SurrealMcpTaskRepository,
};
pub use phoenix_storage_facade::{
    SurrealModRepository, SurrealNotificationRepository, SurrealOperationsRepository,
    SurrealOvernightRunRepository, SurrealPeerRepository, SurrealPlanEvolutionRepository,
    SurrealProactiveCandidateRepository, SurrealProjectRepository,
    SurrealProviderDiagnosticsRepository, SurrealRepairRepository, SurrealRoutingRepository,
    SurrealRunRecoveryRepository, SurrealRunRepository, SurrealRuntimeConfigRepository,
    SurrealScheduledJobRepository, SurrealScopeRepository, SurrealScorecardRepository,
    SurrealSessionSearchRepository, SurrealSessionSnapshotRepository, SurrealSkillRepository,
    SurrealSwarmRepository, SurrealTaskRepository, SurrealToolLedgerRepository,
    SurrealUsageRepository, SurrealWarRoomRepository, SurrealWorkflowRepository,
    SurrealWorktreeRepository,
};
pub use phoenix_storage_live::*;
pub use phoenix_storage_memory_records::recall;
pub use phoenix_storage_memory_records::working_memory;
pub use phoenix_storage_persistence::persistence;
pub use phoenix_storage_records::records;
pub use phoenix_storage_schema::schema;
pub use phoenix_surreal_engine::*;
pub use runtime::SurrealRepositories;

pub use phoenix_storage_facade::compat;
pub mod contracts_cron_repository;
pub mod plugin_state;
pub use plugin_state::SurrealPluginStateStore;

pub mod contracts {
    pub use self::store::{Repositories, Store};
    pub use crate::compat::store;
    pub use crate::contracts_cron_repository::*;
    pub use crate::support::audit_recorder;
    pub use crate::support::audit_recorder::{AuditRecorder, AuditRecorderPlugin};
    pub use crate::support::export;
    pub use crate::support::export::{
        build_export, build_export_from_repositories, export_thread,
        export_thread_from_repositories, import_degraded_notes, import_thread,
        import_thread_from_repository, parse_export, render_html, render_markdown, ExportFormat,
        ExportedMessage, ExportedToolCall, ThreadExport, ThreadImportReport,
    };
    pub use phoenix_storage_contracts::contracts::*;
}
pub use delegation_repository::SurrealDelegationRepository;
pub use phoenix_storage_swarm_repos::delegation_repository;
pub use repositories::desktop_repository::SurrealDesktopRepository;
pub mod repositories;
pub use contracts::*;

pub use recall::{
    recall_hybrid, RecallHit as HybridRecallHit, RecallQuery as HybridRecallQuery,
    RecallWeights as HybridRecallWeights,
};

pub use phoenix_storage_facade::{
    automation, autopilot_repository, batch_repository, conversation, core, effects_repository,
    file_intents, graph_repository, job_repository, memory, proactive_repository,
    scheduled_repository, session_search, swarm_repository, unification, war_room_repository,
};
pub use phoenix_storage_facade::{
    OperatorPrefRecord, PluginStateRecord, PromptHistoryRecord, ReadCursorRecord, SkillDocRecord,
    SoulDocRecord, SurrealUnificationRepository,
};
