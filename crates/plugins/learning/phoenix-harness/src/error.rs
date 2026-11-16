use phoenix_core::PhoenixError;

pub type Result<T> = std::result::Result<T, HarnessError>;

#[derive(Debug, thiserror::Error)]
pub enum HarnessError {
    #[error("invalid harness tree: {0}")]
    Tree(String),

    #[error("surface error: {0}")]
    Surface(String),

    #[error("evidence error: {0}")]
    Context(String),

    #[error("proposer failed: {0}")]
    Proposer(String),

    #[error("budget identity violated: {0}")]
    Budget(String),

    #[error("adapter error: {0}")]
    Adapter(String),

    #[error("substrate error: {0}")]
    Substrate(String),

    #[error("selection failed: {0}")]
    Selection(String),

    #[error("configuration error: {0}")]
    Config(String),

    #[error("storage error: {0}")]
    Storage(String),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),

    #[error("phoenix error: {0}")]
    Phoenix(#[from] PhoenixError),
}

impl From<HarnessError> for PhoenixError {
    fn from(error: HarnessError) -> Self {
        match error {
            HarnessError::Config(message) => PhoenixError::Config(message),
            HarnessError::Storage(message) => PhoenixError::Storage(message),
            HarnessError::Adapter(message) | HarnessError::Substrate(message) => {
                PhoenixError::Provider {
                    provider: "harness".to_string(),
                    message,
                    status: None,
                    retryable: false,
                }
            }
            HarnessError::Proposer(message) => PhoenixError::Provider {
                provider: "harness".to_string(),
                message,
                status: None,
                retryable: true,
            },
            HarnessError::Io(inner) => PhoenixError::Io(inner),
            HarnessError::Serde(inner) => PhoenixError::Serde(inner),
            HarnessError::Phoenix(inner) => inner,
            other => PhoenixError::Internal(other.to_string()),
        }
    }
}
