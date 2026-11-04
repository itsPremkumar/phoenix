//! The error type for recursive agent harnessing.
//!
//! Every failure mode the method can hit is named, because the failure is usually evidence:
//! a stage that fell back, a selection that could not commit, a budget identity that did not
//! close. The message is what a reader sees, so it carries the actionable detail.

use phoenix_core::PhoenixError;

/// The result type used throughout the crate.
pub type Result<T> = std::result::Result<T, HarnessError>;

/// Everything that can go wrong while harnessing.
#[derive(Debug, thiserror::Error)]
pub enum HarnessError {
    /// The proposed harness tree is not a valid harness.
    #[error("invalid harness tree: {0}")]
    Tree(String),

    /// The surface specification itself is wrong.
    #[error("surface error: {0}")]
    Surface(String),

    /// The evidence tree could not be built, or it would have leaked a forbidden file.
    #[error("evidence error: {0}")]
    Context(String),

    /// A proposer session did not produce a usable reply.
    #[error("proposer failed: {0}")]
    Proposer(String),

    /// The run did not land on its budget identity (`R = 4k`, `P = 3k`).
    #[error("budget identity violated: {0}")]
    Budget(String),

    /// The benchmark adapter failed.
    #[error("adapter error: {0}")]
    Adapter(String),

    /// The substrate failed to materialise or run a harness.
    #[error("substrate error: {0}")]
    Substrate(String),

    /// The selection could not commit to a candidate.
    #[error("selection failed: {0}")]
    Selection(String),

    /// The configuration is not usable.
    #[error("configuration error: {0}")]
    Config(String),

    /// The run record could not be written.
    #[error("storage error: {0}")]
    Storage(String),

    /// A filesystem operation failed.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    /// A (de)serialisation failed.
    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),

    /// Something in the Phoenix runtime failed.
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
