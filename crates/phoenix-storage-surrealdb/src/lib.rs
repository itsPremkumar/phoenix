//! The SurrealDB backend for Phoenix.
//!
//! This crate is Phoenix's SurrealDB integration: the embedded engine, schema,
//! agent-memory repository, core record mappings, migration helpers, and backup
//! story. `phoenix serve` selects its repository composition from the configured
//! database engine. With SurrealDB selected, adapted conversations, runs/events,
//! tasks/goals, approvals, identity, memory, usage and operator records use
//! `SurrealRepositories`; the SQLite `Store` remains as a compatibility facade for
//! code paths not yet moved behind repository contracts.
//!
//! # What the engine gives Phoenix that the previous store could not
//!
//! | Capability | Before | Here |
//! |---|---|---|
//! | Semantic search | Every vector stored as a BLOB, cosine computed in Rust over all of them | An **HNSW** index, maintained by the engine, queried with a KNN operator |
//! | Keyword search | An FTS5 index and a `bm25()` call | A `FULLTEXT` index with BM25 and a `phoenix_prose` analyzer |
//! | Fusing the two | Reciprocal rank fusion written by hand in Rust | `search::rrf()`, the same algorithm, **inside the database**, so only the fused result crosses the wire |
//! | The knowledge graph | A join over a relation table | Record links and `RELATE`, so a walk is a traversal |
//! | Referential integrity | Hand-written cascades and a `PRAGMA foreign_key_check` | `DEFINE FIELD … REFERENCE … ON DELETE CASCADE`, enforced by the engine |
//! | Retrieval traces | A log of the query and the hits | A trace of the candidates, the per-signal contributions and the duration |
//! | Live updates | Polling | `LIVE SELECT`, with `DIFF` mode for JSON Patch |
//! | Change replay | A hand-rolled event journal | `CHANGEFEED` and `SHOW CHANGES`, with versionstamps |
//! | Multi-tenancy | An `owner_id` column | Namespaces, databases, tables and fields, each with its own definition |
//! | Row permissions | Hand-built in `phoenix-identity` | `PERMISSIONS` expressions evaluated per record |
//! | Concurrent writers | One writer at a time | Snapshot isolation with write-conflict detection |
//!
//! # The layers
//!
//! * [`engine`] opens the datastore, keeps the schema current, and runs statements.
//! * [`schema`] is the single definition of Phoenix's data, in SurrealQL.
//! * [`memory`] is the agent memory store, with the hybrid retrieval built in.
//! * [`backup`] writes and verifies a backup, with a checksummed manifest.
//!
//! # The storage rule
//!
//! **SurrealDB is the database for Phoenix.** Every new subsystem stores its
//! data here first and only. Phoenix builds its own store (`phoenix-storage`,
//! SQLite via rusqlite) *only* where SurrealDB genuinely cannot support that
//! kind of data — and each exception is recorded in
//! `docs/SELF_IMPROVEMENT_MASTERY_PLAN.md` with its reason. A feature without
//! its SurrealDB repository stays fail-closed; it is never silently rerouted
//! to a second store.
//!
//! # What this crate does not do yet
//!
//! `SurrealRepositories` composes owner-scoped adapters for conversations,
//! transcripts, runs/events, tasks/goals, approvals, audit reads, usage, automation,
//! scheduled jobs, identity, ownership, memory, and installation-level operator
//! records. This is not full application parity: the CLI server still constructs a
//! SQLite `Store` compatibility facade, and cross-session messaging, workforce/project
//! operations, scheduler recovery and some operational tools still call Store directly.
//! Some independent feature stores (including stateful-agent and cognition data) now wrap
//! the primary SurrealDB connection through their own namespaced schemas. An adapter or
//! shared handle existing does not prove every API, worker and recovery path uses it.
//!
//! SurrealDB is Phoenix's selected primary application database; SQLite remains a migration
//! and compatibility dependency until the route/runtime inventory is closed. A fully
//! Surreal-only deployment is not claimed until the SQLite facade is no longer required and
//! an end-to-end restart, recovery, backup and restore run proves sole-database operation.

pub mod agent_message_repository;
pub mod approval_repository;
pub mod artifacts;
pub mod assessment;
pub mod assistant_repository;
pub mod audit_repository;
pub mod automation;
pub mod backup;
pub mod bot_config_repository;
pub mod bot_repository;
pub mod capability_ledger;
pub mod capability_repository;
pub mod company_os;
pub mod config;
pub mod context_windows;
pub mod conversation;
pub mod core;
pub mod cron_repository;
pub mod cross_session;
pub mod engine;
pub mod error;
pub mod estop_repository;
pub mod evolution_repository;
pub mod expert_repository;
pub mod file_intents;
pub mod goal_contract_repository;
pub mod goal_repository;
pub mod graph_repository;
pub mod group_graph_repository;
pub mod identity;
pub mod learning_repository;
pub mod managed_subagent_repository;
pub mod mcp_task_repository;
pub mod memory;
pub mod migrate;
pub mod mod_repository;
pub mod notification_repository;
pub mod operations_repository;
pub mod overnight;
pub mod peer_repository;
pub mod plan_evolution;
pub mod proactive_repository;
pub mod project_repository;
pub mod provider_diagnostics;
pub mod repair_repository;
pub mod routing_repository;
pub mod run_recovery;
pub mod run_repository;
pub mod runtime;
pub mod scheduled_repository;
pub mod schema;
pub mod scope;
pub mod scorecard_repository;
pub mod session_search;
pub mod session_snapshot;
pub mod skill_repository;
pub mod swarm_repository;
pub mod task_repository;
pub mod tool_ledger;
pub mod usage_repository;
pub mod workflow_repository;
pub mod war_room_repository;
pub mod worktree;

pub use agent_message_repository::SurrealAgentMessageRepository;
pub use approval_repository::SurrealApprovalRepository;
pub use artifacts::SurrealArtifactRepository;
pub use assessment::SurrealAssessmentRepository;
pub use assistant_repository::SurrealAssistantRepository;
pub use audit_repository::SurrealAuditRepository;
pub use automation::SurrealAutomationRepository;
pub use bot_config_repository::SurrealBotConfigRepository;
pub use bot_repository::SurrealBotRepository;
pub use capability_ledger::SurrealCapabilityLedger;
pub use capability_repository::SurrealCapabilityRepository;
pub use company_os::SurrealCompanyOsRepository;
pub use config::{SurrealConfig, SurrealEndpoint};
pub use context_windows::SurrealContextWindowRepository;
pub use conversation::SurrealConversationRepository;
pub use core::{
    ApprovalRecord, BotRecord, GoalLoopRecord, GoalLoopTurnRecord, GoalRecord, MessageRecord,
    ProjectCheckpointRecord, ProjectConflictRecord, ProjectCrewRecord, ProjectDecisionRecord,
    ProjectHandoffRecord, ProjectJournalRecord, ProjectLockRecord, ProjectLockRequestRecord,
    ProjectPresenceRecord, ProjectRecord, ProjectTrajectoryRecord, RoutingDecisionRecord,
    RunEventRecord, RunRecord, SurrealCoreStore, SwarmRecord, TaskDependencyEdgeRecord,
    TaskEventRecord, TaskRecord, TaskRouteRecord, ThreadRecord, ToolEffectReconciliationRecord,
    ToolInvocationRecord, UsageRecordRow, UsageTotalsRecord,
};
pub use cron_repository::SurrealCronRepository;
pub use cross_session::SurrealCrossSessionRepository;
pub use engine::SurrealEngine;
pub use error::{SurrealError, SurrealResult};
pub use estop_repository::SurrealEstopRepository;
pub use evolution_repository::SurrealEvolutionRepository;
pub use expert_repository::SurrealExpertRepository;
pub use file_intents::SurrealFileIntentRepository;
pub use goal_contract_repository::SurrealGoalContractRepository;
pub use goal_repository::SurrealGoalRepository;
pub use graph_repository::{
    FusedGraphRow, GraphChunkRow, GraphClaimRow, GraphCommunityRow, GraphDocumentRow,
    GraphEntityRow, GraphRelationRow, GraphScope, GraphStats, MentionHitRow,
    SurrealGraphRepository,
};
pub use group_graph_repository::SurrealGroupGraphRepository;
pub use identity::SurrealIdentityRepository;
pub use learning_repository::SurrealLearningRepository;
pub use managed_subagent_repository::SurrealManagedSubagentRepository;
pub use mcp_task_repository::SurrealMcpTaskRepository;
pub use memory::{
    MemoryEdge, MemoryHit, MemoryRecord, RecallQuery, RecallResult, RecallTrace, SurrealMemoryStore,
};
pub use migrate::{migrate_sqlite, MigrationReport};
pub use mod_repository::SurrealModRepository;
pub use notification_repository::SurrealNotificationRepository;
pub use operations_repository::SurrealOperationsRepository;
pub use overnight::SurrealOvernightRunRepository;
pub use peer_repository::SurrealPeerRepository;
pub use plan_evolution::SurrealPlanEvolutionRepository;
pub use proactive_repository::SurrealProactiveCandidateRepository;
pub use project_repository::SurrealProjectRepository;
pub use provider_diagnostics::SurrealProviderDiagnosticsRepository;
pub use repair_repository::SurrealRepairRepository;
pub use routing_repository::SurrealRoutingRepository;
pub use run_recovery::SurrealRunRecoveryRepository;
pub use run_repository::SurrealRunRepository;
pub use runtime::SurrealRepositories;
pub use scheduled_repository::SurrealScheduledJobRepository;
pub use scope::SurrealScopeRepository;
pub use scorecard_repository::SurrealScorecardRepository;
pub use session_search::SurrealSessionSearchRepository;
pub use session_snapshot::SurrealSessionSnapshotRepository;
pub use skill_repository::SurrealSkillRepository;
pub use swarm_repository::SurrealSwarmRepository;
pub use task_repository::SurrealTaskRepository;
pub use tool_ledger::SurrealToolLedgerRepository;
pub use usage_repository::SurrealUsageRepository;
pub use workflow_repository::SurrealWorkflowRepository;
pub use war_room_repository::SurrealWarRoomRepository;
pub use worktree::SurrealWorktreeRepository;

/// The version of the engine this crate is written against.
pub const ENGINE_VERSION: &str = "3.3.4";
