//! Per-type retrieval presets and the recall adapter (plan
//! `docs/MEMORY_TYPES_IMPLEMENTATION_PLAN.md` §per-type read paths + Wave 5 #4).
//!
//! The substrate (`phoenix-storage-surrealdb`) is the only owner of durable memory
//! rows; every read path in this module is a *preset over one hybrid recall*, never
//! a second retrieval system. The design rule is the plan's: "existing plugins become
//! strategies — weight presets, writers, and jobs over the substrate."
//!
//! # The documented substrate contract this module pins to
//!
//! The hybrid-recall substrate (the engine-side `recall_hybrid`) exposes:
//!
//! ```text
//! RecallQuery    { owner, workspace, project, query_text, query_vector: Vec<f32>,
//!                  limit, weights: RecallWeights, graph_depth, include_uncertain: bool }
//! RecallWeights  { vector: f32, text: f32, graph: f32 }   // defaults 0.6 / 0.3 / 0.1
//! RecallHit      { record_id, text, score: f32, pillar, category,
//!                  source: Option<String>, at: Option<String>, graph_context: Vec<String> }
//! ```
//!
//! The older generic recall types remain for compatibility callers. The canonical
//! SurrealDB path now sends category, about, validity-window, uncertainty and
//! confidence constraints into `memory_substrate::recall_hybrid`; adapter-side
//! filtering remains only for backends that do not expose that capability.
//!
//! # What the presets may express
//!
//! The per-type read paths use **documented query fields** ([`RecallQuery::category`], [`RecallQuery::about`],
//! [`RecallQuery::valid_from`]/[`RecallQuery::valid_until`], [`RecallQuery::order`])
//! The SurrealDB backend applies category/subject/time filters before candidate
//! generation; the adapter retains a compatibility filter/order for legacy backends.

use serde::{Deserialize, Serialize};

use crate::storage_backend::memory_substrate::{
    RecallQuery as SubstrateRecallQuery, RecallWeights as SubstrateRecallWeights,
};
use crate::storage_backend::{HybridRecallHit, HybridRecallQuery, MemoryRepository};

use crate::service::{Embedder, MemoryService, SearchHit};
use crate::types::MemoryType;

// ---------------------------------------------------------------------------
// The documented contract (thin local projection; see the module docs)
// ---------------------------------------------------------------------------

/// How much each recall signal contributes. Documented defaults: vector `0.6`,
/// text `0.3`, graph `0.1`; the substrate normalizes before blending, so only the
/// ratios matter.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RecallWeights {
    /// Weight of the embedding-similarity signal.
    pub vector: f32,
    /// Weight of the full-text (BM25) signal.
    pub text: f32,
    /// Weight of the graph-connectivity signal.
    pub graph: f32,
}

impl Default for RecallWeights {
    fn default() -> Self {
        RecallWeights {
            vector: 0.6,
            text: 0.3,
            graph: 0.1,
        }
    }
}

impl RecallWeights {
    /// The all-text preset: no similarity, no graph.
    pub const TEXT_ONLY: RecallWeights = RecallWeights {
        vector: 0.0,
        text: 1.0,
        graph: 0.0,
    };

    /// The graph-first preset the [`MemoryStrategy::Graph`] preset uses.
    pub const GRAPH_FIRST: RecallWeights = RecallWeights {
        vector: 0.2,
        text: 0.2,
        graph: 0.6,
    };

    /// The problem-KNN preset the [`MemoryStrategy::Case`] preset uses.
    pub const VECTOR_ONLY: RecallWeights = RecallWeights {
        vector: 1.0,
        text: 0.0,
        graph: 0.0,
    };
}

/// The order a preset wants its hits in.
///
/// The substrate's blended score is the default ([`RecallOrder::Relevance`]); the
/// other orders are the per-type read paths' explicit orderings (W1.1 recency,
/// W2.3 salience, W1.4 success ratio, W3.4 coverage). The adapter applies them
/// over the signals it has; the substrate applies them natively once its query
/// grows an order field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RecallOrder {
    /// By the hybrid blend's score, best first (the substrate's own order).
    #[default]
    Relevance,
    /// By when the record landed, newest first (working, episodic).
    Recency,
    /// By how much the record deserves attention (affective).
    Salience,
    /// By the procedure's success ratio (procedural).
    SuccessRatio,
    /// By the end of the range a summary covers, newest first (summaries).
    Coverage,
}

/// One hybrid recall request — the documented substrate contract plus the
/// documented per-type extension fields (see the module docs).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecallQuery {
    /// The owner whose records may be returned. Always applied.
    #[serde(default)]
    pub owner: String,
    /// The workspace whose records may be returned. Empty means unfiltered.
    #[serde(default)]
    pub workspace: String,
    /// The project whose records may be returned. Empty means unfiltered. The
    /// project axis is substrate-side tenancy; the local adapter keeps the
    /// handle's owner scope until the substrate stamps projects.
    #[serde(default)]
    pub project: String,
    /// The text the full-text half searches for. Blank disables that half.
    #[serde(default)]
    pub query_text: String,
    /// The embedding the similarity half searches with. Empty disables that half.
    #[serde(default)]
    pub query_vector: Vec<f32>,
    /// How many hits to return.
    #[serde(default = "default_recall_limit")]
    pub limit: usize,
    /// How much each signal counts.
    #[serde(default)]
    pub weights: RecallWeights,
    /// How many graph hops the context walks (1..=3).
    #[serde(default = "default_graph_depth")]
    pub graph_depth: u8,
    /// Whether records the reconciler marked uncertain may be returned.
    #[serde(default)]
    pub include_uncertain: bool,

    // ---- documented per-type axes (see module docs) ----
    /// The canonical category the read path scopes to (`context`, `episodic`,
    /// `knowledge`, `procedural`, `instructions`, `case`, `summary`, …).
    #[serde(default)]
    pub category: Option<String>,
    /// The subject key the read path scopes to (`about = 'alice'`, the summary
    /// level, the semantic about-key).
    #[serde(default)]
    pub about: Option<String>,
    /// The earliest instant a hit may carry (the episodic time window).
    #[serde(default)]
    pub valid_from: Option<String>,
    /// The latest instant a hit may carry (the episodic/prospective window).
    #[serde(default)]
    pub valid_until: Option<String>,
    /// The order the read path wants its hits in.
    #[serde(default)]
    pub order: RecallOrder,
}

fn default_recall_limit() -> usize {
    10
}

fn default_graph_depth() -> u8 {
    1
}

impl RecallQuery {
    /// A recall with the documented defaults: hybrid weights, limit 10, graph
    /// depth 1, uncertain records excluded.
    pub fn new(owner: &str, query_text: &str) -> Self {
        RecallQuery {
            owner: owner.to_string(),
            workspace: String::new(),
            project: String::new(),
            query_text: query_text.to_string(),
            query_vector: Vec::new(),
            limit: default_recall_limit(),
            weights: RecallWeights::default(),
            graph_depth: default_graph_depth(),
            include_uncertain: false,
            category: None,
            about: None,
            valid_from: None,
            valid_until: None,
            order: RecallOrder::Relevance,
        }
    }
}

/// One recalled record, best first in the caller's result vector — the documented
/// substrate hit shape.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecallHit {
    /// Phoenix's own identifier for the memory record.
    pub record_id: String,
    /// The record's text.
    pub text: String,
    /// The blended score in `[0, 1]`. Higher is better.
    pub score: f32,
    /// The trust stream the record belongs to (`authoritative`, `experiential`,
    /// `elaboration`, `reflection`, `consolidation`).
    pub pillar: String,
    /// The record's canonical category (`context`, `episodic`, `knowledge`, …).
    pub category: String,
    /// Where the record came from (its `source_kind`).
    pub source: Option<String>,
    /// When the record landed.
    pub at: Option<String>,
    /// The neighbouring record ids reached through the graph, `graph_depth` hops.
    pub graph_context: Vec<String>,
}

/// The sort signals the adapter computes for one hit while applying an order.
///
/// A plain tuple rather than extra fields on [`RecallHit`] — the documented hit
/// contract stays untouched and the ordering stays testable.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SortKey {
    /// When the record landed (RFC 3339; string order sorts instants).
    pub at: Option<String>,
    /// How much the record deserves attention.
    pub salience: f32,
    /// `success / (success + failure)` for a procedure; `0.0` elsewhere.
    pub success_ratio: f32,
    /// The blended relevance score.
    pub score: f32,
    /// The end of the range a summary covers (RFC 3339).
    pub covers_to: Option<String>,
}

/// Compare two sort signals under one order. Pure and total: ties always fall
/// back to the relevance score, so the same input yields the same order.
pub fn compare_by(order: RecallOrder, a: &SortKey, b: &SortKey) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let primary = match order {
        RecallOrder::Relevance => Ordering::Equal,
        RecallOrder::Recency => b.at.cmp(&a.at),
        RecallOrder::Salience => b
            .salience
            .partial_cmp(&a.salience)
            .unwrap_or(Ordering::Equal),
        RecallOrder::SuccessRatio => b
            .success_ratio
            .partial_cmp(&a.success_ratio)
            .unwrap_or(Ordering::Equal),
        RecallOrder::Coverage => b.covers_to.cmp(&a.covers_to),
    };
    primary.then_with(|| b.score.partial_cmp(&a.score).unwrap_or(Ordering::Equal))
}

/// Sort `(item, key)` pairs under one order, best first. Pure.
pub fn order_hits<T, F>(order: RecallOrder, items: &mut [(T, SortKey)], mut key: F)
where
    F: FnMut(&(T, SortKey)) -> SortKey,
{
    items.sort_by(|a, b| compare_by(order, &key(a), &key(b)));
}

/// `true` when an instant falls inside a window; a missing bound is unbounded and
/// an unparseable instant is kept (permissive: a recall must not silently drop
/// records because one timestamp is malformed).
pub fn within_window(
    at: &Option<String>,
    valid_from: &Option<String>,
    valid_until: &Option<String>,
) -> bool {
    let Some(at) = at else {
        return true;
    };
    let at = match chrono::DateTime::parse_from_rfc3339(at) {
        Ok(at) => at,
        Err(_) => return true,
    };
    let from_ok = valid_from
        .as_deref()
        .and_then(|from| chrono::DateTime::parse_from_rfc3339(from).ok())
        .map(|from| at >= from)
        .unwrap_or(true);
    let until_ok = valid_until
        .as_deref()
        .and_then(|until| chrono::DateTime::parse_from_rfc3339(until).ok())
        .map(|until| at <= until)
        .unwrap_or(true);
    from_ok && until_ok
}

// ---------------------------------------------------------------------------
// The pillar / category projections
// ---------------------------------------------------------------------------

/// The trust stream a record belongs to. Mirrors the substrate's five pillars.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pillar {
    Authoritative,
    Experiential,
    Elaboration,
    Reflection,
    Consolidation,
}

impl Pillar {
    pub fn as_str(&self) -> &'static str {
        match self {
            Pillar::Authoritative => "authoritative",
            Pillar::Experiential => "experiential",
            Pillar::Elaboration => "elaboration",
            Pillar::Reflection => "reflection",
            Pillar::Consolidation => "consolidation",
        }
    }

    /// Parse a pillar string; unknown values fall back to `experiential` (the
    /// pillar an agent's own conversation-produced records belong to).
    pub fn parse(value: &str) -> Pillar {
        match value {
            "authoritative" => Pillar::Authoritative,
            "elaboration" => Pillar::Elaboration,
            "reflection" => Pillar::Reflection,
            "consolidation" => Pillar::Consolidation,
            _ => Pillar::Experiential,
        }
    }
}

/// Project a record's `source_kind` onto its pillar (pure).
///
/// Uploaded documents are asserted ground truth (`authoritative`); the substrate
/// writers stamp `elaboration`/`reflection`/`consolidation` on the lifecycle jobs'
/// outputs; everything an agent or a person said stays `experiential`.
pub fn pillar_of(source_kind: &str) -> Pillar {
    match source_kind {
        "upload" | "document" | "authoritative" => Pillar::Authoritative,
        "elaboration" | "elaborator" => Pillar::Elaboration,
        "reflection" | "reflector" | "reflect" => Pillar::Reflection,
        "consolidation" | "consolidator" | "background_review" => Pillar::Consolidation,
        _ => Pillar::Experiential,
    }
}

/// Project a record's memory type onto the plan's canonical category string (pure).
///
/// The plan's read paths name categories the record store keys on: `context`
/// (W1.1), `episodic` (W1.2), `knowledge` (W1.3), `procedural` (W1.4),
/// `instructions` (W2.1), `summary` (W3.4), `case` (W3.5). The local taxonomy's
/// fine-grained types map onto them as shown.
pub fn category_of(memory_type: MemoryType) -> &'static str {
    match memory_type {
        MemoryType::Working | MemoryType::ShortTerm | MemoryType::Sensory => "context",
        MemoryType::Episodic
        | MemoryType::Conversational
        | MemoryType::Event
        | MemoryType::Temporal => "episodic",
        MemoryType::Summary => "summary",
        MemoryType::Procedural => "procedural",
        MemoryType::Prospective | MemoryType::Goal | MemoryType::Task => "instructions",
        MemoryType::Semantic
        | MemoryType::Declarative
        | MemoryType::Knowledge
        | MemoryType::Preference
        | MemoryType::Parametric
        | MemoryType::Note
        | MemoryType::LongTerm
        | MemoryType::Reflective
        | MemoryType::Project
        | MemoryType::Workspace
        | MemoryType::Agent
        | MemoryType::Shared => "knowledge",
    }
}

/// Parse a category (or memory-type) string onto the local record type a
/// `memory_remember` write uses. Accepts the plan's canonical category names and
/// every [`MemoryType`] wire name.
///
/// The substrate-only categories have documented local stand-ins until the
/// substrate grows them: `case` writes an `event` record (W3.5's outcome-bearing
/// row), `identity` a `parametric` profile record, `uncertainty` a `reflective`
/// record (the reconciler's explicit-not-blended row).
pub fn parse_category(value: &str) -> Option<MemoryType> {
    let lowered = value.trim().to_lowercase();
    match lowered.as_str() {
        "context" | "working" => Some(MemoryType::Working),
        "episodic" => Some(MemoryType::Episodic),
        "knowledge" | "semantic" => Some(MemoryType::Semantic),
        "procedural" => Some(MemoryType::Procedural),
        "instructions" | "prospective" => Some(MemoryType::Prospective),
        "summary" => Some(MemoryType::Summary),
        "case" => Some(MemoryType::Event),
        "identity" => Some(MemoryType::Parametric),
        "uncertainty" => Some(MemoryType::Reflective),
        other => MemoryType::parse(other),
    }
}

// ---------------------------------------------------------------------------
// The strategies
// ---------------------------------------------------------------------------

/// The per-type retrieval presets (plan §Wave-1/2/3 read paths).
///
/// Every preset is a **pure function** over a base query: it scopes the read
/// path, weights the signals, and states the order — it never invents an owner,
/// a scope, or a query text, and it never mutates its input. An axis a preset
/// does not apply is left exactly as the base carried it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryStrategy {
    /// W1.1 — the active context: `context` records by recency, no vector needed.
    Working,
    /// W1.2 — verbatim experience: `episodic` records inside a time window.
    Episodic,
    /// W1.3 — distilled facts: `knowledge` records, hybrid recall, about-keyed.
    Semantic,
    /// W1.4 — validated how-to: `procedural` records ordered by success ratio.
    Procedural,
    /// W2.1 — intentions: `instructions` records surfaced by their window, **not**
    /// by similarity.
    Prospective,
    /// W2.3 — importance weighting: salience-sorted.
    Affective,
    /// W2.4 — per-person models: `about = person` scoped recall.
    Social,
    /// W3.5 — "have I seen this before?": problem-embedding KNN.
    Case,
    /// W3.4 — hierarchical summaries: the level key + coverage ordering.
    Summary,
    /// W3.1 — entity graph: graph-first weights, deeper traversal.
    Graph,
}

impl MemoryStrategy {
    /// Every strategy, in plan order.
    pub const ALL: &'static [MemoryStrategy] = &[
        MemoryStrategy::Working,
        MemoryStrategy::Episodic,
        MemoryStrategy::Semantic,
        MemoryStrategy::Procedural,
        MemoryStrategy::Prospective,
        MemoryStrategy::Affective,
        MemoryStrategy::Social,
        MemoryStrategy::Case,
        MemoryStrategy::Summary,
        MemoryStrategy::Graph,
    ];

    /// The stable wire name (the strategy a trace or a panel row records).
    pub fn as_str(&self) -> &'static str {
        match self {
            MemoryStrategy::Working => "working",
            MemoryStrategy::Episodic => "episodic",
            MemoryStrategy::Semantic => "semantic",
            MemoryStrategy::Procedural => "procedural",
            MemoryStrategy::Prospective => "prospective",
            MemoryStrategy::Affective => "affective",
            MemoryStrategy::Social => "social",
            MemoryStrategy::Case => "case",
            MemoryStrategy::Summary => "summary",
            MemoryStrategy::Graph => "graph",
        }
    }

    /// Parse a strategy name; unknown values are rejected rather than coerced.
    pub fn parse(value: &str) -> Option<MemoryStrategy> {
        MemoryStrategy::ALL
            .iter()
            .copied()
            .find(|strategy| strategy.as_str() == value)
    }

    /// Shape `base` into this strategy's read path (pure; see the variant docs).
    pub fn preset(&self, base: &RecallQuery) -> RecallQuery {
        let mut query = base.clone();
        match self {
            // W1.1: hybrid preset {category: 'context', order: recency} — the
            // plan is explicit that the working read path needs no vector.
            MemoryStrategy::Working => {
                query.category = Some("context".into());
                query.query_vector.clear();
                query.weights = RecallWeights::TEXT_ONLY;
                query.order = RecallOrder::Recency;
            }
            // W1.2: episodic records inside the base's time window, newest first;
            // the text half leads because verbatim spans are searched, not matched.
            MemoryStrategy::Episodic => {
                query.category = Some("episodic".into());
                query.weights = RecallWeights {
                    vector: 0.2,
                    text: 0.7,
                    graph: 0.1,
                };
                query.order = RecallOrder::Recency;
            }
            // W1.3: knowledge records; the about-key (base.about) scopes the
            // reconciliation lookup; the documented hybrid weights stand.
            MemoryStrategy::Semantic => {
                query.category = Some("knowledge".into());
                query.weights = RecallWeights::default();
                query.order = RecallOrder::Relevance;
                query.include_uncertain = false;
            }
            // W1.4: procedures rank by their success ratio; the task description
            // still has to find them, so text leads and similarity supports.
            MemoryStrategy::Procedural => {
                query.category = Some("procedural".into());
                query.weights = RecallWeights {
                    vector: 0.4,
                    text: 0.5,
                    graph: 0.1,
                };
                query.order = RecallOrder::SuccessRatio;
            }
            // W2.1: prospective memory is surfaced by its window, **not** by
            // similarity — the vector half is off and the vector weight is zero.
            MemoryStrategy::Prospective => {
                query.category = Some("instructions".into());
                query.query_vector.clear();
                query.weights = RecallWeights::TEXT_ONLY;
                query.order = RecallOrder::Recency;
                query.include_uncertain = false;
            }
            // W2.3: the affect preset sorts by salience; the signals still blend
            // so that a recall stays a recall rather than becoming a full scan.
            MemoryStrategy::Affective => {
                query.weights = RecallWeights {
                    vector: 0.5,
                    text: 0.3,
                    graph: 0.2,
                };
                query.order = RecallOrder::Salience;
            }
            // W2.4: social recall is `about = person` scoped; graph edges help
            // because per-person facts hang off person/mention edges.
            MemoryStrategy::Social => {
                query.weights = RecallWeights {
                    vector: 0.4,
                    text: 0.3,
                    graph: 0.3,
                };
                query.order = RecallOrder::Relevance;
            }
            // W3.5: "have I seen this before?" is KNN on the problem embedding —
            // the vector half is the read path.
            MemoryStrategy::Case => {
                query.category = Some("case".into());
                query.weights = RecallWeights::VECTOR_ONLY;
                query.order = RecallOrder::Relevance;
            }
            // W3.4: summaries are found by the level key (base.about) and ordered
            // by what they cover.
            MemoryStrategy::Summary => {
                query.category = Some("summary".into());
                query.weights = RecallWeights {
                    vector: 0.3,
                    text: 0.5,
                    graph: 0.2,
                };
                query.order = RecallOrder::Coverage;
            }
            // W3.1: graph-first weights with the deepest traversal the substrate
            // allows; the "what relates to X" walk leads.
            MemoryStrategy::Graph => {
                query.weights = RecallWeights::GRAPH_FIRST;
                query.graph_depth = 3;
                query.order = RecallOrder::Relevance;
            }
        }
        query
    }

    /// Select the next strategy preset for `owner` using UCB1 over the durable
    /// `"_retrieval_bandit"` blackboard section, incrementing `pulls` immediately.
    pub async fn select_adaptive(
        substrate: &crate::storage_backend::memory_substrate::MemorySubstrate,
        owner: &str,
        exploration_c: f64,
    ) -> MemoryStrategy {
        let mut arms = load_adaptive_bandit(substrate, owner).await;
        let chosen = ucb1_strategy(&arms, exploration_c);
        if let Some(arm) = arms.iter_mut().find(|a| a.strategy == chosen.as_str()) {
            arm.pulls += 1;
        } else {
            arms.push(AdaptiveBanditArm {
                strategy: chosen.as_str().to_string(),
                pulls: 1,
                reward_sum: 0.0,
                reward_sq: 0.0,
            });
        }
        save_adaptive_bandit(substrate, owner, &arms).await;
        chosen
    }
}

/// Blackboard section reserved for adaptive UCB1 retrieval arm statistics.
pub const RETRIEVAL_BANDIT_SECTION: &str = "_retrieval_bandit";

/// Durable UCB1 statistics for one [`MemoryStrategy`] arm.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AdaptiveBanditArm {
    #[serde(default)]
    pub strategy: String,
    #[serde(default)]
    pub pulls: i64,
    #[serde(default)]
    pub reward_sum: f64,
    #[serde(default)]
    pub reward_sq: f64,
}

/// Pure UCB1 selection over [`MemoryStrategy::ALL`] arms.
///
/// Cold arms (`pulls <= 0` or missing) win in [`MemoryStrategy::ALL`] order;
/// warm arms maximize `mean_reward + c * sqrt(ln(total_pulls) / pulls)`.
pub fn ucb1_strategy(arms: &[AdaptiveBanditArm], c: f64) -> MemoryStrategy {
    let total: i64 = arms.iter().map(|arm| arm.pulls.max(0)).sum();
    for strategy in MemoryStrategy::ALL {
        match arms.iter().find(|arm| arm.strategy == strategy.as_str()) {
            None => return *strategy,
            Some(arm) if arm.pulls <= 0 => return *strategy,
            Some(_) => {}
        }
    }
    let log_total = (total.max(1) as f64).ln();
    let mut best = MemoryStrategy::ALL[0];
    let mut best_score = f64::NEG_INFINITY;
    for strategy in MemoryStrategy::ALL {
        let Some(arm) = arms.iter().find(|arm| arm.strategy == strategy.as_str()) else {
            continue;
        };
        if arm.pulls <= 0 {
            continue;
        }
        let mean = arm.reward_sum / arm.pulls as f64;
        let score = mean + c * (log_total / arm.pulls as f64).sqrt();
        if score > best_score {
            best = *strategy;
            best_score = score;
        }
    }
    best
}

/// Load the owner's durable UCB1 retrieval bandit arms from the canonical blackboard.
pub async fn load_adaptive_bandit(
    substrate: &crate::storage_backend::memory_substrate::MemorySubstrate,
    owner: &str,
) -> Vec<AdaptiveBanditArm> {
    if let Ok(Some(entry)) = substrate
        .blackboard_read_key(owner, RETRIEVAL_BANDIT_SECTION, "ucb1")
        .await
    {
        if let Some(payload) = entry.payload {
            if let Some(arms_val) = payload.get("arms") {
                if let Ok(arms) = serde_json::from_value::<Vec<AdaptiveBanditArm>>(arms_val.clone())
                {
                    return arms;
                }
            }
        }
    }
    Vec::new()
}

async fn save_adaptive_bandit(
    substrate: &crate::storage_backend::memory_substrate::MemorySubstrate,
    owner: &str,
    arms: &[AdaptiveBanditArm],
) {
    let payload = serde_json::json!({
        "owner": owner,
        "updated_at": chrono::Utc::now().to_rfc3339(),
        "arms": arms,
    });
    let _ = substrate
        .blackboard_post(
            owner,
            RETRIEVAL_BANDIT_SECTION,
            "ucb1",
            payload,
            "adaptive_bandit",
        )
        .await;
}

/// Record reward feedback for a [`MemoryStrategy`] recall outcome and return
/// the updated arm statistics.
pub async fn record_strategy_feedback(
    substrate: &crate::storage_backend::memory_substrate::MemorySubstrate,
    owner: &str,
    strategy_name: &str,
    useful: bool,
    hit_count: usize,
) -> Result<AdaptiveBanditArm, String> {
    let Some(strategy) = MemoryStrategy::parse(strategy_name) else {
        return Err(format!("unknown memory strategy `{strategy_name}`"));
    };
    let reward = crate::cognition_engine::bandit::reward_from(useful, hit_count);
    let mut arms = load_adaptive_bandit(substrate, owner).await;
    let updated = if let Some(arm) = arms.iter_mut().find(|a| a.strategy == strategy.as_str()) {
        if arm.pulls <= 0 {
            arm.pulls = 1;
        }
        arm.reward_sum += reward;
        arm.reward_sq += reward * reward;
        arm.clone()
    } else {
        let arm = AdaptiveBanditArm {
            strategy: strategy.as_str().to_string(),
            pulls: 1,
            reward_sum: reward,
            reward_sq: reward * reward,
        };
        arms.push(arm.clone());
        arm
    };
    save_adaptive_bandit(substrate, owner, &arms).await;
    Ok(updated)
}

// ---------------------------------------------------------------------------
// Substrate bridges (delete when the extended shapes land)
// ---------------------------------------------------------------------------

/// Bridge the substrate's current hit shape ([`HybridRecallHit`]) onto the
/// documented surface. The fields the substrate does not stamp yet (`pillar`,
/// `category`) come in from the caller's row-level projection; when the
/// substrate's extended shapes land, this bridge becomes a field-for-field move.
pub fn hit_from_substrate(hit: HybridRecallHit, pillar: &str, category: &str) -> RecallHit {
    RecallHit {
        record_id: hit.record_id,
        text: hit.text,
        score: hit.score,
        pillar: pillar.to_string(),
        category: category.to_string(),
        source: (!hit.source.is_empty()).then_some(hit.source),
        at: (!hit.at.is_empty()).then_some(hit.at),
        graph_context: hit.graph_context,
    }
}

/// Bridge the documented query onto the substrate's current query shape. The
/// new substrate query carries the per-type filters. The legacy query bridge
/// remains for compatibility callers that have no substrate capability.
pub fn query_to_substrate(query: &RecallQuery) -> HybridRecallQuery {
    let mut substrate =
        HybridRecallQuery::new(&query.owner, &query.query_text, query.query_vector.clone());
    substrate.workspace = query.workspace.clone();
    substrate.project = query.project.clone();
    substrate.limit = query.limit;
    substrate.weights = crate::storage_backend::HybridRecallWeights {
        vector: query.weights.vector,
        text: query.weights.text,
        graph: query.weights.graph,
    };
    substrate.graph_depth = query.graph_depth;
    substrate
}

fn query_to_memory_substrate(query: &RecallQuery, embedding: Vec<f32>) -> SubstrateRecallQuery {
    SubstrateRecallQuery {
        owner: query.owner.clone(),
        workspace: query.workspace.clone(),
        scope: (!query.workspace.trim().is_empty()).then(|| query.workspace.clone()),
        project: query.project.clone(),
        query_text: query.query_text.clone(),
        query_vector: embedding,
        limit: query.limit,
        weights: SubstrateRecallWeights {
            vector: query.weights.vector,
            text: query.weights.text,
            graph: query.weights.graph,
        },
        graph_depth: query.graph_depth,
        include_uncertain: query.include_uncertain,
        category: query.category.clone(),
        about: query.about.clone(),
        valid_from: query.valid_from.clone(),
        valid_until: query.valid_until.clone(),
    }
}

// ---------------------------------------------------------------------------
// The adapter
// ---------------------------------------------------------------------------

/// The recall port the memory tools call: one hybrid recall per query, scoped by
/// the owner the handle carries.
///
/// The default implementation ([`MemoryServiceRecaller`]) runs against the
/// [`MemoryService`]'s repository — the native one-query recall when the backend
/// has one (`MemoryRepository::has_native_memory_recall`), the
/// keyword-plus-salience search otherwise. When the substrate's `recall_hybrid`
/// engine handle lands, its implementation replaces the native arm; the
/// preset/extension layer above does not change.
#[async_trait::async_trait]
pub trait StrategyRecaller: Send + Sync {
    /// Run one recall. The returned hits are best first for the query's order.
    async fn recall(&self, query: &RecallQuery) -> Result<Vec<RecallHit>, String>;
}

/// The [`StrategyRecaller`] over a (owner-scoped) [`MemoryService`].
#[derive(Clone)]
pub struct MemoryServiceRecaller {
    service: MemoryService,
}

impl MemoryServiceRecaller {
    /// Build the adapter over a service view. Pass a `for_owner`-scoped service —
    /// the owner boundary is the handle's, never a query field a caller could set.
    pub fn new(service: MemoryService) -> Self {
        MemoryServiceRecaller { service }
    }

    /// The service view the adapter reads through.
    pub fn service(&self) -> &MemoryService {
        &self.service
    }
}

/// The uncertainty ceiling above which a record counts as contested when a query
/// excludes uncertain records. The substrate applies its own reconciliation gate
/// once its query carries `include_uncertain`.
const UNCERTAIN_CEILING: f64 = 0.9;

/// How many of the top hits get their one-hop graph context attached (bounded: a
/// recall must not turn into a graph walk).
const GRAPH_CONTEXT_ATTACH_LIMIT: usize = 8;

#[async_trait::async_trait]
impl StrategyRecaller for MemoryServiceRecaller {
    async fn recall(&self, query: &RecallQuery) -> Result<Vec<RecallHit>, String> {
        if query.query_text.trim().is_empty() && query.query_vector.is_empty() {
            return Err("a recall needs query_text or a query_vector".into());
        }
        let limit = query.limit.clamp(1, 50);
        let scope = (!query.workspace.trim().is_empty()).then_some(query.workspace.as_str());
        let repository = self.service.repository();

        // The similarity half's embedding: the caller's vector, or the service
        // embedder's embedding of the text when the caller sent none.
        let embedding: Option<Vec<f32>> = if query.query_vector.is_empty() {
            if query.query_text.trim().is_empty() {
                None
            } else if let Some(embedder) = self.service.embedder() {
                embedder
                    .embed(&query.query_text)
                    .await
                    .ok()
                    .filter(|vector| !vector.is_empty())
            } else {
                None
            }
        } else {
            Some(query.query_vector.clone())
        };
        let pool = limit.saturating_mul(4).clamp(16, 256);

        let mut hits: Vec<RecallHit> = Vec::new();
        let mut salience: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
        let mut success_ratio: std::collections::HashMap<String, f64> =
            std::collections::HashMap::new();
        let mut covers: std::collections::HashMap<String, Option<String>> =
            std::collections::HashMap::new();
        let mut uncertain: std::collections::HashMap<String, bool> =
            std::collections::HashMap::new();

        // The native arm: the backend's one-query recall (RRF over BM25 + HNSW on
        // the SurrealDB store). `Ok(None)` — the trait default — is the "no native
        // recall" capability signal and the fallback arm runs instead; an `Err` is
        // a storage failure and surfaces.
        let substrate_query =
            query_to_memory_substrate(query, embedding.clone().unwrap_or_default());
        let native_substrate = repository
            .recall_substrate_records(&substrate_query)
            .await
            .map_err(|error| error.to_string())?;
        let has_native_substrate = native_substrate.is_some();
        if let Some(native_hits) = native_substrate {
            for hit in native_hits {
                let id = hit.record_id.clone();
                salience.insert(id.clone(), hit.salience);
                success_ratio.insert(
                    id.clone(),
                    success_ratio_of(hit.success_count, hit.failure_count),
                );
                covers.insert(id.clone(), hit.covers.clone());
                uncertain.insert(id.clone(), hit.category == "uncertainty");
                hits.push(RecallHit {
                    record_id: id,
                    text: hit.text,
                    score: hit.score.clamp(0.0, 1.0),
                    pillar: hit.pillar,
                    category: hit.category,
                    source: (!hit.source.is_empty()).then_some(hit.source),
                    at: (!hit.at.is_empty()).then_some(hit.at),
                    graph_context: hit.associations,
                });
            }
        } else {
            let native = repository
                .native_memory_recall(&query.query_text, scope, embedding.as_deref(), pool)
                .await;
            match native {
                Err(error) => return Err(error.to_string()),
                Ok(Some(native_hits)) if !native_hits.is_empty() => {
                    for hit in native_hits {
                        let row = hit.row;
                        salience.insert(row.id.clone(), row.salience);
                        success_ratio.insert(
                            row.id.clone(),
                            success_ratio_of(row.success_count, row.failure_count),
                        );
                        uncertain.insert(row.id.clone(), row.uncertainty >= UNCERTAIN_CEILING);
                        let memory_type = MemoryType::parse(&row.kind);
                        hits.push(RecallHit {
                            record_id: row.id.clone(),
                            text: row.summary.clone().unwrap_or_else(|| row.content.clone()),
                            score: hit.fusion.clamp(0.0, 1.0) as f32,
                            pillar: pillar_of(row.source_kind.as_deref().unwrap_or_default())
                                .as_str()
                                .to_string(),
                            category: memory_type
                                .map(category_of)
                                .unwrap_or("knowledge")
                                .to_string(),
                            source: row.source_kind.clone(),
                            at: Some(row.created_at.clone()),
                            graph_context: Vec::new(),
                        });
                    }
                }
                // The fallback arm: the service's keyword-plus-salience search,
                // semantically reranked when the service carries an embedder. A text
                // query is required here — there is no local vector index to KNN.
                _ => {
                    if query.query_text.trim().is_empty() {
                        return Err(
                        "this query carries no text and the backend's native recall returned nothing"
                            .into(),
                    );
                    }
                    let search: Vec<SearchHit> = self
                        .service
                        .search(&query.query_text, scope, limit)
                        .await
                        .map_err(|error| error.to_string())?;
                    for hit in search {
                        let item = hit.item;
                        salience.insert(item.id.clone(), item.salience);
                        success_ratio.insert(
                            item.id.clone(),
                            success_ratio_of(item.success_count, item.failure_count),
                        );
                        uncertain.insert(item.id.clone(), item.uncertainty >= UNCERTAIN_CEILING);
                        hits.push(RecallHit {
                            record_id: item.id.clone(),
                            text: item.summary.clone().unwrap_or_else(|| item.content.clone()),
                            score: hit.score.clamp(0.0, 1.0) as f32,
                            pillar: pillar_of(item.source_kind.as_deref().unwrap_or_default())
                                .as_str()
                                .to_string(),
                            category: category_of(item.memory_type).to_string(),
                            source: item.source_kind.clone(),
                            at: Some(item.created_at.clone()),
                            graph_context: Vec::new(),
                        });
                    }
                }
            }
        }

        // The extension axes, honored adapter-side until the substrate query
        // grows them: the uncertain gate, the category and about scope, and the
        // episodic / prospective time window.
        if !query.include_uncertain {
            hits.retain(|hit| !uncertain.get(&hit.record_id).copied().unwrap_or(false));
        }
        if let Some(category) = query
            .category
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            let expected = category.to_lowercase();
            hits.retain(|hit| hit.category == expected);
        }
        if !has_native_substrate {
            if let Some(about) = query
                .about
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                let expected = about.to_lowercase();
                let mut kept = Vec::with_capacity(hits.len());
                for hit in hits {
                    let keep = self
                        .service
                        .get(&hit.record_id)
                        .await
                        .ok()
                        .flatten()
                        .is_some_and(|item| {
                            item.key
                                .as_deref()
                                .map(str::to_lowercase)
                                .is_some_and(|key| key == expected)
                        });
                    if keep {
                        kept.push(hit);
                    }
                }
                hits = kept;
            }
            hits.retain(|hit| within_window(&hit.at, &query.valid_from, &query.valid_until));
        }

        // Ordering: the adapter's sort signals; the substrate applies its own
        // order natively once its query grows the field.
        let mut keyed: Vec<(RecallHit, SortKey)> = hits
            .into_iter()
            .map(|hit| {
                let key = SortKey {
                    at: hit.at.clone(),
                    salience: salience.get(&hit.record_id).copied().unwrap_or(0.0) as f32,
                    success_ratio: success_ratio.get(&hit.record_id).copied().unwrap_or(0.0) as f32,
                    score: hit.score,
                    covers_to: covers.get(&hit.record_id).cloned().flatten(),
                };
                (hit, key)
            })
            .collect();
        order_hits(query.order, &mut keyed, |(_, key)| key.clone());

        // The graph context: the hit's outgoing edges (one hop locally; the
        // substrate stamps the full walk once its hits carry it). Bounded.
        if query.graph_depth >= 1 {
            for (hit, _) in keyed.iter_mut().take(GRAPH_CONTEXT_ATTACH_LIMIT) {
                if let Ok(edges) = self.service.links(&hit.record_id).await {
                    for edge in edges {
                        if !hit.graph_context.contains(&edge.to_id) {
                            hit.graph_context.push(edge.to_id);
                        }
                    }
                }
            }
        }

        let mut hits: Vec<RecallHit> = keyed.into_iter().map(|(hit, _)| hit).collect();
        hits.truncate(limit);

        if has_native_substrate && !query.query_text.trim().is_empty() && !hits.is_empty() {
            let session_id = uuid::Uuid::new_v4().to_string();
            for (rank, hit) in hits.iter().enumerate() {
                let _ = repository
                    .trace_substrate_recall(
                        &hit.record_id,
                        Some(&session_id),
                        &query.query_text,
                        rank,
                    )
                    .await;
            }
        }

        Ok(hits)
    }
}

/// `success / (success + failure)`, `0.0` when nothing was ever attempted (pure).
fn success_ratio_of(success_count: i64, failure_count: i64) -> f64 {
    if success_count + failure_count > 0 {
        success_count as f64 / (success_count + failure_count) as f64
    } else {
        0.0
    }
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    // ---- presets ------------------------------------------------------------

    fn base() -> RecallQuery {
        let mut query = RecallQuery::new("owner-1", "how does the deploy work");
        query.workspace = "ws".into();
        query.project = "proj".into();
        query.limit = 7;
        query
    }

    #[test]
    fn working_preset_pins_context_category_recency_and_no_vector() {
        let query = MemoryStrategy::Working.preset(&base());
        assert_eq!(query.category.as_deref(), Some("context"));
        assert_eq!(query.order, RecallOrder::Recency);
        assert!(
            query.query_vector.is_empty(),
            "the working read path needs no vector"
        );
        assert_eq!(query.weights, RecallWeights::TEXT_ONLY);
        // The preset never invents or drops scoping.
        assert_eq!(query.owner, "owner-1");
        assert_eq!(query.workspace, "ws");
        assert_eq!(query.limit, 7);
    }

    #[test]
    fn episodic_preset_scopes_category_and_keeps_the_time_window() {
        let mut window = base();
        window.valid_from = Some("2026-01-01T00:00:00Z".into());
        window.valid_until = Some("2026-01-08T00:00:00Z".into());
        let query = MemoryStrategy::Episodic.preset(&window);
        assert_eq!(query.category.as_deref(), Some("episodic"));
        assert_eq!(query.order, RecallOrder::Recency);
        assert_eq!(query.valid_from.as_deref(), Some("2026-01-01T00:00:00Z"));
        assert_eq!(query.valid_until.as_deref(), Some("2026-01-08T00:00:00Z"));
        assert!(
            query.weights.vector < query.weights.text,
            "verbatim spans are searched, not matched"
        );
    }

    #[test]
    fn prospective_preset_never_uses_similarity() {
        let mut prepared = base();
        prepared.query_vector = vec![0.1, 0.2, 0.3];
        let query = MemoryStrategy::Prospective.preset(&prepared);
        assert_eq!(query.category.as_deref(), Some("instructions"));
        assert!(
            query.query_vector.is_empty(),
            "prospective memory is surfaced by its trigger, not similarity"
        );
        assert_eq!(query.weights.vector, 0.0);
        assert!(!query.include_uncertain);
    }

    #[test]
    fn procedural_preset_orders_by_success_ratio_and_case_is_knn() {
        let query = MemoryStrategy::Procedural.preset(&base());
        assert_eq!(query.category.as_deref(), Some("procedural"));
        assert_eq!(query.order, RecallOrder::SuccessRatio);

        let case = MemoryStrategy::Case.preset(&base());
        assert_eq!(case.category.as_deref(), Some("case"));
        assert_eq!(
            case.weights,
            RecallWeights::VECTOR_ONLY,
            "case recall is problem-embedding KNN"
        );
    }

    #[test]
    fn graph_summary_social_and_affective_presets_shape_their_read_paths() {
        let graph = MemoryStrategy::Graph.preset(&base());
        assert_eq!(graph.weights, RecallWeights::GRAPH_FIRST);
        assert_eq!(graph.graph_depth, 3);

        let mut leveled = base();
        leveled.about = Some("week".into());
        let summary = MemoryStrategy::Summary.preset(&leveled);
        assert_eq!(summary.category.as_deref(), Some("summary"));
        assert_eq!(summary.order, RecallOrder::Coverage);
        assert_eq!(
            summary.about.as_deref(),
            Some("week"),
            "the level key rides on about"
        );

        assert_eq!(
            MemoryStrategy::Affective.preset(&base()).order,
            RecallOrder::Salience
        );
        let social = MemoryStrategy::Social.preset(&base());
        assert!(
            social.weights.graph > RecallWeights::default().graph,
            "social recall leans on person edges"
        );
        // Semantic keeps the documented hybrid weights and excludes uncertain records.
        let semantic = MemoryStrategy::Semantic.preset(&base());
        assert_eq!(semantic.weights, RecallWeights::default());
        assert!(!semantic.include_uncertain);
    }

    #[test]
    fn presets_are_pure_and_the_base_is_untouched() {
        let original = base();
        let snapshot = original.clone();
        for strategy in MemoryStrategy::ALL {
            let _ = strategy.preset(&original);
        }
        assert_eq!(original, snapshot, "a preset must not mutate its base");
        // Every strategy round-trips through its wire name.
        for strategy in MemoryStrategy::ALL {
            assert_eq!(MemoryStrategy::parse(strategy.as_str()), Some(*strategy));
        }
        assert_eq!(MemoryStrategy::parse("vibes"), None);
    }

    // ---- ordering and windows (pure) ----------------------------------------

    #[test]
    fn ordering_sorts_by_the_requested_signal_then_falls_back_to_relevance() {
        // The window and category/pillar projections are pure too; asserted here
        // alongside the ordering so the adapter's local rules have one home.
        assert!(within_window(
            &Some("2026-01-04T00:00:00Z".into()),
            &Some("2026-01-01T00:00:00Z".into()),
            &Some("2026-01-08T00:00:00Z".into())
        ));
        assert!(!within_window(
            &Some("2026-02-04T00:00:00Z".into()),
            &Some("2026-01-01T00:00:00Z".into()),
            &Some("2026-01-08T00:00:00Z".into())
        ));
        // Missing bounds are unbounded; malformed instants are kept.
        assert!(within_window(
            &None,
            &Some("2026-01-01T00:00:00Z".into()),
            &None
        ));
        assert!(within_window(&Some("not-a-time".into()), &None, &None));
        assert_eq!(category_of(MemoryType::Working), "context");
        assert_eq!(category_of(MemoryType::Procedural), "procedural");
        assert_eq!(category_of(MemoryType::Prospective), "instructions");
        assert_eq!(pillar_of("upload"), Pillar::Authoritative);
        assert_eq!(pillar_of("agent"), Pillar::Experiential);
        assert_eq!(
            parse_category("instructions"),
            Some(MemoryType::Prospective)
        );
        assert_eq!(parse_category("working"), Some(MemoryType::Working));
        assert_eq!(parse_category("nope"), None);

        ordering_signal_cases();
    }

    fn ordering_signal_cases() {
        let key = |at: &str, salience: f32, success_ratio: f32, score: f32, covers: &str| SortKey {
            at: Some(at.to_string()),
            salience,
            success_ratio,
            score,
            covers_to: Some(covers.to_string()),
        };
        let mut items: Vec<(&str, SortKey)> = vec![
            (
                "a",
                key(
                    "2026-01-01T00:00:00Z",
                    0.9,
                    0.2,
                    0.8,
                    "2026-01-05T00:00:00Z",
                ),
            ),
            (
                "b",
                key(
                    "2026-02-01T00:00:00Z",
                    0.5,
                    0.9,
                    0.5,
                    "2026-02-05T00:00:00Z",
                ),
            ),
            (
                "c",
                SortKey {
                    at: None,
                    salience: 0.5,
                    success_ratio: 0.9,
                    score: 0.5,
                    covers_to: None,
                },
            ),
        ];

        order_hits(RecallOrder::Recency, &mut items, |(_, key)| key.clone());
        assert_eq!(
            items.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
            vec!["b", "a", "c"],
            "newest first, records without a timestamp last"
        );

        order_hits(RecallOrder::SuccessRatio, &mut items, |(_, key)| {
            key.clone()
        });
        assert_eq!(items[0].0, "b", "the validated procedure ranks first");

        order_hits(RecallOrder::Salience, &mut items, |(_, key)| key.clone());
        assert_eq!(items[0].0, "a", "the high-salience record ranks first");

        order_hits(RecallOrder::Coverage, &mut items, |(_, key)| key.clone());
        assert_eq!(items[0].0, "b", "the widest-covered summary ranks first");

        order_hits(RecallOrder::Relevance, &mut items, |(_, key)| key.clone());
        assert_eq!(items[0].0, "a", "relevance keeps the best score first");
    }
}
