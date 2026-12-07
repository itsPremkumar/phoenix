#![forbid(unsafe_code)]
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
pub use phoenix_memory_service::MemoryServiceBinding;
pub use phoenix_memory_service::service::{cosine, Embedder, MemoryItem, MemoryService, MemoryWrite, SearchHit, truncate_utf8};
pub use phoenix_memory_service::{MemoryError, content_hash, lifecycle_jobs, context, grounding, agentic_router, consolidation, decay, retrieval};
pub use phoenix_memory_cognition_engine::cognition_engine;
pub use phoenix_memory_cognition::sentinel;
pub use phoenix_memory_retrieval::strategies;

pub mod structures;
#[path = "operations/backup.rs"]
pub mod backup;
#[path = "operations/health.rs"]
pub mod health;
#[path = "plugins/plugin.rs"]
pub mod plugin;
pub use phoenix_memory_service::consolidation::ConsolidationService;
pub use phoenix_memory_service::context::ContextAssembler;
pub use phoenix_memory_service::retrieval::{HybridRetriever, Reranker, TrustReranker};
pub use phoenix_memory_service::grounding::ClaimGrounder;
pub use phoenix_memory_service::decay::{daily_decay_rate, decay_factor};
pub use phoenix_memory_cognition::failure::FailureRecoveryService;
pub use phoenix_memory_cognition::preferences::PreferenceService;
pub use phoenix_memory_cognition::epistemic::EpistemicService;
pub use phoenix_memory_cognition::consensus::ConsensusService;
pub use phoenix_memory_cognition::consequence::ConsequenceSimulator;
pub use phoenix_memory_cognition::sentinel::Sentinel;
pub use phoenix_memory_cognition::summarize::SummaryService;
pub use phoenix_memory_retrieval::benchmark;
pub use phoenix_memory_retrieval::benchmark::{BenchmarkOptions, RetrievalBenchmark, StrategyBenchmarkReport};
pub use backup::{MemoryBackup, RestoreReport};
pub use health::MemoryHealth;
pub mod router;


