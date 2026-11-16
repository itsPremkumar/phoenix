use thiserror::Error;

#[derive(Debug, Error)]
pub enum SwarmError {
    #[error("storage error: {0}")]
    Storage(String),

    #[error("worker `{0}` is not authenticated")]
    Unauthenticated(String),

    #[error("credential `{0}` is expired or revoked")]
    CredentialInvalid(String),

    #[error("fence conflict on lease {0}: expected fence >= {1}, saw {2}")]
    FenceConflict(String, u64, u64),

    #[error("lease {0} is {1}; action refused")]
    LeaseStateInvalid(String, String),

    #[error("claim race lost on task {0}")]
    ClaimRaceLost(String),

    #[error("plan proposal {0} failed validation: {1}")]
    PlanInvalid(String, String),

    #[error("proposal {0} requires operator activation")]
    ActivationRequired(String),

    #[error("message {0} already delivered (idempotent drop)")]
    DuplicateMessage(String),

    #[error("payload too large: {0} bytes exceeds limit {1}")]
    PayloadTooLarge(usize, usize),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("invalid input: {0}")]
    Invalid(String),

    #[error("policy denied: {0}")]
    PolicyDenied(String),

    #[error("surrealdb: {0}")]
    Surreal(String),

    #[error("serde: {0}")]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, SwarmError>;
