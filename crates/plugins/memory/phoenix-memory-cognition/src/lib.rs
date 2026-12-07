#![forbid(unsafe_code)]
//! Cognition and lifecycle modules extracted from phoenix-memory.
#![allow(unused_imports, dead_code)]

pub use phoenix_storage_surrealdb as storage_backend;
pub use phoenix_memory_types::{types, policy};
pub use phoenix_memory_types::types::MemoryType;
pub use phoenix_memory_types::policy::{Provenance, ProvenanceSource};
pub use phoenix_memory_service::retrieval::{HybridHit, HybridRetriever, RetrievalOptions};
pub use phoenix_memory_service::service::MemoryWrite;
pub use phoenix_memory_service::service;
pub use phoenix_memory_service::service::{MemoryService, MemoryItem, cosine, truncate_utf8, try_row_to_item, Embedder, SearchHit};
pub use phoenix_memory_service::{MemoryError, content_hash, lifecycle_jobs, context, grounding, agentic_router, consolidation, decay, MemoryServiceBinding};
pub use phoenix_memory_cognition_engine::cognition_engine;
pub use failure::FailureRecoveryService;
pub use phoenix_memory_service::retrieval;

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
#[path = "cognition/summarize.rs"]
pub mod summarize;
#[path = "lifecycle/sentinel.rs"]
pub mod sentinel;

impl MemoryServiceBinding for FailureRecoveryService {
    fn bind_memory(&self, service: MemoryService) -> Self {
        FailureRecoveryService::bind_memory(self, service)
    }
}
