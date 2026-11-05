//! Phoenix Durable core — a crash-safe agent harness for Phoenix.
#![allow(unused_imports, unused_variables, dead_code)]
//!
//! Port of the Pi Durable programming model to Rust: a [`Harness`] opens one
//! [`StorageBackend`] and runs conversations, documents, submissions, and task
//! state machines on top of it. Nothing becomes visible before it is durably
//! committed; a checkpoint is saved data, not a suspended stack.
//!
//! Built-in kinds use the `px.` prefix (documents `px.agent`, `px.provider`,
//! `px.live`, `px.inbox`, `px.usage`; entries `px.user`, `px.assistant`,
//! `px.tool_result`, `px.system`, `px.reset`, `px.compaction`; tasks
//! `px.generation`, `px.tool`, `px.compaction`). User-defined kinds must not
//! start with `px.`.
//!
//! This crate has no storage backend compiled in besides the test-only
//! [`memory::MemoryStorage`]; the persistent backend is SurrealDB and lives in
//! `phoenix-durable-storage` (the only one, per ADR-012).

#![allow(clippy::type_complexity)]

pub mod clock;
pub mod commit;
pub mod conversation;
pub mod ctx;
pub mod doc;
pub mod entry;
pub mod env;
pub mod error;
pub mod harness;
pub mod memory;
pub mod registry;
pub mod storage;
pub mod task;
pub mod taskdef;
pub mod watch;

pub use clock::{Clock, DeterministicClock, TokioClock};
pub use commit::{CommitBatch, Seq, Tx};
pub use conversation::{ConversationHandle, SubmissionHandle, SubmitInput, WhenBusy};
pub use ctx::Ctx;
pub use doc::{AgentConfig, DocSpec, ForkPolicy, History, ModelRef};
pub use entry::{Entry, EntryData};
pub use env::{EnvFactory, EnvSpec, ExecOutcome, ExecutionEnv, FileEntry, FileListing};
pub use error::{CommitError, HarnessError, StorageError};
pub use harness::{CloseReason, Harness, HarnessOptions, RootOptions};
pub use memory::MemoryStorage;
pub use registry::{
    Callers, CommitBuild, DurableRuntime, DurableTool, ExtensionSpec, Hooks, PromptSection,
    Registry, ReplayPolicy, ServiceMap, ToolApi, ToolControl, ToolEnv, ToolFailure,
    ToolFailureKind, ToolResult,
};
pub use storage::{
    CommittedRecord, DocumentHistoryRow, DocumentRow, EntryRow, MemoRow, OwnershipLease,
    SessionSnapshot, StorageBackend, StorageCaps, CONVERSATION_ROW_ID_ROOT,
};
pub use task::{
    AbortReason, ConversationRow, Ownership, Submission, SubmissionPayload, SubmissionStatus,
    TaskOptions, TaskOutcome, TaskRecord, TaskStatus, TraceCarrier, UnansweredReason,
};
pub use taskdef::{Phase, PhaseFn, PhaseResult, TaskCtx, TaskFailure, TaskSpec};

/// Prefix reserved for built-in kinds. User-defined kinds must not use it.
pub const PX_PREFIX: &str = "px.";

/// Allocate a new time-sortable identifier (UUIDv7).
pub fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

/// Whether a kind string uses the reserved `px.` prefix.
pub fn is_reserved_kind(kind: &str) -> bool {
    kind.starts_with(PX_PREFIX)
}

/// The well-known id of the root conversation.
pub fn root_conversation_id() -> String {
    "root".to_string()
}
