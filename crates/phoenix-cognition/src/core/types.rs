//! The shared records of the cognition superstructure.
//!
//! Every subsystem reads and writes these shapes; the SurrealDB tables behind them
//! are declared in `phoenix-storage-surrealdb::schema::COGNITION_SCHEMA`. Timestamps
//! cross the wire as SurrealDB `Datetime`s and are handled in Rust as RFC 3339
//! strings, matching the rest of Phoenix.

use serde::{Deserialize, Serialize};
use surrealdb::types::SurrealValue;

/// The error type of the cognition layer.
#[derive(Debug, thiserror::Error)]
pub enum CognitionError {
    /// The store refused or failed a statement.
    #[error("cognition storage error: {0}")]
    Storage(String),
    /// A record was malformed for the operation asked of it.
    #[error("cognition record error: {0}")]
    Record(String),
    /// An optional LLM call failed; callers fall back to heuristics.
    #[error("cognition llm error: {0}")]
    Llm(String),
    /// A configured query embedder failed; callers must not treat this as a valid zero-similarity result.
    #[error("cognition embedding error: {0}")]
    Embedding(String),
}

/// The result alias of the cognition layer.
pub type CognitionResult<T> = Result<T, CognitionError>;

/// Who owns a memory and at what scope it lives.
///
/// Cognition records are owner-scoped the same way every other Phoenix record is:
/// the owner comes from the authenticated runtime boundary, never from a client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerScope {
    /// The authenticated owner.
    pub owner_id: String,
    /// The scope: `global`, `workspace`, `agent`, `swarm`, `project`, …
    pub scope: String,
}

impl OwnerScope {
    /// A global-scope owner.
    pub fn global(owner_id: impl Into<String>) -> Self {
        Self {
            owner_id: owner_id.into(),
            scope: "global".into(),
        }
    }

    /// A workspace-scope owner.
    pub fn workspace(owner_id: impl Into<String>, workspace: impl Into<String>) -> Self {
        Self {
            owner_id: owner_id.into(),
            scope: workspace.into(),
        }
    }
}

// ---------------------------------------------------------------------------
// The bi-temporal entity knowledge graph (Zep/Graphiti style)
// ---------------------------------------------------------------------------

/// The kind of a fact edge in the knowledge graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactKind {
    /// An untyped association.
    Related,
    /// A causal edge: the source caused the target.
    Causes,
    /// Mereology: the source is part of the target.
    PartOf,
    /// A stated or learned preference.
    Prefers,
    /// Possession or ownership.
    Owns,
    /// Spatial containment.
    LocatedIn,
    /// Ongoing work.
    WorksOn,
    /// Temporal ordering: the source happened before the target.
    Precedes,
    /// A contradiction between two facts.
    Contradicts,
    /// Corroboration between two facts.
    Supports,
}

impl FactKind {
    /// The wire name, matching the schema's ASSERT list.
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

    /// Parse the wire name.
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

    /// Every kind, in declaration order.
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

/// The type of an entity node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityType {
    /// A human user.
    User,
    /// An agent.
    Agent,
    /// A configured bot.
    Bot,
    /// A project.
    Project,
    /// A tool.
    Tool,
    /// A file or path.
    File,
    /// A concept.
    Concept,
    /// An organization.
    Organization,
    /// A location.
    Location,
    /// An event.
    Event,
    /// Anything else.
    Other,
}

impl EntityType {
    /// The wire name, matching the schema's ASSERT list.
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

    /// Parse the wire name.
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

/// One entity node, as stored.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntityRecord {
    /// Phoenix's own id for the entity (a UUID).
    pub record_id: String,
    /// The entity's display name.
    pub name: String,
    /// The normalized name the uniqueness index keys on.
    pub name_normalized: String,
    /// The entity type.
    pub entity_type: EntityType,
    /// A one-line summary, distilled by dreaming.
    pub summary: Option<String>,
    /// Alternate names.
    pub aliases: Vec<String>,
    /// How many times the entity has been observed.
    pub observation_count: i64,
    /// How salient the entity is, in `[0, 1]`.
    pub salience: f64,
    /// When the entity was first observed.
    pub first_seen_at: String,
    /// When the entity was last observed.
    pub last_seen_at: String,
}

/// Input for asserting a fact edge.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FactInput {
    /// The source entity's normalized name; created if absent.
    pub from_name: String,
    /// The target entity's normalized name; created if absent.
    pub to_name: String,
    /// The edge kind.
    pub kind: FactKind,
    /// The fact in one sentence.
    pub fact_text: String,
    /// Confidence in `[0, 1]`.
    pub confidence: f64,
    /// Event time: when the fact became true (RFC 3339). `None` means now.
    pub t_valid: Option<String>,
    /// Where the fact came from (episode ids, message ids, …).
    pub source_refs: Vec<String>,
}

/// One fact edge, as stored.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FactRecord {
    /// Phoenix's own id for the fact (a UUID).
    pub fact_id: String,
    /// The source entity's record id.
    pub from_entity: String,
    /// The target entity's record id.
    pub to_entity: String,
    /// The edge kind.
    pub kind: FactKind,
    /// The fact in one sentence.
    pub fact_text: String,
    /// Confidence in `[0, 1]`.
    pub confidence: f64,
    /// Event time: when the fact became true.
    pub t_valid: String,
    /// Event time: when the fact stopped being true. `None` means still true.
    pub t_invalid: Option<String>,
    /// Ingestion time: when the agent learned it.
    pub observed_at: String,
    /// The fact id that invalidated this one, if any.
    pub invalidated_by: Option<String>,
    /// Where the fact came from.
    pub source_refs: Vec<String>,
}

/// A node of the in-memory graph projection.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphNode {
    /// The entity record id.
    pub id: String,
    /// The normalized name.
    pub name_normalized: String,
    /// Salience, used as the PPR seed weight.
    pub salience: f64,
}

/// An edge of the in-memory graph projection.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphEdge {
    /// The source entity record id.
    pub from: String,
    /// The target entity record id.
    pub to: String,
    /// The edge kind.
    pub kind: FactKind,
    /// Traversal weight (confidence × weight).
    pub weight: f64,
    /// The fact id this projection came from.
    pub fact_id: String,
}

/// The in-memory projection PPR and community detection run over: only currently
/// valid facts (`t_invalid IS NONE`), restricted to one owner and scope.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GraphSnapshot {
    /// The nodes.
    pub nodes: Vec<GraphNode>,
    /// The edges.
    pub edges: Vec<GraphEdge>,
}

// ---------------------------------------------------------------------------
// The memory stream (Generative Agents) and the reflection tree
// ---------------------------------------------------------------------------

/// One scored memory of the memory-stream reranker.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScoredMemory {
    /// The memory_item record id.
    pub record_id: String,
    /// The record's text.
    pub content: String,
    /// The record's summary, if any.
    pub summary: Option<String>,
    /// The fine-grained memory type.
    pub memory_type: String,
    /// The stored importance in `[0, 1]`.
    pub importance: f64,
    /// The stored salience in `[0, 1]`.
    pub salience: f64,
    /// The query's cosine similarity to the record, if a vector was available.
    pub relevance: f64,
    /// The recency factor `0.5^(age_days / half_life)` in `[0, 1]`.
    pub recency: f64,
    /// The composite score `w_r·recency + w_i·importance + w_v·relevance`.
    pub score: f64,
}

/// The kind of a reflection node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReflectionKind {
    /// A reflection: an abstraction over lower nodes and episodes.
    Reflection,
    /// A generalization learned across many episodes.
    Generalization,
    /// A sudden connection the agent noticed.
    Insight,
    /// A seed for a new goal, grown from a reflection.
    GoalSeed,
}

impl ReflectionKind {
    /// The wire name, matching the schema's ASSERT list.
    pub fn as_str(&self) -> &'static str {
        match self {
            ReflectionKind::Reflection => "reflection",
            ReflectionKind::Generalization => "generalization",
            ReflectionKind::Insight => "insight",
            ReflectionKind::GoalSeed => "goal_seed",
        }
    }
}

/// Input for growing the reflection tree.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReflectionInput {
    /// Which tree the node belongs to (usually `main`).
    pub tree_id: String,
    /// The parent reflection's record id, if any.
    pub parent_id: Option<String>,
    /// The depth in the tree.
    pub depth: i64,
    /// The question the reflection answers, if any.
    pub question: Option<String>,
    /// The reflection statement.
    pub statement: String,
    /// The memory/episode ids the reflection was derived from.
    pub evidence_ids: Vec<String>,
    /// Importance in `[0, 1]`.
    pub importance: f64,
    /// The kind of node.
    pub kind: ReflectionKind,
}

/// One node of the reflection tree, as stored.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReflectionRecord {
    /// Phoenix's own id (a UUID).
    pub record_id: String,
    /// Which tree the node belongs to.
    pub tree_id: String,
    /// The parent reflection's record id, if any.
    pub parent_id: Option<String>,
    /// The depth in the tree.
    pub depth: i64,
    /// The question the reflection answers, if any.
    pub question: Option<String>,
    /// The reflection statement.
    pub statement: String,
    /// The memory/episode ids the reflection was derived from.
    pub evidence_ids: Vec<String>,
    /// Importance in `[0, 1]`.
    pub importance: f64,
    /// The kind of node.
    pub kind: ReflectionKind,
    /// When the node was written.
    pub created_at: String,
}

// ---------------------------------------------------------------------------
// Communities, profiles, the blackboard
// ---------------------------------------------------------------------------

/// One community over the fact graph, as stored.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommunityRecord {
    /// Phoenix's own id (a UUID).
    pub record_id: String,
    /// The community label (usually its most salient member's name).
    pub label: String,
    /// A summary, distilled by dreaming.
    pub summary: Option<String>,
    /// The member entity record ids.
    pub members: Vec<String>,
    /// Internal edge density in `[0, 1]`.
    pub cohesion: f64,
    /// Which detection run produced this community.
    pub generation: i64,
    /// When the run completed.
    pub computed_at: String,
}

/// One fact inside a profile.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileFact {
    /// The fact in one sentence.
    pub text: String,
    /// Where it came from.
    pub source_ref: Option<String>,
    /// Confidence in `[0, 1]`.
    pub confidence: f64,
    /// When it was observed.
    pub observed_at: String,
}

/// The kind of a profile subject.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileKind {
    /// A human user.
    User,
    /// An agent.
    Agent,
    /// A configured bot.
    Bot,
    /// A project.
    Project,
    /// A tool.
    Tool,
    /// An organization.
    Organization,
    /// A workspace.
    Workspace,
}

impl ProfileKind {
    /// The wire name, matching the schema's ASSERT list.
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

    /// Parse the wire name.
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

/// One distilled entity/user/bot/project profile.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileRecord {
    /// Phoenix's own id (a UUID).
    pub record_id: String,
    /// The subject: an entity name, a user id, a bot id, …
    pub subject: String,
    /// The kind of subject.
    pub kind: ProfileKind,
    /// A display name, if different from the subject key.
    pub display_name: Option<String>,
    /// The standing summary.
    pub summary: String,
    /// The individual facts.
    pub facts: Vec<ProfileFact>,
    /// Bumped on every distillation pass.
    pub version: i64,
    /// Where the facts came from.
    pub source_refs: Vec<String>,
    /// When the profile was last updated.
    pub updated_at: String,
}

/// The kind of a blackboard write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlackboardKind {
    /// A free note.
    Note,
    /// A claim another agent should verify.
    Claim,
    /// An answer to a question on the board.
    Answer,
    /// A pointer to an artifact.
    Artifact,
    /// A task claim ("I am doing X").
    Task,
    /// A stigmergic signal (e.g. "this path failed").
    Signal,
}

impl BlackboardKind {
    /// The wire name, matching the schema's ASSERT list.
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

/// One blackboard entry, as stored.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlackboardRecord {
    /// Phoenix's own id (a UUID).
    pub record_id: String,
    /// The swarm the board belongs to.
    pub swarm_id: String,
    /// The topic within the board.
    pub topic: String,
    /// A stable key, for keyed updates and claims.
    pub key: String,
    /// The content.
    pub content: String,
    /// The kind of write.
    pub content_kind: BlackboardKind,
    /// Which agent wrote it.
    pub written_by: String,
    /// Monotonic revision, per key.
    pub revision: i64,
    /// The entry this one supersedes.
    pub supersedes: Option<String>,
    /// The entry that superseded this one.
    pub superseded_by: Option<String>,
    /// The lifecycle state.
    pub state: String,
    /// When it was written.
    pub created_at: String,
    /// When it was last touched.
    pub updated_at: String,
}

// ---------------------------------------------------------------------------
// The retrieval bandit and recall feedback
// ---------------------------------------------------------------------------

/// A retrieval strategy, one arm of the bandit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Strategy {
    /// BM25 full-text only.
    Lexical,
    /// HNSW KNN only.
    Vector,
    /// BM25 + HNSW fused with RRF (the current default).
    Hybrid,
    /// One-hop graph expansion around seed entities.
    Graph,
    /// HippoRAG-style personalized PageRank expansion.
    Ppr,
}

impl Strategy {
    /// The wire name, matching the schema's ASSERT list.
    pub fn as_str(&self) -> &'static str {
        match self {
            Strategy::Lexical => "lexical",
            Strategy::Vector => "vector",
            Strategy::Hybrid => "hybrid",
            Strategy::Graph => "graph",
            Strategy::Ppr => "ppr",
        }
    }

    /// Parse the wire name.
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

    /// Every arm, in exploration order.
    pub const ALL: &'static [Strategy] = &[
        Strategy::Lexical,
        Strategy::Vector,
        Strategy::Hybrid,
        Strategy::Graph,
        Strategy::Ppr,
    ];
}

/// The running statistics for one strategy arm.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct StrategyStats {
    /// The arm.
    pub strategy: Strategy,
    /// How many times the arm was pulled.
    pub pulls: i64,
    /// The sum of rewards.
    pub reward_sum: f64,
    /// The sum of squared rewards (for Thompson sampling later).
    pub reward_sq: f64,
}

// ---------------------------------------------------------------------------
// Affect, metamemory, prospective cues
// ---------------------------------------------------------------------------

/// The label of an affect state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AffectLabel {
    /// The default.
    Neutral,
    /// Things are going well.
    Positive,
    /// Things are going badly.
    Negative,
    /// Novelty detected.
    Curious,
    /// Repeated failures.
    Frustrated,
    /// Recent successes.
    Confident,
    /// Uncertainty or risk detected.
    Cautious,
}

impl AffectLabel {
    /// The wire name, matching the schema's ASSERT list.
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

    /// Classify a (valence, arousal) pair into a label.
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

/// One agent's current mood, as stored.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AffectState {
    /// Valence in `[-1, 1]`: negative to positive.
    pub valence: f64,
    /// Arousal in `[0, 1]`: calm to agitated.
    pub arousal: f64,
    /// The classified label.
    pub label: AffectLabel,
    /// A short note on why the mood is what it is.
    pub mood_note: Option<String>,
    /// When the state was last updated.
    pub updated_at: String,
}

/// The lifecycle state of a known unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnknownState {
    /// The agent knows it does not know.
    Open,
    /// The agent is actively looking.
    Probing,
    /// An answer was found.
    Resolved,
    /// The agent gave up.
    Abandoned,
}

impl UnknownState {
    /// The wire name, matching the schema's ASSERT list.
    pub fn as_str(&self) -> &'static str {
        match self {
            UnknownState::Open => "open",
            UnknownState::Probing => "probing",
            UnknownState::Resolved => "resolved",
            UnknownState::Abandoned => "abandoned",
        }
    }
}

/// One known unknown, as stored.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnknownRecord {
    /// Phoenix's own id (a UUID).
    pub record_id: String,
    /// The question the agent cannot answer yet.
    pub question: String,
    /// Why it matters.
    pub why: Option<String>,
    /// Salience in `[0, 1]`.
    pub salience: f64,
    /// The lifecycle state.
    pub state: UnknownState,
    /// How many times the agent has probed it.
    pub attempts: i64,
    /// The answer, once found.
    pub answer: Option<String>,
}

/// The kind of a prospective cue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CueKind {
    /// A keyword appeared in the turn's content.
    Keyword,
    /// The time trigger is due.
    Time,
    /// A context threshold matched.
    Context,
}

impl CueKind {
    /// The wire name, matching the schema's ASSERT list.
    pub fn as_str(&self) -> &'static str {
        match self {
            CueKind::Keyword => "keyword",
            CueKind::Time => "time",
            CueKind::Context => "context",
        }
    }
}

/// A fired prospective-memory cue.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CueHit {
    /// The memory_prospective record the cue came from.
    pub prospective_id: String,
    /// The matched cue text.
    pub cue: String,
    /// The cue kind.
    pub cue_kind: CueKind,
    /// The snippet of turn content that matched, for the audit log.
    pub context_snippet: Option<String>,
}

// ---------------------------------------------------------------------------
// Sensory buffer, working set, handoffs
// ---------------------------------------------------------------------------

/// One entry of the sensory (echoic) ring buffer.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct SensoryEntry {
    /// The raw text.
    pub text: String,
    /// The modality: `text`, `tool_output`, `voice`, `system`.
    pub modality: String,
    /// When it arrived, in milliseconds since the Unix epoch.
    pub received_at_ms: i64,
    /// The attention gate's score in `[0, 1]`.
    pub attention: f32,
    /// Where it came from.
    pub source: String,
}

/// One entry of a working-memory page.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct WorkingEntry {
    /// A stable key inside the page.
    pub key: String,
    /// The content.
    pub text: String,
    /// A rough token estimate, for the budget.
    pub token_estimate: i64,
    /// Pinned entries are never spilled.
    pub pinned: bool,
}

/// One memory snapshot handed from one agent to another.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HandoffRecord {
    /// Phoenix's own id (a UUID).
    pub record_id: String,
    /// The handing agent.
    pub from_agent: String,
    /// The receiving agent.
    pub to_agent: String,
    /// A one-line summary of what is being handed over.
    pub summary: String,
    /// The payload: memory blocks, working-set entries, entity notes, …
    pub payload: serde_json::Value,
    /// The lifecycle state.
    pub state: String,
    /// When it was created.
    pub created_at: String,
}

// ---------------------------------------------------------------------------
// Metamemory: the health report
// ---------------------------------------------------------------------------

/// The memory system's self-report, computed by `metamemory`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MemoryHealthReport {
    /// Total live memory items.
    pub total_items: i64,
    /// Items per memory type.
    pub by_type: std::collections::BTreeMap<String, i64>,
    /// Entities and valid facts in the knowledge graph.
    pub graph_nodes: i64,
    pub graph_edges: i64,
    /// How many facts were invalidated (history size).
    pub invalidated_facts: i64,
    /// Reflection nodes at each depth.
    pub reflections: i64,
    /// Open known unknowns.
    pub unknowns_open: i64,
    /// Communities from the last detection run.
    pub communities: i64,
    /// Average Ebbinghaus retention over sampled items, in `[0, 1]`.
    pub avg_retention: f64,
    /// Bandit pulls per strategy.
    pub strategy_pulls: std::collections::BTreeMap<String, i64>,
    /// Mean reward per strategy.
    pub strategy_reward: std::collections::BTreeMap<String, f64>,
}

// ---------------------------------------------------------------------------
// Phase 2: the skill library, the hierarchy, agent models, calibration
// ---------------------------------------------------------------------------

/// The lifecycle state of a procedural skill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillStatus {
    /// Observed once; needs more successes to be trusted.
    Candidate,
    /// Promoted; offered to retrieval.
    Active,
    /// Retired after repeated failures; kept for history, never offered.
    Retired,
}

impl SkillStatus {
    /// The wire name, matching the schema's ASSERT list.
    pub fn as_str(&self) -> &'static str {
        match self {
            SkillStatus::Candidate => "candidate",
            SkillStatus::Active => "active",
            SkillStatus::Retired => "retired",
        }
    }

    /// Parse the wire name.
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "candidate" => SkillStatus::Candidate,
            "active" => SkillStatus::Active,
            "retired" => SkillStatus::Retired,
            _ => return None,
        })
    }
}

/// One procedural skill in the library, as stored.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillRecord {
    /// Phoenix's own id (a UUID).
    pub record_id: String,
    /// The skill's name.
    pub name: String,
    /// The normalized name the uniqueness index keys on.
    pub name_normalized: String,
    /// What the skill does, one paragraph.
    pub description: String,
    /// The parameterized steps (JSON array of step objects).
    pub steps: serde_json::Value,
    /// Cues that suggest this skill applies.
    pub triggers: Vec<String>,
    /// The lifecycle state.
    pub status: SkillStatus,
    /// Consecutive successes (reset by a failure).
    pub success_count: i64,
    /// Consecutive failures (reset by a success).
    pub failure_count: i64,
    /// Bumped on every step edit.
    pub version: i64,
    /// Where the skill was learned from.
    pub source_refs: Vec<String>,
    /// When it was last touched.
    pub updated_at: String,
}

/// One node of the multi-resolution summary tree.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HierarchyNode {
    /// Phoenix's own id (a UUID).
    pub record_id: String,
    /// 0 = episode link, 1 = window rollup, 2 = thread, 3 = lifetime.
    pub level: i64,
    /// The parent node's id, if any.
    pub parent_id: Option<String>,
    /// The summary text.
    pub content: String,
    /// What the node covers, RFC 3339.
    pub covers_from: Option<String>,
    pub covers_to: Option<String>,
    /// The ids of the children/sources rolled up.
    pub source_ids: Vec<String>,
    /// A rough token count, for the budget.
    pub token_count: i64,
    /// When the node was written.
    pub created_at: String,
}

/// One agent's model of another, as stored.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentModel {
    /// The agent being modeled.
    pub subject_agent: String,
    /// The agent holding the model.
    pub observer_agent: String,
    /// Trust in `[0, 1]`, an EMA over interaction outcomes.
    pub trust: f64,
    /// What the subject is good at, as observed.
    pub skill_tags: Vec<String>,
    /// The reliability ledger (JSON array of `{ok, at, note}`).
    pub reliability_events: serde_json::Value,
    /// How many interactions the model covers.
    pub collaboration_count: i64,
    /// When the model was last updated.
    pub updated_at: String,
    /// Free notes.
    pub notes: Option<String>,
}

/// One calibration row: a predicted confidence and, later, its outcome.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalibrationRecord {
    /// Phoenix's own id (a UUID).
    pub record_id: String,
    /// `recall` (was this retrieved memory useful?) or `claim` (was this claim true?).
    pub kind: String,
    /// What was predicted, when known.
    pub statement: Option<String>,
    /// The predicted confidence in `[0, 1]`.
    pub predicted_confidence: f64,
    /// The outcome, when observed.
    pub outcome: Option<bool>,
    /// The Brier score once the outcome exists.
    pub brier: Option<f64>,
}
