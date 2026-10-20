//! The error type for the evolution subsystem.

use phoenix_core::PhoenixError;

/// Errors raised by the evolution subsystem.
#[derive(Debug, thiserror::Error)]
pub enum EvolutionError {
    /// The requested target does not exist or cannot be read.
    #[error("evolution target not found: {0}")]
    TargetNotFound(String),

    /// The candidate is not a valid artifact.
    #[error("candidate is invalid: {0}")]
    InvalidCandidate(String),

    /// A hard constraint rejected the candidate.
    #[error("constraint `{constraint}` rejected the candidate: {message}")]
    Constraint { constraint: String, message: String },

    /// The candidate regressed against the baseline.
    #[error("candidate regressed: {baseline:.4} baseline vs {candidate:.4} candidate")]
    Regression { baseline: f64, candidate: f64 },

    /// A resource limit was reached.
    #[error("evolution budget exhausted: {0}")]
    BudgetExhausted(String),

    /// The provider failed, timed out or was rate limited.
    #[error("provider failure: {0}")]
    Provider(String),

    /// The job was cancelled.
    #[error("evolution job cancelled")]
    Cancelled,

    /// Another job already holds the target.
    #[error("another evolution job already holds `{target}`")]
    TargetBusy { target: String },

    /// The requested state transition is not legal.
    #[error("invalid evolution state transition: {0}")]
    InvalidTransition(String),

    /// A path escaped its permitted root.
    #[error("path `{0}` escapes the permitted root")]
    PathTraversal(String),

    /// The candidate would weaken a security policy.
    #[error("candidate violates a security policy: {0}")]
    PolicyViolation(String),

    /// The persistence layer failed.
    #[error("storage error: {0}")]
    Storage(String),

    /// A configuration value is not usable.
    #[error("invalid evolution configuration: {0}")]
    Config(String),
}

impl From<EvolutionError> for PhoenixError {
    fn from(error: EvolutionError) -> Self {
        match error {
            EvolutionError::Storage(message) => PhoenixError::Storage(message),
            EvolutionError::Provider(message) => PhoenixError::provider("evolution", message),
            EvolutionError::BudgetExhausted(message) => PhoenixError::BudgetExhausted(message),
            EvolutionError::Cancelled => PhoenixError::Cancelled,
            EvolutionError::Config(message) => PhoenixError::Config(message),
            other => PhoenixError::Internal(other.to_string()),
        }
    }
}

/// A result alias for the evolution subsystem.
pub type Result<T> = std::result::Result<T, EvolutionError>;
