use serde::{Deserialize, Serialize};

use crate::storage_backend::memory_substrate::{
    RecallHit as EngineRecallHit, RecallOrder as SubstrateRecallOrder,
    RecallQuery as SubstrateRecallQuery, RecallWeights as SubstrateRecallWeights,
};
use crate::storage_backend::{HybridRecallHit, HybridRecallQuery, MemoryRepository};

use crate::service::{Embedder, MemoryService, SearchHit};
use crate::types::MemoryType;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RecallWeights {
    pub vector: f32,
    pub text: f32,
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
    pub const TEXT_ONLY: RecallWeights = RecallWeights {
        vector: 0.0,
        text: 1.0,
        graph: 0.0,
    };

    pub const GRAPH_FIRST: RecallWeights = RecallWeights {
        vector: 0.2,
        text: 0.2,
        graph: 0.6,
    };

    pub const VECTOR_ONLY: RecallWeights = RecallWeights {
        vector: 1.0,
        text: 0.0,
        graph: 0.0,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RecallOrder {
    #[default]
    Relevance,
    Recency,
    Salience,
    SuccessRatio,
    Coverage,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecallQuery {
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub workspace: String,
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub query_text: String,
    #[serde(default)]
    pub query_vector: Vec<f32>,
    #[serde(default = "default_recall_limit")]
    pub limit: usize,
    #[serde(default)]
    pub weights: RecallWeights,
    #[serde(default = "default_graph_depth")]
    pub graph_depth: u8,
    #[serde(default)]
    pub include_uncertain: bool,

    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub about: Option<String>,
    #[serde(default)]
    pub valid_from: Option<String>,
    #[serde(default)]
    pub valid_until: Option<String>,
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

impl From<RecallOrder> for SubstrateRecallOrder {
    fn from(order: RecallOrder) -> Self {
        match order {
            RecallOrder::Relevance => SubstrateRecallOrder::Relevance,
            RecallOrder::Recency => SubstrateRecallOrder::Recency,
            RecallOrder::Salience => SubstrateRecallOrder::Salience,
            RecallOrder::SuccessRatio => SubstrateRecallOrder::SuccessRatio,
            RecallOrder::Coverage => SubstrateRecallOrder::Coverage,
        }
    }
}

impl From<SubstrateRecallOrder> for RecallOrder {
    fn from(order: SubstrateRecallOrder) -> Self {
        match order {
            SubstrateRecallOrder::Relevance => RecallOrder::Relevance,
            SubstrateRecallOrder::Recency => RecallOrder::Recency,
            SubstrateRecallOrder::Salience => RecallOrder::Salience,
            SubstrateRecallOrder::SuccessRatio => RecallOrder::SuccessRatio,
            SubstrateRecallOrder::Coverage => RecallOrder::Coverage,
        }
    }
}

/// Plugin -> canonical query. The plugin's own default (10) only applies at
/// `RecallQuery::new`; an explicit limit is carried through unchanged.
impl From<&RecallQuery> for SubstrateRecallQuery {
    fn from(query: &RecallQuery) -> Self {
        Self {
            owner: query.owner.clone(),
            workspace: query.workspace.clone(),
            scope: (!query.workspace.trim().is_empty()).then(|| query.workspace.clone()),
            project: query.project.clone(),
            query_text: query.query_text.clone(),
            query_vector: query.query_vector.clone(),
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
            order: SubstrateRecallOrder::from(query.order),
        }
    }
}

impl From<RecallQuery> for SubstrateRecallQuery {
    fn from(query: RecallQuery) -> Self {
        Self::from(&query)
    }
}

impl From<&SubstrateRecallQuery> for RecallQuery {
    fn from(query: &SubstrateRecallQuery) -> Self {
        Self {
            owner: query.owner.clone(),
            workspace: query.workspace.clone(),
            project: query.project.clone(),
            query_text: query.query_text.clone(),
            query_vector: query.query_vector.clone(),
            limit: query.limit,
            weights: RecallWeights {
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
            order: RecallOrder::from(query.order),
        }
    }
}

impl From<SubstrateRecallQuery> for RecallQuery {
    fn from(query: SubstrateRecallQuery) -> Self {
        Self::from(&query)
    }
}

/// Canonical `associations` maps to the plugin's `graph_context`; absent
/// source/at strings become `None` in the plugin hit.
impl From<&EngineRecallHit> for RecallHit {
    fn from(hit: &EngineRecallHit) -> Self {
        Self {
            record_id: hit.record_id.clone(),
            text: hit.text.clone(),
            score: hit.score,
            pillar: hit.pillar.clone(),
            category: hit.category.clone(),
            source: (!hit.source.is_empty()).then(|| hit.source.clone()),
            at: (!hit.at.is_empty()).then(|| hit.at.clone()),
            graph_context: hit.associations.clone(),
        }
    }
}

impl From<EngineRecallHit> for RecallHit {
    fn from(hit: EngineRecallHit) -> Self {
        Self::from(&hit)
    }
}

impl From<&RecallHit> for EngineRecallHit {
    fn from(hit: &RecallHit) -> Self {
        Self {
            record_id: hit.record_id.clone(),
            text: hit.text.clone(),
            score: hit.score,
            pillar: hit.pillar.clone(),
            category: hit.category.clone(),
            source: hit.source.clone().unwrap_or_default(),
            at: hit.at.clone().unwrap_or_default(),
            associations: hit.graph_context.clone(),
            ..Self::default()
        }
    }
}

impl From<RecallHit> for EngineRecallHit {
    fn from(hit: RecallHit) -> Self {
        Self::from(&hit)
    }
}

impl From<HybridRecallHit> for RecallHit {
    fn from(hit: HybridRecallHit) -> Self {
        Self {
            record_id: hit.record_id,
            text: hit.text,
            score: hit.score,
            pillar: String::new(),
            category: String::new(),
            source: (!hit.source.is_empty()).then_some(hit.source),
            at: (!hit.at.is_empty()).then_some(hit.at),
            graph_context: hit.graph_context,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecallHit {
    pub record_id: String,
    pub text: String,
    pub score: f32,
    pub pillar: String,
    pub category: String,
    pub source: Option<String>,
    pub at: Option<String>,
    pub graph_context: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SortKey {
    pub at: Option<String>,
    pub salience: f32,
    pub success_ratio: f32,
    pub score: f32,
    pub covers_to: Option<String>,
}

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

pub fn order_hits<T, F>(order: RecallOrder, items: &mut [(T, SortKey)], mut key: F)
where
    F: FnMut(&(T, SortKey)) -> SortKey,
{
    items.sort_by(|a, b| compare_by(order, &key(a), &key(b)));
}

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

pub fn pillar_of(source_kind: &str) -> Pillar {
    match source_kind {
        "upload" | "document" | "authoritative" => Pillar::Authoritative,
        "elaboration" | "elaborator" => Pillar::Elaboration,
        "reflection" | "reflector" | "reflect" => Pillar::Reflection,
        "consolidation" | "consolidator" | "background_review" => Pillar::Consolidation,
        _ => Pillar::Experiential,
    }
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryStrategy {
    Working,
    Episodic,
    Semantic,
    Procedural,
    Prospective,
    Affective,
    Social,
    Case,
    Summary,
    Graph,
}

impl MemoryStrategy {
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

    pub fn parse(value: &str) -> Option<MemoryStrategy> {
        MemoryStrategy::ALL
            .iter()
            .copied()
            .find(|strategy| strategy.as_str() == value)
    }

    pub fn preset(&self, base: &RecallQuery) -> RecallQuery {
        let mut query = base.clone();
        match self {
            MemoryStrategy::Working => {
                query.category = Some("context".into());
                query.query_vector.clear();
                query.weights = RecallWeights::TEXT_ONLY;
                query.order = RecallOrder::Recency;
            }
            MemoryStrategy::Episodic => {
                query.category = Some("episodic".into());
                query.weights = RecallWeights {
                    vector: 0.2,
                    text: 0.7,
                    graph: 0.1,
                };
                query.order = RecallOrder::Recency;
            }
            MemoryStrategy::Semantic => {
                query.category = Some("knowledge".into());
                query.weights = RecallWeights::default();
                query.order = RecallOrder::Relevance;
                query.include_uncertain = false;
            }
            MemoryStrategy::Procedural => {
                query.category = Some("procedural".into());
                query.weights = RecallWeights {
                    vector: 0.4,
                    text: 0.5,
                    graph: 0.1,
                };
                query.order = RecallOrder::SuccessRatio;
            }
            MemoryStrategy::Prospective => {
                query.category = Some("instructions".into());
                query.query_vector.clear();
                query.weights = RecallWeights::TEXT_ONLY;
                query.order = RecallOrder::Recency;
                query.include_uncertain = false;
            }
            MemoryStrategy::Affective => {
                query.weights = RecallWeights {
                    vector: 0.5,
                    text: 0.3,
                    graph: 0.2,
                };
                query.order = RecallOrder::Salience;
            }
            MemoryStrategy::Social => {
                query.weights = RecallWeights {
                    vector: 0.4,
                    text: 0.3,
                    graph: 0.3,
                };
                query.order = RecallOrder::Relevance;
            }
            MemoryStrategy::Case => {
                query.category = Some("case".into());
                query.weights = RecallWeights::VECTOR_ONLY;
                query.order = RecallOrder::Relevance;
            }
            MemoryStrategy::Summary => {
                query.category = Some("summary".into());
                query.weights = RecallWeights {
                    vector: 0.3,
                    text: 0.5,
                    graph: 0.2,
                };
                query.order = RecallOrder::Coverage;
            }
            MemoryStrategy::Graph => {
                query.weights = RecallWeights::GRAPH_FIRST;
                query.graph_depth = 3;
                query.order = RecallOrder::Relevance;
            }
        }
        query
    }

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

pub const RETRIEVAL_BANDIT_SECTION: &str = "_retrieval_bandit";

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

pub fn hit_from_substrate(hit: HybridRecallHit, pillar: &str, category: &str) -> RecallHit {
    let mut converted = RecallHit::from(hit);
    converted.pillar = pillar.to_string();
    converted.category = category.to_string();
    converted
}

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
    let mut substrate = SubstrateRecallQuery::from(query);
    substrate.query_vector = embedding;
    substrate
}

#[async_trait::async_trait]
pub trait StrategyRecaller: Send + Sync {
    async fn recall(&self, query: &RecallQuery) -> Result<Vec<RecallHit>, String>;
}

#[derive(Clone)]
pub struct MemoryServiceRecaller {
    service: MemoryService,
}

impl MemoryServiceRecaller {
    pub fn new(service: MemoryService) -> Self {
        MemoryServiceRecaller { service }
    }

    pub fn service(&self) -> &MemoryService {
        &self.service
    }
}

const UNCERTAIN_CEILING: f64 = 0.9;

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

fn success_ratio_of(success_count: i64, failure_count: i64) -> f64 {
    if success_count + failure_count > 0 {
        success_count as f64 / (success_count + failure_count) as f64
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        for strategy in MemoryStrategy::ALL {
            assert_eq!(MemoryStrategy::parse(strategy.as_str()), Some(*strategy));
        }
        assert_eq!(MemoryStrategy::parse("vibes"), None);
    }

    #[test]
    fn ordering_sorts_by_the_requested_signal_then_falls_back_to_relevance() {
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

    #[test]
    fn canonical_query_adapter_preserves_order_scope_and_explicit_limit() {
        let mut plugin = base();
        plugin.order = RecallOrder::SuccessRatio;
        let canonical = SubstrateRecallQuery::from(&plugin);
        assert_eq!(canonical.limit, 7);
        assert_eq!(canonical.scope.as_deref(), Some("ws"));
        assert_eq!(canonical.order, SubstrateRecallOrder::SuccessRatio);

        let round_trip = RecallQuery::from(&canonical);
        assert_eq!(round_trip.order, RecallOrder::SuccessRatio);
        assert_eq!(round_trip.limit, 7);
        assert_eq!(round_trip.workspace, "ws");

        assert_eq!(RecallQuery::new("owner", "text").limit, 10);
        assert_eq!(
            crate::storage_backend::memory_substrate::RecallQuery::default().limit,
            20
        );
    }

    #[test]
    fn canonical_hit_adapter_maps_associations_to_graph_context() {
        let canonical = EngineRecallHit {
            record_id: "r1".into(),
            text: "content".into(),
            score: 0.7,
            pillar: "authoritative".into(),
            category: "knowledge".into(),
            confidence: 0.8,
            trust: 0.6,
            source: "upload".into(),
            at: "2026-01-01T00:00:00Z".into(),
            associations: vec!["r2".into(), "r3".into()],
            reinforcement: 0,
            salience: 0.5,
            success_count: 0,
            failure_count: 0,
            covers: None,
            about: None,
        };
        let plugin = RecallHit::from(&canonical);
        assert_eq!(plugin.graph_context, canonical.associations);
        assert_eq!(plugin.source.as_deref(), Some("upload"));
        let restored = EngineRecallHit::from(&plugin);
        assert_eq!(restored.associations, canonical.associations);
        assert_eq!(restored.record_id, "r1");
    }

    #[test]
    fn canonical_and_plugin_compare_by_agree_on_the_golden_ordering() {
        let newer = SortKey {
            at: Some("2026-02-01T00:00:00Z".into()),
            score: 0.5,
            ..SortKey::default()
        };
        let older = SortKey {
            at: Some("2026-01-01T00:00:00Z".into()),
            score: 0.9,
            ..SortKey::default()
        };
        let plugin = compare_by(RecallOrder::Recency, &older, &newer);
        let canonical = crate::storage_backend::memory_substrate::compare_by(
            SubstrateRecallOrder::from(RecallOrder::Recency),
            &older,
            &newer,
        );
        assert_eq!(plugin, canonical);
        assert_eq!(plugin, std::cmp::Ordering::Greater);
    }
}
