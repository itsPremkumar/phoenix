#[derive(Debug, thiserror::Error)]
pub enum RagError {
    #[error(transparent)]
    Surreal(#[from] phoenix_storage_surrealdb::SurrealError),

    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

pub type RagResult<T> = Result<T, RagError>;
