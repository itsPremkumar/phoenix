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
    /// The consumer's cursor predates the retained changefeed window: entries
    /// between the cursor and the oldest retained one are gone. The consumer
    /// must run an authoritative full pass and advance its cursor to head.
    #[error(
        "the changefeed for `{table}` no longer retains versionstamp {cursor} \
         (oldest retained: {oldest_retained:?}); run an authoritative full pass \
         and reset the cursor to head"
    )]
    RetentionGap {
        table: String,
        cursor: u64,
        oldest_retained: Option<u64>,
    },
    #[error("{0}")]
    Other(String),
}

impl SurrealError {
    /// Coarse, static kind of the error, independent of its payload.
    ///
    /// The variant is the type-level fact; the message may embed statement
    /// text or server detail and must never be used to classify an error.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Connect(_) => "connect",
            Self::Locked(_) => "locked",
            Self::Query(_) => "query",
            Self::Transaction(_) => "transaction",
            Self::Record(_) => "record",
            Self::Health(_) => "health",
            Self::Backup(_) => "backup",
            Self::RetentionGap { .. } => "retention_gap",
            Self::Other(_) => "other",
        }
    }

    /// Whether this error is a retryable write/transaction conflict.
    ///
    /// The SDK error is flattened to text at the engine boundary, so the
    /// conflict classification is centralized here instead of repeated in
    /// every retry loop. It is deliberately conservative:
    ///
    /// - only `query` and `transaction` kinds can be conflicts; a connection,
    ///   record or backup error is never retried as one;
    /// - only the phrasings the server uses for a concurrent write are
    ///   matched, plus unique-key "already exists" and "already contains"
    ///   errors that callers resolve by re-reading the winning row;
    /// - validation, syntax and other constraint failures are never conflicts.
    pub fn is_conflict(&self) -> bool {
        if !matches!(self.kind(), "query" | "transaction") {
            return false;
        }
        let message = self.to_string();
        is_retryable_conflict(&message)
            || contains_any_phrase(&message, &["already exists", "already contains"])
    }
}

/// Classify a SurrealDB error message as a retryable write conflict.
///
/// Shared by the engine's transaction retry loops (which classify raw driver
/// errors) and [`SurrealError::is_conflict`] (which classifies typed engine
/// errors). Storage contracts use the same predicate after mapping errors to
/// the shared [`PhoenixError`] type. Validation errors are never conflicts:
/// retrying them cannot help.
pub fn is_retryable_conflict(message: &str) -> bool {
    contains_any_phrase(
        message,
        &[
            "write conflict",
            "transaction conflict",
            "can be retried",
            "concurrent transaction",
            "too many concurrent",
        ],
    )
}

fn contains_any_phrase(message: &str, phrases: &[&str]) -> bool {
    let message = message.to_ascii_lowercase();
    phrases.iter().any(|phrase| message.contains(phrase))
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
            gap @ SurrealError::RetentionGap { .. } => PhoenixError::Storage(gap.to_string()),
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
    fn conflict_detection_requires_a_query_or_transaction_kind() {
        // A lost write race is a conflict whether it surfaces from a statement
        // or from the transaction wrapper.
        let transaction = SurrealError::Transaction("cannot commit: Transaction conflict".into());
        assert_eq!(transaction.kind(), "transaction");
        assert!(transaction.is_conflict());
        assert!(SurrealError::Query("Write conflict: can be retried".into()).is_conflict());
        assert!(SurrealError::Query(
            "Database index `phoenix_workflow_plan_version` already contains 2, with record `plan:1`"
                .into()
        )
        .is_conflict());
        assert!(!SurrealError::Query(
            "Database index `phoenix_workflow_plan_version` failed to build, so it cannot enforce UNIQUE"
                .into()
        )
        .is_conflict());

        // The same text on a non-conflict kind is not a conflict: the kind is
        // part of the classification, not just the message.
        assert!(!SurrealError::Connect("write conflict".into()).is_conflict());
        assert!(!SurrealError::Record("already exists".into()).is_conflict());

        // Ordinary failures are never retried as conflicts.
        assert!(!SurrealError::Query("syntax error: unexpected token".into()).is_conflict());
    }
}
