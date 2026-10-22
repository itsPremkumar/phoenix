//! The errors this layer can report.
//!
//! The vocabulary is deliberately narrow. Every failure is one of: the store refused
//! the write, the thing asked for is not there, the request was malformed, a limit was
//! exceeded, a protected field was touched, the git repository refused, the filesystem
//! refused, or the configuration is wrong.
//!
//! A caller can always tell *which* of those happened without parsing a message, because
//! that is what a program does with an error. The message says what happened; the
//! variant says what to do about it.

use phoenix_core::PhoenixError;

/// The result type used across this crate.
pub type LettaResult<T> = Result<T, LettaError>;

/// Everything that can go wrong in the Letta layer.
#[derive(Debug, thiserror::Error)]
pub enum LettaError {
    /// The store refused the operation.
    #[error("storage error: {0}")]
    Storage(String),

    /// The thing asked for is not there.
    #[error("{entity} not found: {id}")]
    NotFound {
        /// What kind of thing was asked for.
        entity: &'static str,
        /// The identifier that was used.
        id: String,
    },

    /// The request was malformed.
    #[error("invalid input: {0}")]
    Invalid(String),

    /// A configured limit was exceeded.
    #[error("limit exceeded: {0}")]
    Limit(String),

    /// A protected field was changed by something that may not change it.
    #[error("protected field: {0}")]
    Protected(String),

    /// The git repository refused an operation.
    #[error("git error: {0}")]
    Git(String),

    /// The filesystem refused an operation.
    #[error("filesystem error: {0}")]
    Io(String),

    /// The configuration is wrong.
    #[error("configuration error: {0}")]
    Config(String),
}

impl LettaError {
    /// A not-found error for a named entity.
    pub fn not_found(entity: &'static str, id: impl Into<String>) -> Self {
        Self::NotFound {
            entity,
            id: id.into(),
        }
    }

    /// Whether the error is a "that is not there" answer rather than a failure.
    ///
    /// A caller that is probing for existence needs to tell a missing record from a
    /// broken store, because only the first is an ordinary answer.
    pub fn is_not_found(&self) -> bool {
        matches!(self, Self::NotFound { .. })
    }
}

impl From<LettaError> for PhoenixError {
    fn from(error: LettaError) -> Self {
        match error {
            LettaError::Storage(message) => PhoenixError::Storage(message),
            LettaError::NotFound { entity, id } => PhoenixError::NotFound { entity, id },
            LettaError::Invalid(message) => PhoenixError::Invalid(message),
            LettaError::Config(message) => PhoenixError::Config(message),
            other => PhoenixError::Storage(other.to_string()),
        }
    }
}
