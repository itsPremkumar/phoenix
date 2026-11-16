use phoenix_core::PhoenixError;

pub type LettaResult<T> = Result<T, LettaError>;

#[derive(Debug, thiserror::Error)]
pub enum LettaError {
    #[error("storage error: {0}")]
    Storage(String),

    #[error("{entity} not found: {id}")]
    NotFound {
        entity: &'static str,
        id: String,
    },

    #[error("invalid input: {0}")]
    Invalid(String),

    #[error("limit exceeded: {0}")]
    Limit(String),

    #[error("protected field: {0}")]
    Protected(String),

    #[error("git error: {0}")]
    Git(String),

    #[error("filesystem error: {0}")]
    Io(String),

    #[error("configuration error: {0}")]
    Config(String),
}

impl LettaError {
    pub fn not_found(entity: &'static str, id: impl Into<String>) -> Self {
        Self::NotFound {
            entity,
            id: id.into(),
        }
    }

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
