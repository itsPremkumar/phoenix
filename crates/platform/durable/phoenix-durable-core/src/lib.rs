#![forbid(unsafe_code)]
#![allow(unused_imports, unused_variables, dead_code)]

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

pub const PX_PREFIX: &str = "px.";

pub fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

pub fn is_reserved_kind(kind: &str) -> bool {
    kind.starts_with(PX_PREFIX)
}

pub fn root_conversation_id() -> String {
    "root".to_string()
}
