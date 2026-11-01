//! The errors this crate reports.

use phoenix_core::PhoenixError;

/// The result type used throughout the SurrealDB backend.
pub type SurrealResult<T> = Result<T, SurrealError>;

/// Everything that can go wrong talking to SurrealDB.
#[derive(Debug, thiserror::Error)]
pub enum SurrealError {
    /// The datastore could not be opened, or the namespace could not be selected.
    #[error("cannot reach the database: {0}")]
    Connect(String),
    /// The embedded datastore is held by another process.
    ///
    /// SurrealKV takes an exclusive lock on its directory, so exactly one process may
    /// open it. This is reported separately from a generic connection failure because
    /// the fix is specific: stop the other process, or share a SurrealDB server.
    #[error("the local datastore is in use by another process: {0}")]
    Locked(String),
    /// A statement failed, either as a whole or in one of its parts.
    #[error("the database rejected a statement: {0}")]
    Query(String),
    /// A transaction could not be begun, committed or rolled back.
    #[error("the transaction failed: {0}")]
    Transaction(String),
    /// A record could not be read, or could not be written.
    #[error("the record could not be stored: {0}")]
    Record(String),
    /// The datastore did not answer a health probe.
    #[error("the database is not healthy: {0}")]
    Health(String),
    /// A backup could not be written, or a restore could not be read.
    #[error("the backup failed: {0}")]
    Backup(String),
    /// Anything a repository surfaced while working through Phoenix's own
    /// error type inside a closure that reports `SurrealError`.
    #[error("{0}")]
    Other(String),
}

impl From<SurrealError> for PhoenixError {
    fn from(error: SurrealError) -> Self {
        match error {
            SurrealError::Connect(message)
            | SurrealError::Locked(message)
            | SurrealError::Query(message)
            | SurrealError::Transaction(message)
            | SurrealError::Record(message)
            | SurrealError::Health(message)
            | SurrealError::Backup(message)
            | SurrealError::Other(message) => PhoenixError::Storage(message),
        }
    }
}

impl From<PhoenixError> for SurrealError {
    fn from(error: PhoenixError) -> Self {
        SurrealError::Other(error.to_string())
    }
}
