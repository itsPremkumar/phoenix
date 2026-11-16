pub type AgentGraphStoreResult<T> = Result<T, AgentGraphStoreError>;

#[derive(Debug, thiserror::Error)]
pub enum AgentGraphStoreError {
    #[error("invalid agent graph store request: {message}")]
    InvalidRequest {
        message: String,
    },

    #[error("agent graph store internal error: {message}")]
    Internal {
        message: String,
    },
}
