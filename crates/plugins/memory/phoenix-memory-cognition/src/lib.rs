//! Cognition and lifecycle modules extracted from phoenix-memory.
#![allow(unused_imports, dead_code)]

pub use phoenix_storage_surrealdb as storage_backend;
pub use phoenix_memory_types::{types, policy};
pub use phoenix_memory_types::types::MemoryType;
pub use phoenix_memory_service::service;
pub use phoenix_memory_service::service::{MemoryService, MemoryServiceBinding, MemoryItem, cosine, truncate_utf8, try_row_to_item, Embedder, SearchHit};
pub use phoenix_memory_service::{MemoryError, content_hash, lifecycle_jobs, context, grounding, agentic_router, consolidation, decay};
pub use phoenix_memory_cognition_engine::cognition_engine;
pub use phoenix_memory_service::retrieval;
pub use cognition::epistemic;

pub mod cognition;
pub mod lifecycle;

