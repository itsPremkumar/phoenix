#![forbid(unsafe_code)]
#![allow(unused_imports, unused_variables, dead_code)]

pub mod agent_graph_store;
pub mod api;
pub mod ast_graph;
pub mod chunking;
#[cfg(feature = "tree-sitter")]
pub use phoenix_codegraph::codegraph;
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
pub use phoenix_storage_surrealdb::GraphScope;
pub use plugin::GraphPlugin;
pub use service::{GraphEngine, GraphEngineConfig};
pub use tools::{GraphComputeTool, GraphIngestTool, GraphOfThoughtsTool, GraphQueryTool};
pub use types::{
    AnalysisReport, ChunkHit, ClaimHit, CommunityHit, EntityHit, GraphContextBundle, GraphIngest,
    GraphQuery, IngestReport, RelationHit, SearchMode, TraceSummary,
};
