use phoenix_core::PhoenixError;

pub type SurrealResult<T> = Result<T, SurrealError>;

#[derive(Debug, thiserror::Error)]
pub enum SurrealError {
    #[error("cannot reach the database: {0}")]
    Connect(String),
    #[error("the local datastore is in use by another process: {0}")]
    Locked(String),
    #[error("the database rejected a statement: {0}")]
    Query(String),
    #[error("the transaction failed: {0}")]
    Transaction(String),
    #[error("the record could not be stored: {0}")]
    Record(String),
    #[error("the database is not healthy: {0}")]
    Health(String),
    #[error("the backup failed: {0}")]
    Backup(String),
    #[error("{0}")]
    Other(String),
}

impl From<SurrealError> for PhoenixError {
    fn from(error: SurrealError) -> Self {
        match error {
            SurrealError::Connect(message)
            | SurrealError::Locked(message)
            | SurrealError::Query(message)
            | SurrealError::Transaction(message)
            | SurrealError::Record(message)
            | SurrealError::Health(message)
            | SurrealError::Backup(message)
            | SurrealError::Other(message) => PhoenixError::Storage(message),
        }
    }
}

impl From<PhoenixError> for SurrealError {
    fn from(error: PhoenixError) -> Self {
        SurrealError::Other(error.to_string())
    }
}
