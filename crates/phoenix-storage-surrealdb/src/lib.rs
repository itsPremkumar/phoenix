//! The SurrealDB backend for Phoenix.
//!
//! This crate is Phoenix's SurrealDB integration: the embedded engine, schema,
//! agent-memory repository, core record mappings, migration helpers, and backup
//! story. The current Phoenix API and complete alpha runtime still use SQLite for
//! application state; selecting SurrealDB for those paths is gated until adapters
//! preserve their behavior.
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
//! # What this crate does not do yet
//!
//! The transactional core — threads, messages, runs, tasks, goals, bots, swarms,
//! approvals, audit — is *defined* in [`schema::CORE_SCHEMA`] with real referential
//! integrity, and it is the part that still runs on SQLite. The port of those
//! repositories is the next stage, and it follows the same order as the rest: the
//! memory and retrieval layer first, because that is where the engine's advantage is
//! largest and the data is most document-shaped, and the relational core last,
//! because it is the part where the risk is highest.
//!
//! SQLite remains the complete alpha runtime and migration source until the
//! application repositories have been ported and the API/frontend parity gate passes.

pub mod audit_repository;
pub mod approval_repository;
pub mod automation;
pub mod backup;
pub mod bot_repository;
pub mod config;
pub mod context_windows;
pub mod conversation;
pub mod core;
pub mod engine;
pub mod error;
pub mod goal_contract_repository;
pub mod goal_repository;
pub mod identity;
pub mod memory;
pub mod migrate;
pub mod project_repository;
pub mod routing_repository;
pub mod run_repository;
pub mod runtime;
pub mod scheduled_repository;
pub mod schema;
pub mod session_search;
pub mod swarm_repository;
pub mod task_repository;
pub mod tool_ledger;
pub mod usage_repository;

pub use audit_repository::SurrealAuditRepository;
pub use approval_repository::SurrealApprovalRepository;
pub use automation::SurrealAutomationRepository;
pub use bot_repository::SurrealBotRepository;
pub use config::{SurrealConfig, SurrealEndpoint};
pub use context_windows::SurrealContextWindowRepository;
pub use conversation::SurrealConversationRepository;
pub use core::{
    ApprovalRecord, BotRecord, GoalLoopRecord, GoalLoopTurnRecord, GoalRecord, MessageRecord,
    ProjectCheckpointRecord, ProjectConflictRecord, ProjectCrewRecord, ProjectDecisionRecord,
    ProjectHandoffRecord, ProjectJournalRecord, ProjectLockRecord, ProjectLockRequestRecord,
    ProjectPresenceRecord, ProjectRecord, ProjectTrajectoryRecord, RoutingDecisionRecord,
    RunEventRecord, RunRecord,
    SurrealCoreStore, SwarmRecord, TaskDependencyEdgeRecord, TaskEventRecord, TaskRecord,
    TaskRouteRecord, ThreadRecord, ToolInvocationRecord, UsageRecordRow, UsageTotalsRecord,
};
pub use engine::SurrealEngine;
pub use error::{SurrealError, SurrealResult};
pub use goal_contract_repository::SurrealGoalContractRepository;
pub use goal_repository::SurrealGoalRepository;
pub use identity::SurrealIdentityRepository;
pub use memory::{
    MemoryEdge, MemoryHit, MemoryRecord, RecallQuery, RecallResult, RecallTrace, SurrealMemoryStore,
};
pub use migrate::{MigrationReport, migrate_sqlite};
pub use project_repository::SurrealProjectRepository;
pub use routing_repository::SurrealRoutingRepository;
pub use run_repository::SurrealRunRepository;
pub use runtime::SurrealRepositories;
pub use scheduled_repository::SurrealScheduledJobRepository;
pub use session_search::SurrealSessionSearchRepository;
pub use swarm_repository::SurrealSwarmRepository;
pub use task_repository::SurrealTaskRepository;
pub use tool_ledger::SurrealToolLedgerRepository;
pub use usage_repository::SurrealUsageRepository;

/// The version of the engine this crate is written against.
pub const ENGINE_VERSION: &str = "3.3.4";
