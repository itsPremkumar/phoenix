//! Error type for the RAG integration.
//!
//! Every failure either comes from the shared SurrealDB engine or from the
//! Swiftide pipeline, so the error is a thin wrapper over those two.

/// An error raised by the RAG integration.
#[derive(Debug, thiserror::Error)]
pub enum RagError {
    /// The shared SurrealDB engine reported a failure.
    #[error(transparent)]
    Surreal(#[from] phoenix_storage_surrealdb::SurrealError),

    /// The Swiftide pipeline or a conversion reported a failure.
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

/// A result with [`RagError`] as its error type.
pub type RagResult<T> = Result<T, RagError>;
