use phoenix_core::PhoenixError;

#[derive(Debug, thiserror::Error)]
pub enum EvolutionError {
    #[error("evolution target not found: {0}")]
    TargetNotFound(String),

    #[error("candidate is invalid: {0}")]
    InvalidCandidate(String),

    #[error("constraint `{constraint}` rejected the candidate: {message}")]
    Constraint { constraint: String, message: String },

    #[error("candidate regressed: {baseline:.4} baseline vs {candidate:.4} candidate")]
    Regression { baseline: f64, candidate: f64 },

    #[error("evolution budget exhausted: {0}")]
    BudgetExhausted(String),

    #[error("provider failure: {0}")]
    Provider(String),

    #[error("evolution job cancelled")]
    Cancelled,

    #[error("another evolution job already holds `{target}`")]
    TargetBusy { target: String },

    #[error("invalid evolution state transition: {0}")]
    InvalidTransition(String),

    #[error(
        "stale evolution baseline: version {expected} was expected, but version {actual} is live"
    )]
    StaleBaseline { expected: i64, actual: i64 },

    #[error("evolution decision conflict: {0}")]
    DecisionConflict(String),

    #[error("path `{0}` escapes the permitted root")]
    PathTraversal(String),

    #[error("candidate violates a security policy: {0}")]
    PolicyViolation(String),

    #[error("storage error: {0}")]
    Storage(String),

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
            EvolutionError::StaleBaseline { expected, actual } => PhoenixError::Conflict(format!(
                "stale evolution baseline: version {expected} was expected, but version {actual} is live"
            )),
            EvolutionError::DecisionConflict(message) => PhoenixError::Conflict(message),
            other => PhoenixError::Internal(other.to_string()),
        }
    }
}

pub type Result<T> = std::result::Result<T, EvolutionError>;
