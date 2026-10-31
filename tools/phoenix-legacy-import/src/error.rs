//! Conversion-specific errors keep the legacy source driver out of native storage.

pub type SurrealResult<T> = Result<T, ImportError>;
pub type SurrealError = ImportError;

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error(transparent)]
    Database(#[from] phoenix_storage_surrealdb::SurrealError),
    #[error("legacy source could not be read: {0}")]
    Source(#[from] rusqlite::Error),
    #[error(transparent)]
    Domain(#[from] phoenix_core::PhoenixError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("conversion failed: {0}")]
    Backup(String),
    #[error("record conversion failed: {0}")]
    Record(String),
}
