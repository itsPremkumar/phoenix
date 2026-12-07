#![forbid(unsafe_code)]
//! Support modules extracted from phoenix-memory.

pub use phoenix_memory_cognition::sentinel;
pub use phoenix_memory_cognition::*;
pub use phoenix_memory_cognition_engine::cognition_engine;
pub use phoenix_memory_retrieval::strategies;
pub use phoenix_memory_retrieval::*;
pub use phoenix_memory_service::service;
pub use phoenix_memory_service::service::{
    cosine, truncate_utf8, Embedder, MemoryItem, MemoryService, MemoryWrite, SearchHit,
};
pub use phoenix_memory_service::MemoryServiceBinding;
pub use phoenix_memory_service::*;
pub use phoenix_memory_service::{
    agentic_router, consolidation, content_hash, context, decay, grounding, lifecycle_jobs,
    retrieval, MemoryError,
};
pub use phoenix_memory_types::types::MemoryType;
pub use phoenix_memory_types::*;
pub use phoenix_memory_types::{policy, types};
pub use phoenix_storage_surrealdb as storage_backend;

#[path = "operations/backup.rs"]
pub mod backup;
#[path = "operations/health.rs"]
pub mod health;
#[path = "plugins/plugin.rs"]
pub mod plugin;
pub mod structures;
pub use backup::{MemoryBackup, RestoreReport};
pub use health::MemoryHealth;
pub use phoenix_memory_cognition::consensus::ConsensusService;
pub use phoenix_memory_cognition::consequence::ConsequenceSimulator;
pub use phoenix_memory_cognition::epistemic::EpistemicService;
pub use phoenix_memory_cognition::failure::FailureRecoveryService;
pub use phoenix_memory_cognition::preferences::PreferenceService;
pub use phoenix_memory_cognition::sentinel::Sentinel;
pub use phoenix_memory_cognition::summarize::SummaryService;
pub use phoenix_memory_retrieval::benchmark;
pub use phoenix_memory_retrieval::benchmark::{
    BenchmarkOptions, RetrievalBenchmark, StrategyBenchmarkReport,
};
pub use phoenix_memory_service::consolidation::ConsolidationService;
pub use phoenix_memory_service::context::ContextAssembler;
pub use phoenix_memory_service::decay::{daily_decay_rate, decay_factor};
pub use phoenix_memory_service::grounding::ClaimGrounder;
pub use phoenix_memory_service::retrieval::{HybridRetriever, Reranker, TrustReranker};
pub mod router;
