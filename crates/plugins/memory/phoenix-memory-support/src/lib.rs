//! Support modules extracted from phoenix-memory.
#![allow(unused_imports, dead_code, ambiguous_glob_reexports)]

pub use phoenix_memory_service::*;
pub use phoenix_memory_cognition::*;
pub use phoenix_memory_retrieval::*;
pub use phoenix_memory_types::*;
pub use phoenix_storage_surrealdb as storage_backend;
pub use phoenix_memory_types::{types, policy};
pub use phoenix_memory_types::types::MemoryType;
pub use phoenix_memory_service::service;
pub use phoenix_memory_service::service::{cosine, Embedder, MemoryItem, MemoryService, MemoryServiceBinding, MemoryWrite, SearchHit, truncate_utf8};
pub use phoenix_memory_service::{MemoryError, content_hash, lifecycle_jobs, context, grounding, agentic_router, consolidation, decay, retrieval};
pub use phoenix_memory_cognition_engine::cognition_engine;
pub use phoenix_memory_cognition::{cognition, lifecycle};
pub use phoenix_memory_cognition::cognition::{epistemic, preferences, consensus, consequence, summarize};
pub use phoenix_memory_cognition::lifecycle::sentinel;
pub use phoenix_memory_retrieval::strategies;

pub mod structures;
pub mod operations;
pub mod plugins;

