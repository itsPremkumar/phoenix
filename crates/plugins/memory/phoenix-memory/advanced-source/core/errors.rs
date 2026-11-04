use thiserror::Error;

/// All errors the memory framework can surface.
#[derive(Debug, Error)]
pub enum MemoryError {
    #[error("record not found: {0}")]
    NotFound(String),

    #[error("revision conflict on {0}: expected {1}, found {2}")]
    RevisionConflict(String, u64, u64),

    #[error("permission denied for owner={0} scope={1}")]
    PermissionDenied(String, String),

    #[error("validation error: {0}")]
    Validation(String),

    #[error("backend error: {0}")]
    Backend(String),

    #[error("retrieval error: {0}")]
    Retrieval(String),

    #[error("plugin error: {0}")]
    Plugin(String),

    #[error("serialization error: {0}")]
    Serialization(String),

    #[error("unsupported operation: {0}")]
    Unsupported(String),
}

pub type Result<T> = std::result::Result<T, MemoryError>;
