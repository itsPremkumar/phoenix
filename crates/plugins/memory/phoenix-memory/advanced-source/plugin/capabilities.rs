//! Capability tokens used to resolve plugins without hard dependencies.

/// Capability namespaces.
pub mod cap {
    pub const STORAGE_SURREALDB: &str = "storage.surrealdb";
    pub const MEMORY_PREFIX: &str = "memory.";
    pub const RETRIEVAL_EXACT: &str = "retrieval.exact_keyed";
    pub const RETRIEVAL_LEXICAL: &str = "retrieval.lexical_bm25";
    pub const RETRIEVAL_VECTOR: &str = "retrieval.vector_hnsw";
    pub const RETRIEVAL_HYBRID: &str = "retrieval.hybrid_rrf";
    pub const RETRIEVAL_GRAPH: &str = "retrieval.graph_traversal";
    pub const RETRIEVAL_TEMPORAL: &str = "retrieval.temporal";
    pub const EMBEDDER_LOCAL: &str = "embedder.local";
    pub const LIFECYCLE_CONSOLIDATION: &str = "lifecycle.consolidation";
    pub const LIFECYCLE_DECAY: &str = "lifecycle.decay";
    pub const LIFECYCLE_RECONCILIATION: &str = "lifecycle.reconciliation";
    pub const LIFECYCLE_REINFORCEMENT: &str = "lifecycle.reinforcement";
    pub const LIFECYCLE_FORGETTING: &str = "lifecycle.forgetting";
    pub const LIFECYCLE_PROPOSAL: &str = "lifecycle.proposal";
}

/// Build a `memory.<kind>` capability string from a memory kind.
pub fn memory_capability(kind: &str) -> String {
    format!("{}{}", cap::MEMORY_PREFIX, kind)
}
