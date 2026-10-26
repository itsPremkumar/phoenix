//! Error types for the durable harness.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("storage is open read-only")]
    ReadOnly,
    #[error("storage already owned by `{0}`")]
    AlreadyOwned(String),
    #[error("duplicate submission request: conversation `{0}` request `{1}`")]
    DuplicateRequest(String, String),
    #[error("commit rejected by storage: {0}")]
    Invalid(String),
    #[error("backend failure: {0}")]
    Backend(String),
}

#[derive(Debug, Error)]
pub enum HarnessError {
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error("conversation `{0}` is busy")]
    ConversationBusy(String),
    #[error("conversation `{0}` not found")]
    ConversationNotFound(String),
    #[error("submission `{0}` not found")]
    SubmissionNotFound(String),
    #[error("task `{0}` not found")]
    TaskNotFound(String),
    #[error("task `{0}` is parked ({1}) and must be retried or aborted")]
    TaskParked(String, String),
    #[error("unknown task kind `{0}`")]
    UnknownTaskKind(String),
    #[error("task `{0}` checkpoint version {2} is incompatible with definition version {1}")]
    CheckpointIncompatible(String, u32, u32),
    #[error("harness is read-only")]
    ReadOnly,
    #[error("harness is closed")]
    Closed,
    #[error("commit rejected: {0}")]
    Commit(String),
    #[error("unknown tool `{0}`")]
    UnknownTool(String),
    #[error("tool `{0}` is not callable by this caller")]
    ToolCallerMismatch(String),
    #[error("invalid tool arguments for `{0}`: {1}")]
    InvalidToolArgs(String, String),
    #[error("extension `{0}` is not installed")]
    MissingExtension(String),
    #[error("no execution environment available for `{0}`")]
    NoEnvironment(String),
}

#[derive(Debug, Error)]
pub enum CommitError {
    #[error("{0}")]
    Rejected(String),
}
