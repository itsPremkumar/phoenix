#![forbid(unsafe_code)]
//! phoenix-memory-retrieval extracted from phoenix-memory.
#![allow(unused_imports, dead_code)]

pub use phoenix_storage_surrealdb as storage_backend;
pub use phoenix_memory_types::{types, policy};
pub use phoenix_memory_service::service;
pub use phoenix_memory_service::retrieval;
pub use phoenix_memory_service::{MemoryError, content_hash, lifecycle_jobs, context, grounding, agentic_router};
pub use phoenix_memory_cognition_engine::cognition_engine;
pub use phoenix_memory_service::decay;
pub mod strategies;
pub mod memory_tools;
#[path = "retrieval/benchmark.rs"]
pub mod benchmark;

