//! Graph engineering for Phoenix: construction, analysis and retrieval over a
//! knowledge graph stored in SurrealDB.
#![allow(unused_imports, unused_variables, dead_code)]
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

pub mod agent_graph_store;
pub mod api;
pub mod ast_graph;
pub mod chunking;
pub mod codegraph;
pub mod codeintel;
pub mod community;
pub mod compute;
pub mod domains;
pub mod drift_watcher;
pub mod embed;
pub mod extract;
pub mod got;
pub mod hipporag;
pub mod hybrid_rag;
pub mod merge;
pub mod pagerank;
pub mod pcst;
pub mod plugin;
pub mod proactive;
pub mod rag;
pub mod report;
pub mod resolution;
pub mod router;
pub mod routes;
pub mod search;
pub mod service;
pub mod temporal;
pub mod tools;
pub mod types;
pub mod workflow_dag;

pub use api::GraphPanelApi;
pub use ast_graph::{
    AstCodeGraph, AstDependencyEdge, AstGraphExtractor, AstSymbolKind, AstSymbolNode,
};
pub use chunking::{chunk_text, Chunk};
pub use compute::{CpmResult, GraphEdgeData, GraphNodeData, InProcessGraph, SubgraphBudget};
pub use domains::{
    CapabilityNode, CheckpointNode, ClaimStatus, EntityKind, EventEnvelope, GoalNode,
    KnowledgeClaim, KnowledgeEntity, PermissionScopeNode, PluginNode, ProvenanceRecord,
    RuleEvaluationNode, TaskDependencyEdge, TaskExecutionState, TaskNode, ToolNode, TriggerNode,
};
pub use drift_watcher::{DriftReport, DriftSeverity, SourceDriftWatcher, TrackedSourceState};
pub use embed::HashingEmbedder;
pub use extract::{GraphLlm, HeuristicExtractor, KnowledgeExtractor, LlmExtractor};
pub use got::{ThoughtEdge, ThoughtGraph, ThoughtNode, ThoughtOperationKind, ThoughtState};
pub use hipporag::{AssociativeHit, HippoMemoryGraph};
pub use hybrid_rag::{
    HybridSeed, RankedEvidence, RawEvidenceCandidate, StagedHybridGraphRag, StagedRetrievalResult,
};
pub use pcst::{PcstEdge, PcstNode, PcstPruner, PrunedSubgraph};
pub use proactive::{
    ChangefeedEvent, ProactiveChangefeedWatcher, ProactiveSuggestion, ProactiveTriggerType,
};
pub use resolution::{EntityResolutionEngine, MatchTier, ResolutionCandidate};
pub use workflow_dag::{DurableWorkflowManager, WorkerLease};
// The scope is a storage concept, but every engine caller needs it, so the
// facade re-exports it rather than making callers depend on the storage crate.
pub use phoenix_storage_surrealdb::GraphScope;
pub use plugin::GraphPlugin;
pub use service::{GraphEngine, GraphEngineConfig};
pub use tools::{GraphComputeTool, GraphIngestTool, GraphOfThoughtsTool, GraphQueryTool};
pub use types::{
    AnalysisReport, ChunkHit, ClaimHit, CommunityHit, EntityHit, GraphContextBundle, GraphIngest,
    GraphQuery, IngestReport, RelationHit, SearchMode, TraceSummary,
};
