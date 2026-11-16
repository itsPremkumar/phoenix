use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphIngest {
    pub text: String,
    pub title: String,
    pub source_kind: String,
    pub source_ref: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IngestReport {
    pub document_id: String,
    pub skipped: bool,
    pub reason: Option<String>,
    pub chunks: usize,
    pub entities: usize,
    pub relations: usize,
    pub claims: usize,
    pub contradictions: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractedEntity {
    pub name: String,
    pub entity_type: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractedRelation {
    pub source: String,
    pub target: String,
    pub predicate: String,
    pub fact: String,
    pub confidence: f64,
    pub polarity: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractedClaim {
    pub subject: String,
    pub predicate: String,
    pub object: Option<String>,
    pub claim_text: String,
    pub claim_type: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExtractionOutput {
    pub entities: Vec<ExtractedEntity>,
    pub relations: Vec<ExtractedRelation>,
    pub claims: Vec<ExtractedClaim>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchMode {
    Local,
    Global,
    Drift,
    Ppr,
}

impl SearchMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            SearchMode::Local => "local",
            SearchMode::Global => "global",
            SearchMode::Drift => "drift",
            SearchMode::Ppr => "ppr",
        }
    }
}

#[derive(Debug, Clone)]
pub struct GraphQuery {
    pub query: String,
    pub mode: SearchMode,
    pub top_k: usize,
    pub pool: usize,
    pub level: Option<i64>,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChunkHit {
    pub chunk_id: String,
    pub document_id: String,
    pub ordinal: i64,
    pub text: String,
    pub score: f64,
}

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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClaimHit {
    pub claim_id: String,
    pub claim_text: String,
    pub claim_type: String,
    pub status: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TraceSummary {
    pub seeds: usize,
    pub candidates: usize,
    pub edges_walked: usize,
    pub communities_considered: usize,
}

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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalysisReport {
    pub entities: usize,
    pub relations: usize,
    pub levels: usize,
    pub communities: usize,
    pub duration_ms: u64,
}
