#![forbid(unsafe_code)]
//! phoenix-memory-retrieval extracted from phoenix-memory.

pub use phoenix_memory_cognition_engine::cognition_engine;
pub use phoenix_memory_service::decay;
pub use phoenix_memory_service::retrieval;
pub use phoenix_memory_service::service;
pub use phoenix_memory_service::{
    agentic_router, content_hash, context, grounding, lifecycle_jobs, MemoryError,
};
pub use phoenix_memory_types::{policy, types};
pub use phoenix_storage_surrealdb as storage_backend;
#[path = "retrieval/benchmark.rs"]
pub mod benchmark;
pub mod memory_tools;
pub mod strategies;
