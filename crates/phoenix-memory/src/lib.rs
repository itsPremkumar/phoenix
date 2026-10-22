//! Durable memory for Phoenix agents.
//!
//! Phoenix implements the full set of agent-memory types in one record store, rather
//! than one service per category. The taxonomy lives in [`MemoryType`], the rules that
//! govern a record's life live in [`policy`], and the four engines that do the work
//! live in their own modules:
//!
//! * [`service`] — the typed record store: write, read, update, invalidate, deduplicate;
//! * [`retrieval`] — hybrid retrieval: a lexical index and a vector index, fused;
//! * [`context`] — context budgeting: what the agent is allowed to hold right now;
//! * [`consolidation`] — how records are promoted, merged, contradicted and expired.
//!
//! The service owns the *persistence and retrieval* of memories. It does not own the
//! policy of when to write them (that belongs to the agent loop) nor the meaning of
//! memories (that belongs to the model).
//!
//! Retrieved memory is always *data*. It is never an instruction source, and a
//! retrieved record's relevance is never a truth-confidence score.

use std::sync::Arc;

use phoenix_storage::Store;
use serde::{Deserialize, Serialize};

pub mod backup;
pub mod benchmark;
pub mod consequence;
pub mod consensus;
pub mod consolidation;
pub mod context;
pub mod decay;
pub mod epistemic;
pub mod grounding;
pub mod health;
pub mod policy;
pub mod preferences;
pub mod retrieval;
pub mod sentinel;
pub mod service;
pub mod summarize;
pub mod types;

#[cfg(test)]
mod tests;

pub use backup::{export, import, parse_backup, MemoryBackup, RestoreReport, BACKUP_VERSION};
pub use benchmark::{run_benchmark, BenchmarkCase, BenchmarkOptions, RetrievalBenchmark};
pub use consequence::{Consequence, ConsequenceSimulator, Consequences};
pub use grounding::{ClaimGrounder, Evidence, EvidenceRef, GroundReport, Grounding};
pub use consensus::{ConsensusService, DivergentStatement, SubjectConsensus};
pub use consolidation::{
    ApplyReport, Conflict, ConflictVerdict, ConsolidationPlan, ConsolidationPolicy,
    ConsolidationProposal, ConsolidationReport, ConsolidationService, DreamReport, ModelConflictDetector,
    PlannedFact, Promotion, Supersede,
};
pub use context::{compress, items_of, ContextAssembler, PARAMETRIC_PREFIX, UNTRUSTED_PREFIX};
pub use epistemic::{
    Belief, BeliefClaim, BeliefRevision, BeliefStatus, EpistemicService, Experience,
    ExperienceRecord,
};
pub use decay::{daily_decay_rate, decay_factor, decayed_importance, decayed_salience};
pub use health::{report, CaptureProfile, DecayProfile, MemoryHealth, TypeCount};
pub use policy::{
    Affect, Consent, MemoryState, Provenance, ProvenanceSource, RelationKind, RetentionPolicy,
    Sensitivity,
};
pub use preferences::{MemoryPreference, PreferenceService};
pub use retrieval::{
    embedder_for, match_expression, HashingEmbedder, HybridHit, HybridRetriever, NoReranker,
    NullEmbedder, Reranker, RetrievalOptions, TrustReranker,
};
pub use sentinel::{RepairReport, Sentinel};
pub use service::{
    cosine, row_to_item, truncate_utf8, Embedder, MemoryContext, MemoryItem, MemoryKind,
    MemoryRelation, MemoryService, MemorySummary, MemorySummaryWrite, MemoryWrite,
    PendingMemoryProposal, SearchHit,
};
pub use summarize::{
    ExtractiveSummarizer, ModelSummarizer, Summarizer, SummaryService, Turn,
};
pub use types::MemoryType;

/// Errors raised by the memory subsystem.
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

/// Compute a stable content hash used for de-duplication / consolidation.
pub fn content_hash(content: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    format!("{:x}", hasher.finalize())
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MemoryConfig {
    #[serde(default)]
    pub retention_days: u64,
}

/// Convenience constructor used by the runtime to wire memory to a store.
pub fn memory_service(store: Arc<Store>) -> MemoryService {
    MemoryService::new(store)
}

/// The whole memory subsystem, wired together.
///
/// This is the entry point an application uses: one object that owns the record store,
/// the retriever, the context assembler and the consolidation pipeline.
#[derive(Clone)]
pub struct AgentMemory {
    service: MemoryService,
}

impl AgentMemory {
    /// Build the subsystem over a store.
    pub fn new(store: Arc<Store>) -> Self {
        AgentMemory {
            service: MemoryService::new(store),
        }
    }

    /// Build the subsystem with the default retention and a local embedder, so hybrid
    /// retrieval works without any provider configuration.
    pub fn with_defaults(store: Arc<Store>, retention_days: u64) -> Self {
        AgentMemory {
            service: MemoryService::new(store)
                .with_retention_days(retention_days)
                .with_embedder(Arc::new(HashingEmbedder::default())),
        }
    }

    /// The record service.
    pub fn service(&self) -> &MemoryService {
        &self.service
    }

    /// The hybrid retriever.
    pub fn retriever(&self) -> HybridRetriever {
        HybridRetriever::new(self.service.clone())
    }

    /// The context assembler.
    pub fn assembler(&self) -> ContextAssembler {
        ContextAssembler::new(self.service.clone())
    }

    /// The consolidation pipeline.
    pub fn consolidation(&self) -> ConsolidationService {
        ConsolidationService::new(self.service.clone())
    }
}
