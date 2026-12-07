#![forbid(unsafe_code)]
//! Cognition and lifecycle modules extracted from phoenix-memory.

pub use failure::FailureRecoveryService;
pub use phoenix_memory_cognition_engine::cognition_engine;
pub use phoenix_memory_service::retrieval;
pub use phoenix_memory_service::retrieval::{HybridHit, HybridRetriever, RetrievalOptions};
pub use phoenix_memory_service::service;
pub use phoenix_memory_service::service::MemoryWrite;
pub use phoenix_memory_service::service::{
    cosine, truncate_utf8, try_row_to_item, Embedder, MemoryItem, MemoryService, SearchHit,
};
pub use phoenix_memory_service::{
    agentic_router, consolidation, content_hash, context, decay, grounding, lifecycle_jobs,
    MemoryError, MemoryServiceBinding,
};
pub use phoenix_memory_types::policy::{Provenance, ProvenanceSource};
pub use phoenix_memory_types::types::MemoryType;
pub use phoenix_memory_types::{policy, types};
pub use phoenix_storage_surrealdb as storage_backend;

#[path = "confidence.rs"]
pub mod confidence;

#[path = "cognition/consensus.rs"]
pub mod consensus;
#[path = "cognition/consequence.rs"]
pub mod consequence;
#[path = "cognition/epistemic.rs"]
pub mod epistemic;
#[path = "cognition/failure.rs"]
pub mod failure;
#[path = "cognition/preferences.rs"]
pub mod preferences;
#[path = "lifecycle/sentinel.rs"]
pub mod sentinel;
#[path = "cognition/summarize.rs"]
pub mod summarize;

impl MemoryServiceBinding for FailureRecoveryService {
    fn bind_memory(&self, service: MemoryService) -> Self {
        FailureRecoveryService::bind_memory(self, service)
    }
}
