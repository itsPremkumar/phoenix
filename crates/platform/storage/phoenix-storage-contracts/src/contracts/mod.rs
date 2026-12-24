pub use crate::records::affective;
pub mod agent_message_repository;
pub mod approval_repository;
pub mod artifact_repository;
pub use crate::records::artifacts;
pub mod assessment;
pub mod assistant_repository;
pub use crate::records::assistants;
pub use crate::records::audit;
pub mod audit_repository;
pub mod automations;
pub mod autopilot;
pub mod batches;
pub use crate::records::board;
pub mod board_repository;
pub use self::board_repository::BoardRepository;
pub mod bot_config_repository;
pub use crate::records::bot_led;
pub mod bot_repository;
pub mod bot_roster_repository;
pub use crate::records::brain;
pub use crate::records::capability;
pub mod capability_ledger;
pub mod capability_repository;
pub use crate::records::channels;
pub use crate::records::cognitive;
pub use crate::records::companies;
pub use crate::support::chunks;
pub mod acceptance;
pub mod company_os;
pub mod context_windows;
pub mod conversation_repository;
pub mod cron_repository;
pub use crate::records::core_records;
pub mod desktop_repository;
pub use crate::records::cron;
pub use crate::records::desktop;
pub mod cross_session;
pub mod delegation_repository;
pub mod effects;
pub use crate::records::engines;
pub use crate::records::epistemic;
pub use crate::records::estop;
pub mod estop_repository;
pub use crate::records::evolution;
pub mod evolution_repository;
pub mod expert_repository;
pub use crate::records::feedback;
pub mod file_intent_repository;
pub mod goal_contract_repository;
pub mod goal_repository;
pub use crate::records::goals;
pub mod group_graph_repository;
pub use crate::records::groups;
pub use crate::records::harness;
pub mod health_repository;
pub mod identity;
pub mod learning_repository;
pub mod managed_subagent_repository;
pub mod mcp_task_repository;
pub use crate::records::memory_records;
pub mod memory_repository;
pub use crate::records::memory_search;
pub use crate::records::memory_types;
pub mod mod_repository;
pub use crate::records::mods;
pub use crate::records::nested;
pub mod notification_repository;
pub use crate::records::operations;
pub mod operations_repository;
pub mod overnight;
pub mod ownership;
pub mod peer_repository;
pub use crate::records::peers;
pub mod plan_evolution;
pub use crate::records::proactive;
pub use crate::records::project_instructions;
pub mod project_repository;
pub use crate::records::projects;
pub mod provider_diagnostics;
pub use crate::records::provider_key;
pub mod provider_key_repository;
pub use crate::records::queue;
pub use crate::records::recipes;
pub use crate::records::repair;
pub mod repair_repository;
pub use crate::records::restore;
pub use crate::records::routing;
pub mod routing_repository;
pub use crate::records::rsi;
pub use crate::records::runtime_config;
pub mod run_recovery;
pub mod run_repository;
pub mod runtime_config_repository;
pub mod scheduled;
pub mod scope;
pub mod scorecard_repository;
pub use crate::records::search;
pub mod search_repository;
pub mod session_snapshot;
pub mod skill_repository;
pub use crate::records::skills;
pub mod task_repository;
pub use crate::records::threads;
pub mod tool_ledger;
pub use crate::records::tool_permissions;
pub use crate::records::usage;
pub mod usage_repository;
pub mod war_rooms;
pub use crate::records::workflow;
pub mod workflow_repository;
pub use crate::records::workforce;
pub use crate::records::workforce_surface;
pub mod worktree;

pub use self::agent_message_repository::{AgentMessageDraft, AgentMessageRepository};
pub use self::approval_repository::ApprovalRepository;
pub use self::artifact_repository::ArtifactRepository;
pub use self::assistant_repository::AssistantRepository;
pub use self::audit::AuditRow;
pub use self::audit_repository::AuditReadRepository;
pub use self::automations::{
    AutomationClaim, AutomationClaimRequest, AutomationReceiptRow, AutomationRepository,
    AutomationRow, AutomationRunCompletion, AutomationRunRow, ClaimedAutomationOccurrence,
};
pub use self::batches::{BatchRepository, BatchStateCounts, SubagentBatch, SubagentBatchTask};
pub use self::board::BoardMessage;
pub use self::bot_config_repository::BotConfigRepository;
pub use self::bot_repository::{BotRepository, BotSpec, SwarmRepository, SwarmSpec};
pub use self::bot_roster_repository::BotRosterRepository;
pub use self::brain::NewBrainProposal;
pub use self::capability::{CapabilityCompositionRow, CapabilityProfileRow, CapabilityRecordRow};
pub use self::capability_ledger::{
    clamp_limit, page_bounds, validate_collection, validate_record_id, CapabilityLedger,
    LedgerEvent, LedgerRecord, RecordWithEvents, DEFAULT_LIST_LIMIT, MAX_LIST_LIMIT,
};

pub use self::acceptance::{GoalAssessment, GoalAssessmentIteration, GoalContract, GoalIntegrity};
pub use self::capability_repository::CapabilityRepository;
pub use self::cognitive::{
    EpisodicRow, ProceduralRow, ProspectiveRow, SemanticConflictRow, SemanticRow, Tier, WorkingRow,
};
pub use self::company_os::{CompanyDoc, CompanyOsRepository, TickRecord as CompanyTickRecord};
pub use self::context_windows::{
    ContextWindowHit, ContextWindowMessageRow, ContextWindowRepository, ContextWindowRow,
    WindowReason,
};
pub use self::conversation_repository::ConversationRepository;
pub use self::core_records::{
    ApprovalRow, ChildRunActivity, EventRow, GoalRow, MessageRow, RunRecoverySummary, RunRow,
    TaskAttachmentRow, TaskCancellationStatus, TaskClaim, TaskCommentRow, TaskDependencyResult,
    TaskEventRow, TaskGraphRow, TaskReviewDecision, TaskRoute, TaskRouteCondition, TaskRouteRow,
    TaskRow, ThreadRow, UsageRecord, UsageTotals,
};
pub use self::cron::{CronJobRow, CronJobRunRow, CronJobUpdate, NewCronJob};
pub use self::cron_repository::CronRepository;
pub use self::cross_session::{
    CrossSessionRepository, MessageStatus, PeerResolution, SessionInputReceipt, SessionMessageRow,
    SessionPeerRow,
};
pub use self::delegation_repository::{
    DelegationRecord, DelegationRepository, DelegationStatus, NoDelegationRepository,
};
pub use self::desktop_repository::DesktopRepository;
pub use self::epistemic::{BeliefRow, ExperienceRow, FailureKind};
pub use self::estop_repository::EstopRepository;
pub use self::evolution_repository::{
    EvolutionCandidateSpec, EvolutionCandidateTransition, EvolutionCommitOutcome,
    EvolutionCommitSpec, EvolutionDecisionSpec, EvolutionEvaluationSpec, EvolutionRepository,
    EvolutionVersionChange,
};
pub use self::expert_repository::ExpertCatalogRow;
pub use self::expert_repository::ExpertRepository;
pub use self::feedback::{
    FeedbackEvent, FeedbackKind, FeedbackOpportunity, FeedbackStats, StoredBelief, StoredDecision,
};
pub use self::file_intent_repository::{FileIntentRepository, FileWriteIntentRow};
pub use self::goal_contract_repository::{GoalAssessmentSpec, GoalContractRepository};
pub use self::goal_repository::GoalRepository;
pub use self::goals::{GoalLoop, GoalLoopTurn, GoalState, Judgement, Verdict};
pub use self::group_graph_repository::GroupGraphAdminRepository;
pub use self::group_graph_repository::GroupGraphRepository;

/// Capability that unlocks installation-wide (unscoped) storage traits.
/// Mirrors `phoenix_api_kernel::STORAGE_ADMIN_UNSCOPED_CAPABILITY` without
/// making the storage layer depend on a host crate.
pub const STORAGE_ADMIN_UNSCOPED_CAPABILITY: &str = "storage.admin.unscoped";

/// The single supported gate for binding the unscoped group graph surface.
///
/// `GroupGraphAdminRepository` has no owner filter, so normal plugin stores
/// never bind it. Installation/startup callers build the concrete repository
/// and must present `storage.admin.unscoped` here; keeping the check in one
/// helper avoids scattering it across those call sites.
pub fn require_admin_group_graph(
    capability: &str,
    repository: std::sync::Arc<dyn GroupGraphAdminRepository>,
) -> phoenix_core::Result<std::sync::Arc<dyn GroupGraphAdminRepository>> {
    if capability != STORAGE_ADMIN_UNSCOPED_CAPABILITY {
        return Err(phoenix_core::PhoenixError::PermissionDenied(
            "storage.admin.unscoped capability is required for installation-wide group access"
                .into(),
        ));
    }
    Ok(repository)
}
pub use self::groups::{
    GroupActivityRow, GroupClaimRow, GroupEventRow, GroupGoalRow, GroupLinkRow, GroupMemberRow,
    GroupMessageRow, GroupPresenceRow, GroupRow, GroupRuleRow,
};
pub use self::harness::{HarnessLessonRow, HarnessRunRow, HarnessSelectionRow};
pub use self::health_repository::StorageHealthRepository;
pub use self::identity::{
    IdentityRepository, PersonalAccessTokenRow, PersonalAccessTokenSummary, SessionRow, UserRow,
};
pub use self::learning_repository::{FeedbackSubmission, LearningRepository};
pub use self::managed_subagent_repository::ManagedSubagentRepository;
pub use self::mcp_task_repository::{McpTaskRepository, McpTaskRow, SnapshotApplyRequest};
pub use self::memory_records::{
    ConsolidationProposalRow, LexicalHit, MemoryAge, MemoryCapture, MemoryConflictRow,
    MemoryHealthCounters, MemoryLifecycleRow, MemoryPreferenceRow, MemoryRecordFilter,
    MemoryRecordPatch, MemoryRelationRow, MemorySummaryRow, NativeMemoryHit, VectorCandidate,
};
pub use self::memory_repository::MemoryRepository;
pub use self::memory_types::{MemoryRow, PendingMemoryProposalRow};
pub use self::mod_repository::{ModRepository, ModRuleSpec};
pub use self::notification_repository::NotificationRepository;
pub use self::operations::{
    BenchmarkResultRow, CredentialRequestRow, NotificationPreferenceRow, NotificationRow,
};
pub use self::operations_repository::OperationsRepository;
pub use self::ownership::{
    OwnedResource, Ownership, OwnershipRepository, LEGACY_OWNER, LOCAL_OWNER_SCOPE,
};
pub use self::peer_repository::PeerRepository;
pub use self::peers::{PeerIdentityRow, PeerInviteRow, PeerPairingRow, PeerReceiptRow};
pub use self::proactive::*;
pub use self::project_repository::ProjectRepository;
pub use self::projects::{
    ProjectApprovalRow, ProjectCheckpointRow, ProjectClaimRow, ProjectConflictRow, ProjectCrewRow,
    ProjectDecisionRow, ProjectEventRow, ProjectEvidenceRow, ProjectGoalRow, ProjectHandoffRow,
    ProjectLockRequestRow, ProjectLockRow, ProjectPatch, ProjectPresenceRow, ProjectRow,
    ProjectTrajectoryRow,
};
pub use self::queue::QueuedMessage;
pub use self::recipes::{RecipeRunRow, RecipeStepState};
pub use self::repair::{RepairAttempt, RepairHandoff};
pub use self::repair_repository::RepairRepository;
pub use self::routing::{RoutingCandidate, RoutingDecision, RoutingDecisionRow, RoutingMethod};
pub use self::routing_repository::RoutingRepository;
pub use self::rsi::RecordedPrediction;
pub use self::run_repository::RunRepository;
pub use self::runtime_config::{RuntimeConfigAuditRow, RuntimeConfigRow};
pub use self::runtime_config_repository::{
    redact_secrets_in_value, redact_secrets_keeping_redacted, RuntimeConfigRepository,
    REDACTED_SECRET,
};
pub use self::scheduled::{
    drain_scheduled_jobs, ClaimedOccurrence, JobState, NewScheduledJob, ScheduledJob,
    ScheduledJobPage, ScheduledJobRepository, ScheduledRun, SCHEDULED_JOB_MAX_PAGES,
    SCHEDULED_JOB_PAGE_SIZE,
};
pub use self::scorecard_repository::{
    ScorecardAverages, ScorecardRepository, ScorecardVerdict, TurnScorecard,
};
pub use self::search::{
    SearchHit, SearchMode, SearchQuery, SearchResults, SessionSummary, DEMOTED_SOURCES,
    DISCOVER_MAX_RESULTS, DISCOVER_SCAN_LIMIT, HIDDEN_SOURCES, READ_MAX_CONTENT,
};
pub use self::search_repository::SessionSearchRepository;
pub use self::skill_repository::SkillRepository;
pub use self::skills::{
    SkillCuratorRow, SkillGraphRow, SkillProposalRow, SkillRevisionRow, SkillRow, SkillTier,
    SkillTierRow, SkillUsageRow,
};
pub use self::task_repository::{TaskGoalBudgetState, TaskRepository};
pub use self::threads::{
    ThreadAgentMessageRow, ThreadAgentRosterRow, ThreadArtifactRow, ThreadBranchRow,
    ThreadFeedbackRow, ThreadHistoryRow, ThreadScheduledTaskRow, ThreadStateRow,
    ThreadSuggestionRow, ThreadUploadRow,
};
pub use self::tool_ledger::{
    ToolEffectReconciliation, ToolInvocationRow, ToolInvocationStatus, ToolLedgerRepository,
};
pub use self::tool_permissions::ToolPermissionRow;
pub use self::usage_repository::{UsageDashboardData, UsageRepository};
pub use self::war_rooms::WarRoomRepository;
pub use self::workflow::{
    WorkflowPlanRow, WorkflowQuarantineRow, WorkflowRow, WorkflowRunEventRow, WorkflowRunRow,
    WorkflowTriggerRow, WorkflowWorktreeRow,
};
pub use self::workflow_repository::{
    WorkflowApprovalCommit, WorkflowApprovalCommitOutcome, WorkflowPlanApprovalOutcome,
    WorkflowRepository, WorkflowRunUpdate, WorkflowTriggerPage, WORKFLOW_TRIGGER_PAGE_MAX,
};
pub use self::workforce::{
    AgentMessageRow, BotPatch, BotProfileProposalRow, BotProfileRevisionRow, BotRow,
    BotUsageTotals, KillSwitchRow, SwarmBudget, SwarmBudgetState, SwarmMemberRow,
    SwarmPlanRevisionRow, SwarmRow, SwarmStrategy, SwarmTaskHandoffRow, SwarmTaskRow,
    WorkforceEventRow, MAX_SWARM_MEMBERS,
};
pub use self::workforce_surface::{
    BotModelConfigRow, BotRosterRow, BotRoutineRow, BotSectionRow, BotSettingsRow,
    ManagedSubagentRow, SwarmIncidentRow,
};

pub use self::assessment::{
    Assessment, AssessmentIteration, AssessmentRepository, AssessmentTarget,
};
pub use self::overnight::{
    BackgroundRun, OvernightRunRepository, ProgressReport, RunBudget, RunControlState,
};
pub use self::plan_evolution::{
    PlanChangeSet, PlanEdge, PlanEvolutionRepository, PlanNode, PlanRevision, PlanRevisionStatus,
};
pub use self::provider_diagnostics::{
    FailureClass, ProviderDiagnostic, ProviderDiagnosticEntry, ProviderDiagnosticsRepository,
    ProviderRoute,
};
pub use self::provider_key::ProviderKeyMetadata;
pub use self::provider_key_repository::{
    provider_key_fingerprint, provider_key_last4, provider_key_name,
    validate_provider_key_name, validate_provider_key_provider, validate_provider_key_secret,
    ProviderKeyRepository, PROVIDER_KEY_LAST4_MIN_CHARS, PROVIDER_KEY_MAX_BYTES,
    PROVIDER_KEY_NAME_MAX_BYTES,
};
pub use self::run_recovery::{
    AmbiguousOutcome, RecoveryStatus, RunRecovery, RunRecoveryRepository,
};
pub use self::scope::{ScopeGrant, ScopeRepository, ScopeViolation};
pub use self::session_snapshot::{
    ImportAdapter, ImportNormalization, ImportRecord, SessionSnapshot, SessionSnapshotRepository,
    SNAPSHOT_FORMAT_VERSION,
};
pub use self::worktree::{
    ChangedFile, ChangedFileInput, IntegrationReport, Worktree, WorktreeRepository, WorktreeStatus,
};
pub mod proactive_candidates;
pub use self::proactive_candidates::*;

pub use self::acceptance::{Delivery, Job, JobRepository};
