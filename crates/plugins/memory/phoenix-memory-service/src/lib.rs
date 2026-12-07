#![forbid(unsafe_code)]
//! Shared service layer extracted from phoenix-memory.
#![allow(unused_imports, dead_code)]

pub use phoenix_storage_surrealdb as storage_backend;
pub use phoenix_memory_types::types;
pub use phoenix_memory_types::policy;
pub use service::{MemoryService, MemoryItem, MemoryWrite, cosine, truncate_utf8, try_row_to_item, Embedder, SearchHit};

#[derive(Debug, thiserror::Error)]
pub enum MemoryError {
    #[error("storage error: {0}")]
    Storage(String),
    #[error("invalid scope: {0}")]
    InvalidScope(String),
}

impl From<phoenix_core::PhoenixError> for MemoryError {
    fn from(e: phoenix_core::PhoenixError) -> Self {
        MemoryError::Storage(e.to_string())
    }
}

pub fn content_hash(content: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    format!("{:x}", hasher.finalize())
}
pub mod service; pub mod agentic_router; pub mod lifecycle_jobs; #[path = "context/context.rs"]
pub mod context; pub mod grounding;
pub mod consolidation;
pub mod retrieval;
pub mod decay;

pub trait MemoryServiceBinding: Clone + Send + Sync + 'static {
    fn bind_memory(&self, service: MemoryService) -> Self;
}

impl MemoryServiceBinding for MemoryService {
    fn bind_memory(&self, service: MemoryService) -> Self {
        service
    }
}

