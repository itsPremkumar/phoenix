//! Graph engineering for Phoenix: construction, analysis and retrieval over a
//! knowledge graph stored in SurrealDB.
//!
//! This crate is the intelligence half of the Phoenix Graph Engine. The storage
//! half — the SurrealQL schema and the typed repository — lives in
//! `phoenix-storage-surrealdb`; the design brief and the survey of the systems
//! this implementation draws from (Microsoft GraphRAG, LightRAG, HippoRAG 2,
//! Graphiti, nano-graphrag) live in `GRAPH_ENGINEERING.md` at the repository
//! root.
//!
//! # The lifecycle
//!
//! 1. [`GraphEngine::ingest`] — chunk a document, extract entities, relations
//!    and claims, merge them into the graph with LightRAG-style upsert
//!    semantics, apply Graphiti-style bi-temporal validity, and record
//!    chunk→entity provenance edges.
//! 2. [`GraphEngine::analyze`] — recompute degrees, PageRank, hierarchical
//!    Leiden-style communities and per-community reports.
//! 3. [`GraphEngine::query`] — answer through one of four retrieval modes:
//!    `local` (entities → edges → chunks), `global` (community map-reduce),
//!    `drift` (global seeds, local walk) or `ppr` (Personalized PageRank
//!    association, after HippoRAG 2).
//!
//! # Offline by default
//!
//! Extraction goes through the [`extract::KnowledgeExtractor`] trait. The
//! shipped [`extract::HeuristicExtractor`] builds a real graph with zero
//! providers; an [`extract::LlmExtractor`] replaces it when a model is
//! configured. Embeddings follow the same rule through the
//! [`embed::HashingEmbedder`] default.

pub mod chunking;
pub mod community;
pub mod embed;
pub mod extract;
pub mod merge;
pub mod pagerank;
pub mod plugin;
pub mod report;
pub mod search;
pub mod service;
pub mod temporal;
pub mod types;

pub use chunking::{Chunk, chunk_text};
pub use embed::HashingEmbedder;
pub use extract::{GraphLlm, HeuristicExtractor, KnowledgeExtractor, LlmExtractor};
// The scope is a storage concept, but every engine caller needs it, so the
// facade re-exports it rather than making callers depend on the storage crate.
pub use phoenix_storage_surrealdb::GraphScope;
pub use service::{GraphEngine, GraphEngineConfig};
pub use plugin::GraphPlugin;
pub use types::{
    AnalysisReport, ChunkHit, ClaimHit, CommunityHit, EntityHit, GraphContextBundle,
    GraphIngest, GraphQuery, IngestReport, RelationHit, SearchMode, TraceSummary,
};
