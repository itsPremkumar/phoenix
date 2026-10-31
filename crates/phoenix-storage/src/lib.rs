//! Backend-neutral Phoenix storage contracts and record types.
//!
//! The runtime facade delegates to shared SurrealDB repositories. No SQLite
//! engine, SQL schema, or successful no-op persistence is provided here.

pub mod affective;
pub mod agent_message_repository;
pub mod approval_repository;
pub mod artifact_repository;
pub mod artifacts;
pub mod assessment;
pub mod assistant_repository;
pub mod assistants;
pub mod audit;
pub mod audit_recorder;
pub mod audit_repository;
pub mod automations;
pub mod autopilot;
pub mod backup;
pub mod batches;
pub mod board;
pub mod bot_config_repository;
pub mod bot_led;
pub mod bot_repository;
pub mod brain;
pub mod browser_runs;
pub mod capability;
pub mod capability_ledger;
pub mod capability_repository;
pub mod channels;
pub mod chunks;
pub mod cognitive;
pub mod companies;
pub mod company_os;
pub mod context_windows;
pub mod contracts;
pub mod conversation_repository;
pub mod core_records;
pub mod cron;
pub mod cron_repository;
pub mod cross_session;
pub mod delegation_repository;
pub mod effects;
pub mod engines;
pub mod epistemic;
pub mod estop;
pub mod estop_repository;
pub mod evolution;
pub mod evolution_repository;
pub mod expert_repository;
pub mod export;
pub mod feedback;
pub mod file_intent_repository;
pub mod goal_contract_repository;
pub mod goal_repository;
pub mod goals;
pub mod group_graph_repository;
pub mod groups;
pub mod harness;
pub mod health_repository;
pub mod identity;
pub mod learning_repository;
pub mod managed_subagent_repository;
pub mod mcp_task_repository;
pub mod memory_records;
pub mod memory_repository;
pub mod memory_search;
pub mod memory_types;
pub mod mod_repository;
pub mod mods;
pub mod nested;
pub mod notification_repository;
pub mod operations;
pub mod operations_repository;
pub mod overnight;
pub mod ownership;
pub mod peer_repository;
pub mod peers;
pub mod plan_evolution;
pub mod proactive;
pub mod project_instructions;
pub mod project_repository;
pub mod projects;
pub mod provider_diagnostics;
pub mod queue;
pub mod recipes;
pub mod repair;
pub mod repair_repository;
pub mod restore;
pub mod routing;
pub mod routing_repository;
pub mod rsi;
pub mod run_recovery;
pub mod run_repository;
pub mod scheduled;
pub mod scope;
pub mod scorecard_repository;
pub mod search;
pub mod search_repository;
pub mod session_snapshot;
pub mod skill_repository;
pub mod skills;
pub mod store;
pub mod task_repository;
pub mod threads;
pub mod tool_ledger;
pub mod tool_permissions;
pub mod usage;
pub mod usage_repository;
pub mod war_rooms;
pub mod workflow;
pub mod workflow_repository;
pub mod workforce;
pub mod workforce_surface;
pub mod worktree;

pub use agent_message_repository::AgentMessageRepository;
pub use approval_repository::ApprovalRepository;
pub use artifact_repository::ArtifactRepository;
pub use assistant_repository::AssistantRepository;
pub use audit::AuditRow;
pub use audit_recorder::AuditRecorder;
pub use audit_repository::AuditReadRepository;
pub use automations::{
    AutomationReceiptRow, AutomationRepository, AutomationRow, AutomationRunRow,
};
pub use backup::{BackupManifest, MANIFEST_NAME, MANIFEST_VERSION};
pub use board::BoardMessage;
pub use bot_config_repository::BotConfigRepository;
pub use bot_repository::{BotRepository, SwarmRepository};
pub use brain::NewBrainProposal;
pub use capability::{CapabilityCompositionRow, CapabilityProfileRow, CapabilityRecordRow};
pub use capability_ledger::{
    clamp_limit, validate_collection, validate_record_id, CapabilityLedger, LedgerEvent,
    LedgerRecord, RecordWithEvents, DEFAULT_LIST_LIMIT, MAX_LIST_LIMIT,
};

pub use capability_repository::CapabilityRepository;
pub use cognitive::{
    EpisodicRow, ProceduralRow, ProspectiveRow, SemanticConflictRow, SemanticRow, Tier, WorkingRow,
};
pub use company_os::{CompanyDoc, CompanyOsRepository, TickRecord as CompanyTickRecord};
pub use context_windows::{
    ContextWindowHit, ContextWindowMessageRow, ContextWindowRepository, ContextWindowRow,
    WindowReason,
};
pub use contracts::{GoalAssessment, GoalAssessmentIteration, GoalContract, GoalIntegrity};
pub use conversation_repository::ConversationRepository;
pub use core_records::{
    ApprovalRow, ChildRunActivity, EventRow, GoalRow, MessageRow, RunRecoverySummary, RunRow,
    TaskAttachmentRow, TaskCancellationStatus, TaskClaim, TaskCommentRow, TaskDependencyResult,
    TaskEventRow, TaskGraphRow, TaskReviewDecision, TaskRoute, TaskRouteCondition, TaskRouteRow,
    TaskRow, ThreadRow, UsageRecord, UsageTotals,
};
pub use cron::{CronJobRow, CronJobRunRow, CronJobUpdate, NewCronJob};
pub use cron_repository::{CronRepository, StoreCronRepository};
pub use cross_session::{
    CrossSessionRepository, MessageStatus, PeerResolution, SessionMessageRow, SessionPeerRow,
};
pub use delegation_repository::{
    DelegationRecord, DelegationRepository, DelegationStatus, NoDelegationRepository,
};
pub use epistemic::{BeliefRow, ExperienceRow, FailureKind};
pub use estop_repository::EstopRepository;
pub use evolution_repository::EvolutionRepository;
pub use expert_repository::{ExpertCatalogRow, ExpertRepository};
pub use export::{
    build_export, build_export_from_repositories, export_thread, export_thread_from_repositories,
    import_thread, import_thread_from_repository, parse_export, render_html, render_markdown,
    ExportFormat, ExportedMessage, ExportedToolCall, ThreadExport,
};
pub use feedback::{
    FeedbackEvent, FeedbackKind, FeedbackOpportunity, FeedbackStats, StoredBelief, StoredDecision,
};
pub use file_intent_repository::{FileIntentRepository, FileWriteIntentRow};
pub use goal_contract_repository::GoalContractRepository;
pub use goal_repository::GoalRepository;
pub use goals::{GoalLoop, GoalLoopTurn, GoalState, Judgement, Verdict};
pub use group_graph_repository::GroupGraphRepository;
pub use groups::{
    GroupActivityRow, GroupClaimRow, GroupEventRow, GroupGoalRow, GroupLinkRow, GroupMemberRow,
    GroupMessageRow, GroupPresenceRow, GroupRow, GroupRuleRow,
};
pub use harness::{HarnessLessonRow, HarnessRunRow, HarnessSelectionRow};
pub use health_repository::StorageHealthRepository;
pub use identity::{
    IdentityRepository, PersonalAccessTokenRow, PersonalAccessTokenSummary, SessionRow, UserRow,
};
pub use learning_repository::LearningRepository;
pub use managed_subagent_repository::ManagedSubagentRepository;
pub use mcp_task_repository::{McpTaskRepository, McpTaskRow};
pub use memory_records::{
    ConsolidationProposalRow, LexicalHit, MemoryAge, MemoryCapture, MemoryConflictRow,
    MemoryHealthCounters, MemoryLifecycleRow, MemoryPreferenceRow, MemoryRecordFilter,
    MemoryRecordPatch, MemoryRelationRow, MemorySummaryRow, NativeMemoryHit, VectorCandidate,
};
pub use memory_repository::MemoryRepository;
pub use memory_types::{MemoryRow, PendingMemoryProposalRow};
pub use mod_repository::ModRepository;
pub use notification_repository::NotificationRepository;
pub use operations::{
    BenchmarkResultRow, CredentialRequestRow, NotificationPreferenceRow, NotificationRow,
};
pub use operations_repository::OperationsRepository;
pub use ownership::{OwnedResource, Ownership, OwnershipRepository, LEGACY_OWNER};
pub use peer_repository::PeerRepository;
pub use peers::{PeerIdentityRow, PeerInviteRow, PeerPairingRow, PeerReceiptRow};
pub use proactive::*;
pub use project_repository::ProjectRepository;
pub use projects::{
    ProjectApprovalRow, ProjectCheckpointRow, ProjectClaimRow, ProjectConflictRow, ProjectCrewRow,
    ProjectDecisionRow, ProjectEventRow, ProjectEvidenceRow, ProjectGoalRow, ProjectHandoffRow,
    ProjectLockRequestRow, ProjectLockRow, ProjectPatch, ProjectPresenceRow, ProjectRow,
    ProjectTrajectoryRow,
};
pub use queue::QueuedMessage;
pub use recipes::{RecipeRunRow, RecipeStepState};
pub use repair::{RepairAttempt, RepairHandoff};
pub use repair_repository::RepairRepository;
pub use routing::{RoutingCandidate, RoutingDecision, RoutingDecisionRow, RoutingMethod};
pub use routing_repository::RoutingRepository;
pub use rsi::RecordedPrediction;
pub use run_repository::RunRepository;
pub use scheduled::{
    ClaimedOccurrence, JobState, NewScheduledJob, ScheduledJob, ScheduledJobRepository,
    ScheduledRun,
};
pub use scorecard_repository::{
    ScorecardAverages, ScorecardRepository, ScorecardVerdict, TurnScorecard,
};
pub use search::{
    SearchHit, SearchMode, SearchQuery, SearchResults, SessionSummary, DEMOTED_SOURCES,
    DISCOVER_MAX_RESULTS, DISCOVER_SCAN_LIMIT, HIDDEN_SOURCES, READ_MAX_CONTENT,
};
pub use search_repository::SessionSearchRepository;
pub use skill_repository::SkillRepository;
pub use skills::{
    SkillCuratorRow, SkillGraphRow, SkillProposalRow, SkillRevisionRow, SkillRow, SkillTier,
    SkillTierRow, SkillUsageRow,
};
pub use store::{Repositories, Store};
pub use task_repository::{TaskGoalBudgetState, TaskRepository};
pub use threads::{
    ThreadAgentMessageRow, ThreadAgentRosterRow, ThreadArtifactRow, ThreadBranchRow,
    ThreadFeedbackRow, ThreadHistoryRow, ThreadScheduledTaskRow, ThreadStateRow,
    ThreadSuggestionRow, ThreadUploadRow,
};
pub use tool_ledger::{
    ToolEffectReconciliation, ToolInvocationRow, ToolInvocationStatus, ToolLedgerRepository,
};
pub use tool_permissions::ToolPermissionRow;
pub use usage_repository::{UsageDashboardData, UsageRepository};
pub use war_rooms::WarRoomRepository;
pub use workflow::{
    WorkflowPlanRow, WorkflowQuarantineRow, WorkflowRow, WorkflowRunEventRow, WorkflowRunRow,
    WorkflowTriggerRow, WorkflowWorktreeRow,
};
pub use workflow_repository::WorkflowRepository;
pub use workforce::{
    AgentMessageRow, BotPatch, BotProfileProposalRow, BotProfileRevisionRow, BotRow,
    BotUsageTotals, KillSwitchRow, SwarmBudget, SwarmBudgetState, SwarmMemberRow,
    SwarmPlanRevisionRow, SwarmRow, SwarmStrategy, SwarmTaskHandoffRow, SwarmTaskRow,
    WorkforceEventRow, MAX_SWARM_MEMBERS,
};
pub use workforce_surface::{
    BotModelConfigRow, BotRoutineRow, ManagedSubagentRow, SwarmIncidentRow,
};

// Re-exports for the JCode-inspired feature set so consumers (API, CLI,
// orchestrator) can import the durable types from the crate root.
pub use assessment::{Assessment, AssessmentIteration, AssessmentRepository, AssessmentTarget};
pub use overnight::{
    BackgroundRun, OvernightRunRepository, ProgressReport, RunBudget, RunControlState,
};
pub use plan_evolution::{
    PlanChangeSet, PlanEdge, PlanEvolutionRepository, PlanNode, PlanRevision, PlanRevisionStatus,
};
pub use provider_diagnostics::{
    FailureClass, ProviderDiagnostic, ProviderDiagnosticsRepository, ProviderRoute,
};
pub use run_recovery::{AmbiguousOutcome, RecoveryStatus, RunRecovery, RunRecoveryRepository};
pub use scope::{ScopeGrant, ScopeRepository, ScopeViolation};
pub use session_snapshot::{
    ImportAdapter, ImportNormalization, ImportRecord, SessionSnapshot, SessionSnapshotRepository,
    SNAPSHOT_FORMAT_VERSION,
};
pub use worktree::{
    ChangedFile, ChangedFileInput, IntegrationReport, Worktree, WorktreeRepository, WorktreeStatus,
};
pub mod proactive_candidates;
pub use proactive_candidates::*;
