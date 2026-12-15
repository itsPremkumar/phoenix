use phoenix_core::PhoenixError;

pub type SurrealResult<T> = Result<T, SurrealError>;

#[derive(Debug, thiserror::Error)]
pub enum SurrealError {
    #[error("cannot reach the database: {0}")]
    Connect(String),
    #[error("the local datastore is in use by another process: {0}")]
    Locked(String),
    #[error("the database rejected a statement: {0}")]
    Query(String),
    #[error("the transaction failed: {0}")]
    Transaction(String),
    #[error("the record could not be stored: {0}")]
    Record(String),
    #[error("the database is not healthy: {0}")]
    Health(String),
    #[error("the backup failed: {0}")]
    Backup(String),
    #[error("{0}")]
    Other(String),
}

impl SurrealError {
    /// Coarse, static error kind: the telemetry label (for example
    /// `phoenix.db.migration.failed`) and the prefix of a flattened storage
    /// error.
    ///
    /// Derived from the variant only: the payload of a `SurrealError::Query`
    /// can embed the failed statement text, so it must never be formatted into
    /// an event. The labels are the ones already emitted by the migration
    /// telemetry (`connect`, `locked`, `query`, `transaction`, `record`,
    /// `health`, `backup`, `other`).
    pub fn kind(&self) -> &'static str {
        match self {
            SurrealError::Connect(_) => "connect",
            SurrealError::Locked(_) => "locked",
            SurrealError::Query(_) => "query",
            SurrealError::Transaction(_) => "transaction",
            SurrealError::Record(_) => "record",
            SurrealError::Health(_) => "health",
            SurrealError::Backup(_) => "backup",
            SurrealError::Other(_) => "other",
        }
    }

    /// Whether this is SurrealDB's retryable write conflict.
    ///
    /// Wraps the engine's existing conflict classification (the same one the
    /// transaction retry loops use) so call sites no longer match the display
    /// text themselves.
    pub fn is_conflict(&self) -> bool {
        is_retryable_conflict(&self.to_string())
    }
}

/// Classify a SurrealDB error message as a retryable write conflict.
///
/// Shared by the engine's transaction retry loops (which classify raw driver
/// errors) and [`SurrealError::is_conflict`] (which classifies typed engine
/// errors). Validation errors are never conflicts: retrying them cannot help.
pub(crate) fn is_retryable_conflict(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    [
        "write conflict",
        "transaction conflict",
        "can be retried",
        "concurrent transaction",
        "too many concurrent",
    ]
    .iter()
    .any(|needle| message.contains(needle))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflict_detection_is_typed_not_string_based() {
        // Callers ask the error whether it is a retryable conflict instead of
        // matching the display text themselves.
        assert!(SurrealError::Transaction("write conflict: retry".into()).is_conflict());
        assert!(SurrealError::Query("Transaction conflict".into()).is_conflict());
        assert!(SurrealError::Query("too many concurrent transactions".into()).is_conflict());
        assert!(!SurrealError::Query("syntax error".into()).is_conflict());
        assert!(!SurrealError::Record("invalid RFC3339 datetime".into()).is_conflict());
        assert!(!SurrealError::Connect("cannot reach the database".into()).is_conflict());
    }
}
