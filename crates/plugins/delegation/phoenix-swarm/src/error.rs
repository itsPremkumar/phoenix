//! Error types for the Phoenix swarm subsystem.
//!
//! Errors are concrete and name the resource they concern, so an operator reading a log
//! line knows exactly which credential, lease, or proposal failed. Storage backends map
//! their native errors into [`SwarmError::Storage`] so callers never branch on a specific
//! database.

use thiserror::Error;

/// The unified error type for all swarm operations.
#[derive(Debug, Error)]
pub enum SwarmError {
    /// A failure in the backing store (SQLite or SurrealDB) that is not otherwise specific.
    #[error("storage error: {0}")]
    Storage(String),

    /// A request arrived without, or with an invalid, worker authentication.
    #[error("worker `{0}` is not authenticated")]
    Unauthenticated(String),

    /// The presented credential does not exist, has expired, or has been revoked.
    #[error("credential `{0}` is expired or revoked")]
    CredentialInvalid(String),

    /// A fenced write arrived with a stale fencing token and was rejected.
    #[error("fence conflict on lease {0}: expected fence >= {1}, saw {2}")]
    FenceConflict(String, u64, u64),

    /// The lease is in a state that does not permit the requested action.
    #[error("lease {0} is {1}; action refused")]
    LeaseStateInvalid(String, String),

    /// Two workers raced for the same task lease and this caller lost.
    #[error("claim race lost on task {0}")]
    ClaimRaceLost(String),

    /// A proposed plan failed structural or policy validation.
    #[error("plan proposal {0} failed validation: {1}")]
    PlanInvalid(String, String),

    /// The proposal is valid but requires explicit operator (or policy) activation.
    #[error("proposal {0} requires operator activation")]
    ActivationRequired(String),

    /// The same message id was delivered more than once; the duplicate was dropped.
    #[error("message {0} already delivered (idempotent drop)")]
    DuplicateMessage(String),

    /// A payload exceeded the configured size limit.
    #[error("payload too large: {0} bytes exceeds limit {1}")]
    PayloadTooLarge(usize, usize),

    /// The requested resource does not exist.
    #[error("not found: {0}")]
    NotFound(String),

    /// Generic invalid input that is the caller's fault.
    #[error("invalid input: {0}")]
    Invalid(String),

    /// A denial of service / abuse guard tripped (e.g. too many concurrent leases).
    #[error("policy denied: {0}")]
    PolicyDenied(String),

    /// SQLite backend error.
    #[error("sqlite: {0}")]
    Sql(#[from] rusqlite::Error),

    /// SurrealDB backend error.
    #[error("surrealdb: {0}")]
    Surreal(String),

    /// Serialization / deserialization failure.
    #[error("serde: {0}")]
    Json(#[from] serde_json::Error),
}

/// Convenience alias used throughout the crate.
pub type Result<T> = std::result::Result<T, SwarmError>;
