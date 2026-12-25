use serde::{Deserialize, Serialize};
use surrealdb::types::SurrealValue;

#[derive(Debug, thiserror::Error)]
pub enum CognitionError {
    #[error("cognition storage error: {0}")]
    Storage(String),
    #[error("cognition record error: {0}")]
    Record(String),
    #[error("cognition llm error: {0}")]
    Llm(String),
    #[error("cognition embedding error: {0}")]
    Embedding(String),
}

pub type CognitionResult<T> = Result<T, CognitionError>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerScope {
    pub owner_id: String,
    pub scope: String,
}

impl OwnerScope {
    pub fn global(owner_id: impl Into<String>) -> Self {
        Self {
            owner_id: owner_id.into(),
            scope: "global".into(),
        }
    }

    pub fn workspace(owner_id: impl Into<String>, workspace: impl Into<String>) -> Self {
        Self {
            owner_id: owner_id.into(),
            scope: workspace.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactKind {
    Related,
    Causes,
    PartOf,
    Prefers,
    Owns,
    LocatedIn,
    WorksOn,
    Precedes,
    Contradicts,
    Supports,
}

impl FactKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            FactKind::Related => "related",
            FactKind::Causes => "causes",
            FactKind::PartOf => "part_of",
            FactKind::Prefers => "prefers",
            FactKind::Owns => "owns",
            FactKind::LocatedIn => "located_in",
            FactKind::WorksOn => "works_on",
            FactKind::Precedes => "precedes",
            FactKind::Contradicts => "contradicts",
            FactKind::Supports => "supports",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "related" => FactKind::Related,
            "causes" => FactKind::Causes,
            "part_of" => FactKind::PartOf,
            "prefers" => FactKind::Prefers,
            "owns" => FactKind::Owns,
            "located_in" => FactKind::LocatedIn,
            "works_on" => FactKind::WorksOn,
            "precedes" => FactKind::Precedes,
            "contradicts" => FactKind::Contradicts,
            "supports" => FactKind::Supports,
            _ => return None,
        })
    }

    pub const ALL: &'static [FactKind] = &[
        FactKind::Related,
        FactKind::Causes,
        FactKind::PartOf,
        FactKind::Prefers,
        FactKind::Owns,
        FactKind::LocatedIn,
        FactKind::WorksOn,
        FactKind::Precedes,
        FactKind::Contradicts,
        FactKind::Supports,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityType {
    User,
    Agent,
    Bot,
    Project,
    Tool,
    File,
    Concept,
    Organization,
    Location,
    Event,
    Other,
}

impl EntityType {
    pub fn as_str(&self) -> &'static str {
        match self {
            EntityType::User => "user",
            EntityType::Agent => "agent",
            EntityType::Bot => "bot",
            EntityType::Project => "project",
            EntityType::Tool => "tool",
            EntityType::File => "file",
            EntityType::Concept => "concept",
            EntityType::Organization => "organization",
            EntityType::Location => "location",
            EntityType::Event => "event",
            EntityType::Other => "other",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "user" => EntityType::User,
            "agent" => EntityType::Agent,
            "bot" => EntityType::Bot,
            "project" => EntityType::Project,
            "tool" => EntityType::Tool,
            "file" => EntityType::File,
            "concept" => EntityType::Concept,
            "organization" => EntityType::Organization,
            "location" => EntityType::Location,
            "event" => EntityType::Event,
            "other" => EntityType::Other,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntityRecord {
    pub record_id: String,
    pub name: String,
    pub name_normalized: String,
    pub entity_type: EntityType,
    pub summary: Option<String>,
    pub aliases: Vec<String>,
    pub observation_count: i64,
    pub salience: f64,
    pub first_seen_at: String,
    pub last_seen_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FactInput {
    pub from_name: String,
    pub to_name: String,
    pub kind: FactKind,
    pub fact_text: String,
    pub confidence: f64,
    pub t_valid: Option<String>,
    pub source_refs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FactRecord {
    pub fact_id: String,
    pub from_entity: String,
    pub to_entity: String,
    pub kind: FactKind,
    pub fact_text: String,
    pub confidence: f64,
    pub t_valid: String,
    pub t_invalid: Option<String>,
    pub observed_at: String,
    pub invalidated_by: Option<String>,
    pub source_refs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphNode {
    pub id: String,
    pub name_normalized: String,
    pub salience: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphEdge {
    pub from: String,
    pub to: String,
    pub kind: FactKind,
    pub weight: f64,
    pub fact_id: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GraphSnapshot {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScoredMemory {
    pub record_id: String,
    pub content: String,
    pub summary: Option<String>,
    pub memory_type: String,
    pub importance: f64,
    pub salience: f64,
    pub relevance: f64,
    pub recency: f64,
    pub score: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReflectionKind {
    Reflection,
    Generalization,
    Insight,
    GoalSeed,
}

impl ReflectionKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ReflectionKind::Reflection => "reflection",
            ReflectionKind::Generalization => "generalization",
            ReflectionKind::Insight => "insight",
            ReflectionKind::GoalSeed => "goal_seed",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReflectionInput {
    pub tree_id: String,
    pub parent_id: Option<String>,
    pub depth: i64,
    pub question: Option<String>,
    pub statement: String,
    pub evidence_ids: Vec<String>,
    pub importance: f64,
    pub kind: ReflectionKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReflectionRecord {
    pub record_id: String,
    pub tree_id: String,
    pub parent_id: Option<String>,
    pub depth: i64,
    pub question: Option<String>,
    pub statement: String,
    pub evidence_ids: Vec<String>,
    pub importance: f64,
    pub kind: ReflectionKind,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommunityRecord {
    pub record_id: String,
    pub label: String,
    pub summary: Option<String>,
    pub members: Vec<String>,
    pub cohesion: f64,
    pub generation: i64,
    pub computed_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileFact {
    pub text: String,
    pub source_ref: Option<String>,
    pub confidence: f64,
    pub observed_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileKind {
    User,
    Agent,
    Bot,
    Project,
    Tool,
    Organization,
    Workspace,
}

impl ProfileKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ProfileKind::User => "user",
            ProfileKind::Agent => "agent",
            ProfileKind::Bot => "bot",
            ProfileKind::Project => "project",
            ProfileKind::Tool => "tool",
            ProfileKind::Organization => "organization",
            ProfileKind::Workspace => "workspace",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "user" => ProfileKind::User,
            "agent" => ProfileKind::Agent,
            "bot" => ProfileKind::Bot,
            "project" => ProfileKind::Project,
            "tool" => ProfileKind::Tool,
            "organization" => ProfileKind::Organization,
            "workspace" => ProfileKind::Workspace,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileRecord {
    pub record_id: String,
    pub subject: String,
    pub kind: ProfileKind,
    pub display_name: Option<String>,
    pub summary: String,
    pub facts: Vec<ProfileFact>,
    pub version: i64,
    pub source_refs: Vec<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlackboardKind {
    Note,
    Claim,
    Answer,
    Artifact,
    Task,
    Signal,
}

impl BlackboardKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            BlackboardKind::Note => "note",
            BlackboardKind::Claim => "claim",
            BlackboardKind::Answer => "answer",
            BlackboardKind::Artifact => "artifact",
            BlackboardKind::Task => "task",
            BlackboardKind::Signal => "signal",
        }
    }
}

#[derive(Debug, Clone)]
pub struct BlackboardWriteInput<'a> {
    pub swarm_id: &'a str,
    pub topic: &'a str,
    pub key: &'a str,
    pub content: &'a str,
    pub content_kind: BlackboardKind,
    pub written_by: &'a str,
    pub visibility: &'a str,
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlackboardRecord {
    pub record_id: String,
    pub swarm_id: String,
    pub topic: String,
    pub key: String,
    pub content: String,
    pub content_kind: BlackboardKind,
    pub written_by: String,
    pub revision: i64,
    pub supersedes: Option<String>,
    pub superseded_by: Option<String>,
    pub state: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Strategy {
    Lexical,
    Vector,
    Hybrid,
    Graph,
    Ppr,
}

impl Strategy {
    pub fn as_str(&self) -> &'static str {
        match self {
            Strategy::Lexical => "lexical",
            Strategy::Vector => "vector",
            Strategy::Hybrid => "hybrid",
            Strategy::Graph => "graph",
            Strategy::Ppr => "ppr",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "lexical" => Strategy::Lexical,
            "vector" => Strategy::Vector,
            "hybrid" => Strategy::Hybrid,
            "graph" => Strategy::Graph,
            "ppr" => Strategy::Ppr,
            _ => return None,
        })
    }

    pub const ALL: &'static [Strategy] = &[
        Strategy::Lexical,
        Strategy::Vector,
        Strategy::Hybrid,
        Strategy::Graph,
        Strategy::Ppr,
    ];
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct StrategyStats {
    pub strategy: Strategy,
    pub pulls: i64,
    pub reward_sum: f64,
    pub reward_sq: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AffectLabel {
    Neutral,
    Positive,
    Negative,
    Curious,
    Frustrated,
    Confident,
    Cautious,
}

impl AffectLabel {
    pub fn as_str(&self) -> &'static str {
        match self {
            AffectLabel::Neutral => "neutral",
            AffectLabel::Positive => "positive",
            AffectLabel::Negative => "negative",
            AffectLabel::Curious => "curious",
            AffectLabel::Frustrated => "frustrated",
            AffectLabel::Confident => "confident",
            AffectLabel::Cautious => "cautious",
        }
    }

    pub fn classify(valence: f64, arousal: f64) -> Self {
        match (valence, arousal) {
            (v, _) if v > 0.3 && arousal > 0.5 => AffectLabel::Confident,
            (v, _) if v > 0.15 => AffectLabel::Positive,
            (v, a) if v < -0.3 && a > 0.5 => AffectLabel::Frustrated,
            (v, _) if v < -0.15 => AffectLabel::Negative,
            (_, a) if a > 0.6 => AffectLabel::Curious,
            (v, a) if a < 0.2 && v < 0.0 => AffectLabel::Cautious,
            _ => AffectLabel::Neutral,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AffectState {
    pub valence: f64,
    pub arousal: f64,
    pub label: AffectLabel,
    pub mood_note: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnknownState {
    Open,
    Probing,
    Resolved,
    Abandoned,
}

impl UnknownState {
    pub fn as_str(&self) -> &'static str {
        match self {
            UnknownState::Open => "open",
            UnknownState::Probing => "probing",
            UnknownState::Resolved => "resolved",
            UnknownState::Abandoned => "abandoned",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnknownRecord {
    pub record_id: String,
    pub question: String,
    pub why: Option<String>,
    pub salience: f64,
    pub state: UnknownState,
    pub attempts: i64,
    pub answer: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CueKind {
    Keyword,
    Time,
    Context,
}

impl CueKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            CueKind::Keyword => "keyword",
            CueKind::Time => "time",
            CueKind::Context => "context",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CueHit {
    pub prospective_id: String,
    pub cue: String,
    pub cue_kind: CueKind,
    pub context_snippet: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct SensoryEntry {
    pub text: String,
    pub modality: String,
    pub received_at_ms: i64,
    pub attention: f32,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct WorkingEntry {
    pub key: String,
    pub text: String,
    pub token_estimate: i64,
    pub pinned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HandoffRecord {
    pub record_id: String,
    pub from_agent: String,
    pub to_agent: String,
    pub summary: String,
    pub payload: serde_json::Value,
    pub state: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MemoryHealthReport {
    pub total_items: i64,
    pub by_type: std::collections::BTreeMap<String, i64>,
    pub graph_nodes: i64,
    pub graph_edges: i64,
    pub invalidated_facts: i64,
    pub reflections: i64,
    pub unknowns_open: i64,
    pub communities: i64,
    pub avg_retention: f64,
    pub strategy_pulls: std::collections::BTreeMap<String, i64>,
    pub strategy_reward: std::collections::BTreeMap<String, f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillStatus {
    Candidate,
    Active,
    Retired,
}

impl SkillStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            SkillStatus::Candidate => "candidate",
            SkillStatus::Active => "active",
            SkillStatus::Retired => "retired",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "candidate" => SkillStatus::Candidate,
            "active" => SkillStatus::Active,
            "retired" => SkillStatus::Retired,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillRecord {
    pub record_id: String,
    pub name: String,
    pub name_normalized: String,
    pub description: String,
    pub steps: serde_json::Value,
    pub triggers: Vec<String>,
    pub status: SkillStatus,
    pub success_count: i64,
    pub failure_count: i64,
    pub version: i64,
    pub source_refs: Vec<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HierarchyNodeInput {
    pub level: i64,
    pub parent_id: Option<String>,
    pub content: String,
    pub covers_from: Option<String>,
    pub covers_to: Option<String>,
    pub source_ids: Vec<String>,
    pub token_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HierarchyNode {
    pub record_id: String,
    pub level: i64,
    pub parent_id: Option<String>,
    pub content: String,
    pub covers_from: Option<String>,
    pub covers_to: Option<String>,
    pub source_ids: Vec<String>,
    pub token_count: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentModel {
    pub subject_agent: String,
    pub observer_agent: String,
    pub trust: f64,
    pub skill_tags: Vec<String>,
    pub reliability_events: serde_json::Value,
    pub collaboration_count: i64,
    pub updated_at: String,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalibrationRecord {
    pub record_id: String,
    pub kind: String,
    pub statement: Option<String>,
    pub predicted_confidence: f64,
    pub outcome: Option<bool>,
    pub brier: Option<f64>,
}
