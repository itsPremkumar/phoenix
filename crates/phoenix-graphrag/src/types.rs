//! The value types the graph engine exchanges with its callers.

use serde::{Deserialize, Serialize};

/// A document to ingest into the graph.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphIngest {
    /// The full text of the document.
    pub text: String,
    /// A human-facing title.
    pub title: String,
    /// Where the document came from: `text`, `message`, `file`, `url`, …
    pub source_kind: String,
    /// A stable reference to the source, when one exists.
    pub source_ref: Option<String>,
}

/// What one ingest pass produced.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IngestReport {
    pub document_id: String,
    /// True when the content hash matched an existing document and the
    /// pipeline was skipped.
    pub skipped: bool,
    pub reason: Option<String>,
    pub chunks: usize,
    pub entities: usize,
    pub relations: usize,
    pub claims: usize,
    /// How many prior facts were expired as contradicted.
    pub contradictions: usize,
}

/// An entity as an extractor emits it, before merging.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractedEntity {
    pub name: String,
    pub entity_type: String,
    pub description: String,
}

/// A relation as an extractor emits it, before endpoint resolution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractedRelation {
    pub source: String,
    pub target: String,
    pub predicate: String,
    pub fact: String,
    pub confidence: f64,
    /// `positive` or `negative`; a flip on the same triple is a contradiction.
    pub polarity: String,
}

/// A claim as an extractor emits it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractedClaim {
    pub subject: String,
    pub predicate: String,
    pub object: Option<String>,
    pub claim_text: String,
    pub claim_type: String,
}

/// One extractor's output for one chunk.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExtractionOutput {
    pub entities: Vec<ExtractedEntity>,
    pub relations: Vec<ExtractedRelation>,
    pub claims: Vec<ExtractedClaim>,
}

/// The retrieval mode, after the systems this engine draws from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchMode {
    /// LightRAG-style: entities → incident edges → source chunks.
    Local,
    /// GraphRAG-style map-reduce over community reports.
    Global,
    /// GraphRAG DRIFT: community-report seeds expanded by a local walk.
    Drift,
    /// HippoRAG-2-style Personalized PageRank association.
    Ppr,
}

impl SearchMode {
    /// The mode's name, as stored in traces and logs.
    pub fn as_str(&self) -> &'static str {
        match self {
            SearchMode::Local => "local",
            SearchMode::Global => "global",
            SearchMode::Drift => "drift",
            SearchMode::Ppr => "ppr",
        }
    }
}

/// One retrieval request.
#[derive(Debug, Clone)]
pub struct GraphQuery {
    pub query: String,
    pub mode: SearchMode,
    /// How many entities/communities to return.
    pub top_k: usize,
    /// The candidate pool the database fuses over.
    pub pool: usize,
    /// The community level global/drift operate on.
    pub level: Option<i64>,
    /// Whether expired (contradicted) facts may appear.
    pub include_expired: bool,
}

impl Default for GraphQuery {
    fn default() -> Self {
        GraphQuery {
            query: String::new(),
            mode: SearchMode::Local,
            top_k: 8,
            pool: 32,
            level: None,
            include_expired: false,
        }
    }
}

/// An entity hit in a context bundle.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntityHit {
    pub entity_id: String,
    pub name: String,
    pub entity_type: String,
    pub description: String,
    pub score: f64,
    pub degree: i64,
    pub pagerank: f64,
    pub community_id: Option<String>,
}

/// A relation hit in a context bundle.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelationHit {
    pub relation_id: String,
    pub from_entity: String,
    pub from_name: String,
    pub to_entity: String,
    pub to_name: String,
    pub predicate: String,
    pub fact: String,
    pub weight: f64,
    pub score: f64,
    pub valid_at: Option<String>,
    pub invalid_at: Option<String>,
    pub expired_at: Option<String>,
}

/// A source-chunk hit in a context bundle.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChunkHit {
    pub chunk_id: String,
    pub document_id: String,
    pub ordinal: i64,
    pub text: String,
    pub score: f64,
}

/// A community hit in a context bundle.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommunityHit {
    pub community_id: String,
    pub level: i64,
    pub title: String,
    pub summary: String,
    pub rank: f64,
    pub node_count: i64,
    pub relevance: f64,
}

/// A claim hit in a context bundle.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClaimHit {
    pub claim_id: String,
    pub claim_text: String,
    pub claim_type: String,
    pub status: String,
}

/// What a retrieval actually consulted — the audit half of the bundle.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TraceSummary {
    pub seeds: usize,
    pub candidates: usize,
    pub edges_walked: usize,
    pub communities_considered: usize,
}

/// The retrieval result: everything an answering pass needs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphContextBundle {
    pub mode: &'static str,
    pub query: String,
    pub entities: Vec<EntityHit>,
    pub relations: Vec<RelationHit>,
    pub chunks: Vec<ChunkHit>,
    pub communities: Vec<CommunityHit>,
    pub claims: Vec<ClaimHit>,
    pub trace: TraceSummary,
    pub elapsed_ms: u64,
}

impl GraphContextBundle {
    /// An empty bundle for a query that matched nothing.
    pub fn empty(mode: SearchMode, query: &str) -> Self {
        GraphContextBundle {
            mode: mode.as_str(),
            query: query.to_string(),
            entities: Vec::new(),
            relations: Vec::new(),
            chunks: Vec::new(),
            communities: Vec::new(),
            claims: Vec::new(),
            trace: TraceSummary::default(),
            elapsed_ms: 0,
        }
    }
}

/// What one analysis pass produced.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalysisReport {
    pub entities: usize,
    pub relations: usize,
    pub levels: usize,
    pub communities: usize,
    pub duration_ms: u64,
}
