use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use surrealdb::types::{Datetime, Duration, Object, RecordId, SurrealValue, Value};

use crate::engine::{optional, value, SurrealEngine};
use crate::error::{SurrealError, SurrealResult};
use crate::schema::{
    EMBEDDING_DIMENSION, MEMORY_BLACKBOARD_TABLE, MEMORY_PARAMETRIC_REGISTRY_TABLE,
    MEMORY_RECALLED_EDGE_TABLE, MEMORY_TABLE, SESSION_TABLE,
};

pub const CALIBRATION_FLOOR: f64 = 0.35;

pub const DEFAULT_CONFIDENCE: f64 = 0.6;

pub const DEFAULT_TRUST: f64 = 0.5;

pub const DEFAULT_SALIENCE: f64 = 0.5;

pub const DEFAULT_REINFORCEMENT_WINDOW: &str = "30d";

pub const PILLARS: &[&str] = &[
    "authoritative",
    "experiential",
    "elaboration",
    "reflection",
    "consolidation",
];

pub const CATEGORIES: &[&str] = &[
    "episodic",
    "identity",
    "knowledge",
    "context",
    "instructions",
    "uncertainty",
    "procedural",
    "case",
    "summary",
];

pub const ASSOCIATION_KINDS: &[&str] = &["elaborates", "contradicts", "supports", "derives_from"];

pub const CORROBORATION_KIND: &str = "corroboration";

pub const RECONCILIATION_SOURCE: &str = "reconciliation";

pub const CORROBORATION_SOURCE: &str = "corroboration";

pub const BLACKBOARD_PARTITION: &str = "substrate";

const KNN_CANDIDATES: usize = 128;
const KNN_EF: usize = 256;

const GRAPH_SCORE_SATURATION: usize = 3;

const SCAN_LIMIT: i64 = 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MemoryRecord {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub memory_type: String,
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub workspace: Option<String>,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default = "default_pillar")]
    pub pillar: String,
    #[serde(default = "default_category")]
    pub category: String,
    #[serde(default)]
    pub about: Option<String>,
    #[serde(default = "default_confidence")]
    pub confidence: f64,
    #[serde(default = "default_trust")]
    pub trust: f64,
    #[serde(default = "default_salience")]
    pub salience: f64,
    #[serde(default)]
    pub source_kind: Option<String>,
    #[serde(default)]
    pub source_ref: Option<String>,
    #[serde(default)]
    pub provenance: Vec<serde_json::Value>,
    #[serde(default)]
    pub source_span: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub predicate: Option<String>,
    #[serde(default)]
    pub object: Option<String>,
    #[serde(default)]
    pub asserted_at: Option<String>,
    #[serde(default)]
    pub valid_from: Option<String>,
    #[serde(default)]
    pub valid_until: Option<String>,
    #[serde(default)]
    pub expires_at: Option<String>,
    #[serde(default)]
    pub supersedes: Option<String>,
    #[serde(default = "default_state")]
    pub state: String,
    #[serde(default)]
    pub trigger_when: Option<serde_json::Value>,
    #[serde(default)]
    pub steps: Option<Vec<serde_json::Value>>,
    #[serde(default)]
    pub success_count: i64,
    #[serde(default)]
    pub fail_count: i64,
    #[serde(default)]
    pub level: Option<i64>,
    #[serde(default)]
    pub covers: Option<String>,
    #[serde(default)]
    pub spatial: Option<SpatialPayload>,
    #[serde(default)]
    pub embedding: Option<Vec<f32>>,
    #[serde(default)]
    pub created_at: Option<String>,
}

fn default_pillar() -> String {
    "experiential".to_string()
}

fn default_category() -> String {
    "knowledge".to_string()
}

fn default_confidence() -> f64 {
    DEFAULT_CONFIDENCE
}

fn default_trust() -> f64 {
    DEFAULT_TRUST
}

fn default_salience() -> f64 {
    DEFAULT_SALIENCE
}

fn default_state() -> String {
    "active".to_string()
}

impl Default for MemoryRecord {
    fn default() -> Self {
        Self {
            id: String::new(),
            memory_type: String::new(),
            owner: String::new(),
            workspace: None,
            scope: "global".to_string(),
            key: None,
            project: None,
            content: String::new(),
            summary: None,
            pillar: default_pillar(),
            category: default_category(),
            about: None,
            confidence: default_confidence(),
            trust: default_trust(),
            salience: default_salience(),
            source_kind: None,
            source_ref: None,
            provenance: Vec::new(),
            state: default_state(),
            created_at: None,
            source_span: None,
            tags: Vec::new(),
            predicate: None,
            object: None,
            asserted_at: None,
            valid_from: None,
            valid_until: None,
            expires_at: None,
            supersedes: None,
            trigger_when: None,
            steps: None,
            success_count: 0,
            fail_count: 0,
            level: None,
            covers: None,
            spatial: None,
            embedding: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RememberRequest {
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub memory_type: Option<String>,
    #[serde(default = "default_pillar")]
    pub pillar: String,
    #[serde(default = "default_category")]
    pub category: String,
    #[serde(default)]
    pub about: Option<String>,
    #[serde(default)]
    pub source_kind: Option<String>,
    #[serde(default)]
    pub source_ref: Option<String>,
    #[serde(default)]
    pub source_span: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub predicate: Option<String>,
    #[serde(default)]
    pub object: Option<String>,
    #[serde(default)]
    pub asserted_at: Option<String>,
    #[serde(default)]
    pub valid_from: Option<String>,
    #[serde(default)]
    pub valid_until: Option<String>,
    #[serde(default = "default_confidence")]
    pub confidence: f64,
    #[serde(default = "default_trust")]
    pub trust: f64,
    #[serde(default = "default_salience")]
    pub salience: f64,
    #[serde(default)]
    pub embedding: Option<Vec<f32>>,
    #[serde(default)]
    pub trigger_when: Option<serde_json::Value>,
    #[serde(default)]
    pub steps: Option<Vec<serde_json::Value>>,
    #[serde(default)]
    pub level: Option<i64>,
    #[serde(default)]
    pub covers: Option<String>,
    #[serde(default)]
    pub spatial: Option<SpatialPayload>,
    #[serde(default)]
    pub workspace: Option<String>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub owner: String,
}

impl Default for RememberRequest {
    fn default() -> Self {
        Self {
            content: String::new(),
            scope: None,
            memory_type: None,
            pillar: default_pillar(),
            category: default_category(),
            about: None,
            source_kind: None,
            source_ref: None,
            source_span: None,
            summary: None,
            tags: Vec::new(),
            predicate: None,
            object: None,
            asserted_at: None,
            valid_from: None,
            valid_until: None,
            confidence: default_confidence(),
            trust: default_trust(),
            salience: default_salience(),
            embedding: None,
            trigger_when: None,
            steps: None,
            level: None,
            covers: None,
            spatial: None,
            workspace: None,
            project: None,
            owner: String::new(),
        }
    }
}

impl RememberRequest {
    pub fn new(owner: &str, content: &str) -> Self {
        Self {
            owner: owner.to_string(),
            content: content.to_string(),
            ..Self::default()
        }
    }

    pub fn with_spatial(mut self, spatial: SpatialPayload) -> Self {
        self.spatial = Some(spatial);
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SpatialPayload {
    #[serde(default = "default_spatial_kind")]
    pub kind: String,
    #[serde(default)]
    pub frame: Option<String>,
    #[serde(default)]
    pub units: Option<String>,
    #[serde(default)]
    pub coordinates: Vec<f64>,
    #[serde(default)]
    pub uncertainty: Option<f64>,
}

fn default_spatial_kind() -> String {
    "point".to_string()
}

fn validate_spatial(spatial: &SpatialPayload) -> SurrealResult<()> {
    if !matches!(spatial.kind.as_str(), "point" | "region" | "path") {
        return Err(SurrealError::Record(format!(
            "unknown spatial kind `{}` (expected one of point, region, path)",
            spatial.kind
        )));
    }
    if spatial.coordinates.len() < 2 || spatial.coordinates.len() & 1 != 0 {
        return Err(SurrealError::Record(
            "spatial coordinates must be a non-empty even-length list of [x, y] pairs".into(),
        ));
    }
    if spatial.kind == "region" && spatial.coordinates.len() < 6 {
        return Err(SurrealError::Record(
            "a spatial region needs at least three [x, y] vertices".into(),
        ));
    }
    if spatial.coordinates.iter().any(|value| !value.is_finite()) {
        return Err(SurrealError::Record(
            "spatial coordinates must all be finite".into(),
        ));
    }
    if let Some(uncertainty) = spatial.uncertainty {
        if !uncertainty.is_finite() || uncertainty < 0.0 {
            return Err(SurrealError::Record(
                "spatial uncertainty must be a finite non-negative number".into(),
            ));
        }
    }
    Ok(())
}

impl Default for SpatialPayload {
    fn default() -> Self {
        Self {
            kind: default_spatial_kind(),
            frame: None,
            units: None,
            coordinates: Vec::new(),
            uncertainty: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ReconcileMode {
    #[default]
    Gated,
    Uncertainty,
    Superseded,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ReconcileOutcome {
    #[serde(default)]
    pub mode: ReconcileMode,
    #[serde(default)]
    pub new_record_id: String,
    #[serde(default)]
    pub uncertainty_record_id: Option<String>,
    #[serde(default)]
    pub superseded_record_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SupersedeOutcome {
    #[serde(default)]
    pub new_record_id: String,
    #[serde(default)]
    pub gated: bool,
    #[serde(default)]
    pub chained: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StaleRecord {
    #[serde(default)]
    pub record_id: String,
    #[serde(default = "default_pillar")]
    pub pillar: String,
    #[serde(default = "default_category")]
    pub category: String,
    #[serde(default = "default_confidence")]
    pub confidence: f64,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub reinforcements: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlackboardEntry {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub topic: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub payload: Option<serde_json::Value>,
    #[serde(default)]
    pub written_by: String,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AssociationRow {
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub to: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub confidence: f64,
    #[serde(default)]
    pub at: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RecallTraceRow {
    #[serde(default)]
    pub record_id: String,
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub rank: i64,
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub session: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ParametricRegistryRow {
    #[serde(default)]
    pub record_id: String,
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub workspace: Option<String>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub model_id: String,
    #[serde(default)]
    pub model_name: Option<String>,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub base_model: Option<String>,
    #[serde(default)]
    pub training_method: Option<String>,
    #[serde(default)]
    pub dataset_ref: Option<String>,
    #[serde(default)]
    pub trained_at: Option<String>,
    #[serde(default)]
    pub repo_ref: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

pub use crate::repositories::common::RecallWeights;

/// Canonical ordering signal for recall results. Ported from the plugin
/// strategy so canonical and plugin ranking agree; the plugin keeps its own
/// default limit (10) while this contract pins 20.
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecallQuery {
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub workspace: String,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub query_text: String,
    #[serde(default)]
    pub query_vector: Vec<f32>,
    #[serde(default = "default_limit")]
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
    /// Ranking signal carried across the canonical/plugin conversion.
    #[serde(default)]
    pub order: RecallOrder,
}

fn default_limit() -> usize {
    20
}

fn default_graph_depth() -> u8 {
    1
}

impl Default for RecallQuery {
    fn default() -> Self {
        Self {
            owner: String::new(),
            workspace: String::new(),
            scope: None,
            project: String::new(),
            query_text: String::new(),
            query_vector: Vec::new(),
            limit: default_limit(),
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

impl RecallQuery {
    pub fn new(owner: &str, query_text: &str, query_vector: Vec<f32>) -> Self {
        Self {
            owner: owner.to_string(),
            query_text: query_text.to_string(),
            query_vector,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecallHit {
    #[serde(default)]
    pub record_id: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub score: f32,
    #[serde(default = "default_pillar")]
    pub pillar: String,
    #[serde(default = "default_category")]
    pub category: String,
    #[serde(default = "default_confidence")]
    pub confidence: f64,
    #[serde(default = "default_trust")]
    pub trust: f64,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub at: String,
    #[serde(default)]
    pub associations: Vec<String>,
    #[serde(default)]
    pub reinforcement: i64,
    #[serde(default = "default_salience")]
    pub salience: f64,
    #[serde(default)]
    pub success_count: i64,
    #[serde(default)]
    pub failure_count: i64,
    #[serde(default)]
    pub covers: Option<String>,
    #[serde(default)]
    pub about: Option<String>,
}

impl Default for RecallHit {
    fn default() -> Self {
        Self {
            record_id: String::new(),
            text: String::new(),
            score: 0.0,
            pillar: default_pillar(),
            category: default_category(),
            confidence: DEFAULT_CONFIDENCE,
            trust: DEFAULT_TRUST,
            source: String::new(),
            at: String::new(),
            associations: Vec::new(),
            reinforcement: 0,
            salience: DEFAULT_SALIENCE,
            success_count: 0,
            failure_count: 0,
            covers: None,
            about: None,
        }
    }
}

fn clean_record_key(raw: &str) -> String {
    let key = raw
        .split_once(':')
        .map(|(_, key)| key)
        .unwrap_or(raw)
        .trim_start_matches('\u{27e8}')
        .trim_end_matches('\u{27e9}')
        .trim_matches('`');
    key.to_string()
}

fn record_key(raw: Option<&serde_json::Value>) -> String {
    let Some(raw) = raw else {
        return String::new();
    };
    match raw {
        serde_json::Value::String(text) => clean_record_key(text),
        serde_json::Value::Object(map) => {
            let id = map
                .get("id")
                .map(|value| match value {
                    serde_json::Value::String(text) => text.clone(),
                    other => other.to_string(),
                })
                .unwrap_or_default();
            clean_record_key(&id)
        }
        other => clean_record_key(&other.to_string()),
    }
}

fn now() -> Datetime {
    Datetime::now()
}

fn parse_datetime(value: &str) -> SurrealResult<Datetime> {
    value.parse::<Datetime>().map_err(|error| {
        SurrealError::Record(format!("invalid RFC3339 datetime `{value}`: {error}"))
    })
}

fn parse_duration(value: &str) -> SurrealResult<Duration> {
    value
        .parse::<Duration>()
        .map_err(|error| SurrealError::Record(format!("invalid duration `{value}`: {error}")))
}

fn memory_id(record_id: &str) -> RecordId {
    RecordId::new(MEMORY_TABLE, record_id)
}

fn vector_id(record_id: &str) -> RecordId {
    RecordId::new("memory_vector", record_id)
}

fn session_id(id: &str) -> RecordId {
    RecordId::new(SESSION_TABLE, id)
}

fn default_memory_type(category: &str) -> &'static str {
    match category {
        "episodic" => "episodic",
        "context" => "working",
        "instructions" => "prospective",
        "procedural" => "procedural",
        "summary" => "summary",
        _ => "semantic",
    }
}

fn validate_request(req: &RememberRequest) -> SurrealResult<()> {
    if req.content.trim().is_empty() {
        return Err(SurrealError::Record(
            "memory content must not be empty".to_string(),
        ));
    }
    if req.owner.trim().is_empty() {
        return Err(SurrealError::Record(
            "the memory owner must be named".to_string(),
        ));
    }
    if !PILLARS.contains(&req.pillar.as_str()) {
        return Err(SurrealError::Record(format!(
            "unknown memory pillar `{}` (expected one of {})",
            req.pillar,
            PILLARS.join(", ")
        )));
    }
    if !CATEGORIES.contains(&req.category.as_str()) {
        return Err(SurrealError::Record(format!(
            "unknown memory category `{}` (expected one of {})",
            req.category,
            CATEGORIES.join(", ")
        )));
    }
    if let Some(memory_type) = req.memory_type.as_deref() {
        const MEMORY_TYPES: &[&str] = &[
            "working",
            "episodic",
            "semantic",
            "procedural",
            "prospective",
            "short_term",
            "long_term",
            "conversational",
            "summary",
            "goal",
            "task",
            "preference",
            "project",
            "workspace",
            "agent",
            "shared",
            "knowledge",
            "temporal",
            "event",
            "sensory",
            "parametric",
            "reflective",
            "note",
            "declarative",
        ];
        if !MEMORY_TYPES.contains(&memory_type) {
            return Err(SurrealError::Record(format!(
                "unknown memory type `{memory_type}`"
            )));
        }
    }
    for (name, weight) in [
        ("confidence", req.confidence),
        ("trust", req.trust),
        ("salience", req.salience),
    ] {
        if !weight.is_finite() || !(0.0..=1.0).contains(&weight) {
            return Err(SurrealError::Record(format!(
                "{name} must be a finite value in [0, 1], got {weight}"
            )));
        }
    }
    if let Some(embedding) = &req.embedding {
        if embedding.len() != EMBEDDING_DIMENSION || embedding.iter().any(|item| !item.is_finite())
        {
            return Err(SurrealError::Record(format!(
                "embedding must contain exactly {EMBEDDING_DIMENSION} finite values"
            )));
        }
    }
    if let Some(level) = req.level {
        if level < 0 {
            return Err(SurrealError::Record(format!(
                "summary level must be >= 0, got {level}"
            )));
        }
    }
    if let Some(spatial) = &req.spatial {
        validate_spatial(spatial)?;
    }
    Ok(())
}

fn trigger_when_value(json: Option<&serde_json::Value>) -> SurrealResult<Value> {
    let Some(json) = json else {
        return Ok(Value::None);
    };
    if let serde_json::Value::Object(map) = json {
        let mut object = Object::new();
        for (key, item) in map {
            if key == "at" {
                if let serde_json::Value::String(at) = item {
                    object.insert(key.as_str(), parse_datetime(at)?);
                    continue;
                }
            }
            object.insert(key.as_str(), value(item.clone()));
        }
        return Ok(Value::Object(object));
    }
    Ok(value(json.clone()))
}

/// Classification fields that identify how a substrate record is indexed.
struct RecordClass<'a> {
    category: &'a str,
    pillar: &'a str,
    state: &'a str,
    kind: &'a str,
}

fn record_body(
    record_id: &str,
    req: &RememberRequest,
    class: RecordClass<'_>,
    agent_id: Option<&str>,
    supersedes: Option<&str>,
    embedding: &[f32],
) -> SurrealResult<Object> {
    let RecordClass {
        category,
        pillar,
        state,
        kind,
    } = class;
    let timestamp = now();
    let memory_type = req
        .memory_type
        .as_deref()
        .unwrap_or_else(|| default_memory_type(category));
    let asserted_at = match &req.asserted_at {
        Some(asserted_at) => Some(parse_datetime(asserted_at)?),
        None => Some(timestamp),
    };
    let valid_from = match &req.valid_from {
        Some(valid_from) => Some(parse_datetime(valid_from)?),
        None => Some(timestamp),
    };
    let valid_until = match &req.valid_until {
        Some(valid_until) => Some(parse_datetime(valid_until)?),
        None => None,
    };
    let supersedes = supersedes.map(memory_id);
    let mut affect = Object::new();
    affect.insert("valence", 0.0f64);
    affect.insert("arousal", 0.0f64);
    affect.insert("label", "neutral");

    let mut body = Object::new();
    body.insert("record_id", value(record_id));
    body.insert("memory_type", value(memory_type));
    body.insert("kind", value(kind));
    body.insert("scope", value(req.scope.as_deref().unwrap_or("global")));
    body.insert("owner_id", value(req.owner.as_str()));
    body.insert("workspace", req.workspace.clone());
    body.insert("project", req.project.clone());
    body.insert("agent_id", optional(agent_id));
    body.insert("key", req.about.clone());
    body.insert("content", value(req.content.as_str()));
    body.insert("summary", optional(req.summary.as_deref()));
    body.insert("tags", value(req.tags.clone()));
    body.insert("source_kind", optional(req.source_kind.as_deref()));
    body.insert("source_ref", optional(req.source_ref.as_deref()));
    body.insert("confidence", value(req.confidence));
    body.insert("salience", value(req.salience));
    body.insert("importance", value(req.salience));
    body.insert("uncertainty", value((1.0 - req.confidence).clamp(0.0, 1.0)));
    body.insert("affect", affect);
    body.insert("state", value(state));
    let provenance: Vec<serde_json::Value> = req
        .source_kind
        .as_ref()
        .map(|kind| {
            vec![serde_json::json!({
                "kind": kind,
                "reference": req.source_ref,
                "observed_at": req.asserted_at,
                "note": serde_json::Value::Null,
            })]
        })
        .unwrap_or_default();
    body.insert("provenance", value(provenance));
    body.insert("valid_from", valid_from);
    body.insert("valid_to", Option::<Datetime>::None);
    body.insert("observed_at", Some(timestamp));
    body.insert("accessed_at", Option::<Datetime>::None);
    body.insert("access_count", 0i64);
    body.insert("success_count", 0i64);
    body.insert("failure_count", 0i64);
    body.insert("last_reinforced_at", Option::<Datetime>::None);
    body.insert("created_at", timestamp);
    body.insert("updated_at", timestamp);
    // Derive expires_at from the retention deadline: the consolidation expiry
    // sweep reads only expires_at, so substrate-written records that kept the
    // deadline solely in valid_until were never reclaimed (logic audit L4).
    // `NONE` is the absence SurrealDB accepts for `option<datetime>`; an
    // explicit `NULL` is rejected by the schema and made every substrate write
    // fail.
    body.insert(
        "expires_at",
        valid_until.map(Value::Datetime).unwrap_or(Value::None),
    );
    body.insert("content_hash", Option::<String>::None);
    body.insert("superseded_by", Option::<String>::None);
    body.insert("metadata", Option::<Object>::None);
    body.insert("pillar", value(pillar));
    body.insert("category", value(category));
    body.insert("trust", value(req.trust));
    body.insert("asserted_at", asserted_at);
    body.insert(
        "valid_until",
        valid_until.map(Value::Datetime).unwrap_or(Value::None),
    );
    body.insert("supersedes", supersedes);
    body.insert("source_span", optional(req.source_span.as_deref()));
    body.insert("predicate", optional(req.predicate.as_deref()));
    body.insert("object", optional(req.object.as_deref()));
    body.insert("about", optional(req.about.as_deref()));
    body.insert(
        "trigger_when",
        trigger_when_value(req.trigger_when.as_ref())?,
    );
    body.insert("steps", req.steps.clone());
    body.insert("level", req.level);
    body.insert("covers", optional(req.covers.as_deref()));
    let spatial = match &req.spatial {
        Some(spatial) => value(serde_json::to_value(spatial).map_err(|error| {
            SurrealError::Record(format!("cannot serialize the spatial payload: {error}"))
        })?),
        None => Value::None,
    };
    body.insert("spatial", spatial);
    let embedding: Vec<f64> = embedding.iter().map(|item| f64::from(*item)).collect();
    body.insert("embedding", embedding);
    Ok(body)
}

async fn write_record(
    substrate: &MemorySubstrate,
    req: &RememberRequest,
    category: &str,
    pillar: &str,
    state: &str,
    kind: &str,
    agent_id: Option<&str>,
    supersedes: Option<&str>,
) -> SurrealResult<String> {
    let record_id = uuid::Uuid::new_v4().to_string();
    let embedding: Vec<f32> = match &req.embedding {
        Some(embedding) => embedding.clone(),
        None => crate::support::HashingEmbedding::default().embed_sync(&req.content),
    };
    if embedding.len() != EMBEDDING_DIMENSION {
        return Err(SurrealError::Record(
            "the local embedder dimension does not match the SurrealDB index".to_string(),
        ));
    }
    let embedding_f64: Vec<f64> = embedding.iter().map(|item| f64::from(*item)).collect();
    let body = record_body(
        &record_id,
        req,
        RecordClass {
            category,
            pillar,
            state,
            kind,
        },
        agent_id,
        supersedes,
        &embedding,
    )?;
    let embedder = crate::support::HashingEmbedding::default();
    substrate
        .engine
        .execute_with(
            "BEGIN TRANSACTION; \
             UPSERT $item CONTENT $record; \
             UPSERT $vector SET record_id = $record_id, owner_id = $owner, scope = $scope, \
                 embedding = $embedding, embedding_dim = $dimension, \
                 embedding_model = $model, content_hash = NONE, updated_at = time::now(); \
             COMMIT TRANSACTION;",
            vec![
                ("item", value(memory_id(&record_id))),
                ("record", value(body)),
                ("vector", value(vector_id(&record_id))),
                ("record_id", value(record_id.clone())),
                ("owner", value(req.owner.as_str())),
                ("scope", value("global")),
                ("embedding", value(embedding_f64)),
                ("dimension", value(EMBEDDING_DIMENSION as i64)),
                ("model", value(embedder.model_name())),
            ],
        )
        .await?;
    Ok(record_id)
}

const RECORD_PROJECTION: &str = "record_id AS id, owner_id AS owner, workspace, project, \
     memory_type, kind, scope, key, content, summary, pillar, category, about, confidence, trust, salience, source_kind, \
     source_ref, provenance, source_span, tags, predicate, object, spatial, asserted_at, valid_from, \
     valid_until, supersedes, state, trigger_when, steps, success_count, \
     failure_count AS fail_count, level, covers, embedding, created_at, updated_at, expires_at";

const PARAMETRIC_PROJECTION: &str =
    "record_id, owner_id AS owner, workspace, project, model_id, model_name, provider, \
     version, base_model, training_method, dataset_ref, trained_at, repo_ref, notes, \
     created_at, updated_at";

fn decode_record(row: serde_json::Value) -> SurrealResult<MemoryRecord> {
    let mut record: MemoryRecord = serde_json::from_value(row)
        .map_err(|error| SurrealError::Query(format!("cannot decode a memory record: {error}")))?;
    record.supersedes = record.supersedes.take().map(|raw| clean_record_key(&raw));
    Ok(record)
}

fn decode_parametric(row: serde_json::Value) -> SurrealResult<ParametricRegistryRow> {
    serde_json::from_value(row).map_err(|error| {
        SurrealError::Query(format!("cannot decode a parametric registry row: {error}"))
    })
}

#[derive(Clone)]
pub struct MemorySubstrate {
    engine: Arc<SurrealEngine>,
}

/// Filters for listing canonical memory records.
#[derive(Debug, Clone, Default)]
pub struct RecordQuery<'a> {
    pub owner: &'a str,
    pub workspace: &'a str,
    pub project: &'a str,
    pub pillar: Option<&'a str>,
    pub category: Option<&'a str>,
    pub state: Option<&'a str>,
    pub about: Option<&'a str>,
    pub limit: usize,
}

impl MemorySubstrate {
    pub fn new(engine: SurrealEngine) -> Self {
        Self {
            engine: Arc::new(engine),
        }
    }

    pub fn from_arc(engine: Arc<SurrealEngine>) -> Self {
        Self { engine }
    }

    pub fn engine(&self) -> &SurrealEngine {
        &self.engine
    }

    pub fn shared_engine(&self) -> Arc<SurrealEngine> {
        Arc::clone(&self.engine)
    }

    pub async fn apply_schema(&self) -> SurrealResult<()> {
        for statement in phoenix_storage_schema::migrations::substrate_statements() {
            self.engine.execute(statement).await?;
        }
        Ok(())
    }

    pub async fn recall_at(
        &self,
        owner_id: &str,
        scope: &str,
        at_rfc3339: &str,
        limit: usize,
    ) -> SurrealResult<Vec<RecallHit>> {
        let at = chrono::DateTime::parse_from_rfc3339(at_rfc3339).map_err(|e| {
            SurrealError::Query(format!("invalid RFC3339 timestamp `{at_rfc3339}`: {e}"))
        })?;
        let at_dt = surrealdb::types::Datetime::from(at.with_timezone(&chrono::Utc));
        let capped = limit.clamp(1, 100) as u32;

        #[derive(serde::Deserialize, surrealdb::types::SurrealValue)]
        struct AtRow {
            record_id: String,
            content: String,
            #[serde(default)]
            pillar: Option<String>,
            #[serde(default)]
            category: Option<String>,
            #[serde(default)]
            confidence: Option<f64>,
            #[serde(default)]
            trust: Option<f64>,
            #[serde(default)]
            salience: Option<f64>,
            #[serde(default)]
            source_kind: Option<String>,
            #[serde(default)]
            created_at: Option<String>,
            #[serde(default)]
            about: Option<String>,
            #[serde(default)]
            covers: Option<String>,
        }

        let versioned: SurrealResult<Vec<AtRow>> = self
            .engine
            .query_with(
                "SELECT record_id, content, pillar, category, confidence, trust, salience, \
                        source_kind, <string> created_at AS created_at, about, covers \
                 FROM memory_item \
                 WHERE owner_id = $owner AND scope = $scope AND state != 'forgotten' \
                 LIMIT $limit VERSION $at;",
                vec![
                    ("owner", value(owner_id.to_string())),
                    ("scope", value(scope.to_string())),
                    ("at", value(at_dt)),
                    ("limit", value(capped)),
                ],
            )
            .await;

        let rows = match versioned {
            Ok(rows) => rows,
            Err(_) => self
                .engine
                .query_with(
                    "SELECT record_id, content, pillar, category, confidence, trust, salience, \
                                source_kind, <string> created_at AS created_at, about, covers \
                         FROM memory_item \
                         WHERE owner_id = $owner AND scope = $scope AND state != 'forgotten' \
                           AND (asserted_at = NONE OR asserted_at <= $at) \
                         ORDER BY created_at DESC LIMIT $limit;",
                    vec![
                        ("owner", value(owner_id.to_string())),
                        ("scope", value(scope.to_string())),
                        ("at", value(at_dt)),
                        ("limit", value(capped)),
                    ],
                )
                .await?,
        };

        Ok(rows
            .into_iter()
            .map(|r| RecallHit {
                record_id: r.record_id,
                text: r.content,
                score: r.confidence.unwrap_or(DEFAULT_CONFIDENCE) as f32,
                pillar: r.pillar.unwrap_or_else(default_pillar),
                category: r.category.unwrap_or_else(default_category),
                confidence: r.confidence.unwrap_or(DEFAULT_CONFIDENCE),
                trust: r.trust.unwrap_or(DEFAULT_TRUST),
                source: r.source_kind.unwrap_or_else(|| "unknown".into()),
                at: r.created_at.unwrap_or_default(),
                associations: Vec::new(),
                reinforcement: 0,
                salience: r.salience.unwrap_or(DEFAULT_SALIENCE),
                success_count: 0,
                failure_count: 0,
                covers: r.covers,
                about: r.about,
            })
            .collect())
    }

    pub async fn recall_deep_context(
        &self,
        owner_id: &str,
        record_id_str: &str,
        max_depth: u8,
    ) -> SurrealResult<Vec<String>> {
        let depth = max_depth.clamp(1, 5);
        let root = memory_id(record_id_str);
        let active_filter =
            "state = 'active' AND (valid_until IS NONE OR valid_until > time::now())";
        let sql = format!(
            "SELECT VALUE ->linked_to{{1..{depth}}}->(memory_item WHERE owner_id = $owner AND {active_filter}).content \
             FROM $root WHERE owner_id = $owner AND {active_filter};"
        );
        let rows: Vec<Vec<String>> = self
            .engine
            .query_with(
                &sql,
                vec![
                    ("root", value(root)),
                    ("owner", value(owner_id.to_string())),
                ],
            )
            .await?;
        Ok(rows.into_iter().flatten().collect())
    }

    pub async fn shortest_memory_path(
        &self,
        owner_id: &str,
        from_record_id: &str,
        to_record_id: &str,
    ) -> SurrealResult<Vec<String>> {
        let start = memory_id(from_record_id);
        let target = memory_id(to_record_id);
        let active_filter =
            "state = 'active' AND (valid_until IS NONE OR valid_until > time::now())";
        let statement = format!(
            "SELECT VALUE ->linked_to{{..+shortest=$target}}->(memory_item WHERE owner_id = $owner AND {active_filter}).record_id \
             FROM $start WHERE owner_id = $owner AND {active_filter};"
        );
        let rows: Vec<Vec<String>> = self
            .engine
            .query_with(
                &statement,
                vec![
                    ("start", value(start)),
                    ("target", value(target)),
                    ("owner", value(owner_id.to_string())),
                ],
            )
            .await?;
        Ok(rows.into_iter().flatten().collect())
    }

    pub async fn remember(&self, req: &RememberRequest) -> SurrealResult<String> {
        validate_request(req)?;
        let (category, state) = if req.confidence < CALIBRATION_FLOOR {
            ("uncertainty", "uncertain")
        } else {
            (req.category.as_str(), "active")
        };
        write_record(
            self,
            req,
            category,
            &req.pillar,
            state,
            req.memory_type
                .as_deref()
                .unwrap_or_else(|| default_memory_type(category)),
            None,
            None,
        )
        .await
    }

    pub async fn remember_compat_row(
        &self,
        owner: &str,
        row: &crate::MemoryRow,
    ) -> SurrealResult<()> {
        if owner.trim().is_empty() || row.id.trim().is_empty() || row.content.trim().is_empty() {
            return Err(SurrealError::Record(
                "compatibility memory write requires owner, id, and content".into(),
            ));
        }
        let memory_type = row.kind.as_str();
        let category = match memory_type {
            "working" | "short_term" | "sensory" => "context",
            "episodic" | "conversational" | "temporal" | "event" => "episodic",
            "procedural" => "procedural",
            "prospective" | "goal" | "task" => "instructions",
            "summary" => "summary",
            _ => "knowledge",
        };
        let pillar = if row
            .tags
            .split(',')
            .any(|tag| tag.trim() == "pillar:authoritative")
        {
            "authoritative"
        } else {
            "experiential"
        };
        let provenance: Vec<serde_json::Value> = match row.provenance.as_deref() {
            Some(raw) => serde_json::from_str::<serde_json::Value>(raw)
                .ok()
                .and_then(|value| value.get("sources").cloned().or(Some(value)))
                .and_then(|value| serde_json::from_value(value).ok())
                .unwrap_or_default(),
            None => row
                .source_kind
                .as_ref()
                .map(|kind| vec![serde_json::json!({"kind":kind})])
                .unwrap_or_default(),
        };
        let mut body = Object::new();
        body.insert("record_id", value(row.id.as_str()));
        body.insert("memory_type", value(memory_type));
        body.insert("kind", value(memory_type));
        body.insert("scope", value(row.scope.as_str()));
        body.insert("owner_id", value(owner));
        body.insert("workspace", row.workspace.clone());
        body.insert("project", Option::<String>::None);
        body.insert("agent_id", optional(row.agent_id.as_deref()));
        body.insert("key", row.memory_key.clone());
        body.insert("content", value(row.content.as_str()));
        body.insert("summary", row.summary.clone());
        body.insert(
            "tags",
            value(
                row.tags
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect::<Vec<_>>(),
            ),
        );
        body.insert("source_kind", row.source_kind.clone());
        body.insert("source_ref", row.source_ref.clone());
        body.insert("confidence", value(row.confidence));
        body.insert("salience", value(row.salience));
        body.insert("importance", value(row.importance));
        body.insert("uncertainty", value(row.uncertainty));
        let mut affect = Object::new();
        affect.insert("valence", row.affect_valence);
        affect.insert("arousal", row.affect_arousal);
        affect.insert("label", "neutral");
        body.insert("affect", affect);
        body.insert("state", value(row.state.as_deref().unwrap_or("active")));
        body.insert("provenance", value(provenance));
        body.insert(
            "valid_from",
            row.valid_from.as_deref().map(parse_datetime).transpose()?,
        );
        body.insert(
            "valid_to",
            row.valid_to.as_deref().map(parse_datetime).transpose()?,
        );
        body.insert(
            "observed_at",
            row.observed_at.as_deref().map(parse_datetime).transpose()?,
        );
        body.insert(
            "accessed_at",
            row.accessed_at.as_deref().map(parse_datetime).transpose()?,
        );
        body.insert("access_count", value(row.access_count));
        body.insert("success_count", value(row.success_count));
        body.insert("failure_count", value(row.failure_count));
        body.insert(
            "last_reinforced_at",
            row.last_reinforced_at
                .as_deref()
                .map(parse_datetime)
                .transpose()?,
        );
        body.insert("created_at", value(parse_datetime(&row.created_at)?));
        body.insert("updated_at", value(parse_datetime(&row.updated_at)?));
        body.insert(
            "expires_at",
            row.expires_at.as_deref().map(parse_datetime).transpose()?,
        );
        body.insert("content_hash", row.content_hash.clone());
        body.insert("superseded_by", row.superseded_by.clone());
        body.insert("metadata", Option::<Object>::None);
        body.insert("pillar", value(pillar));
        body.insert("category", value(category));
        body.insert("trust", value(row.confidence));
        body.insert(
            "asserted_at",
            row.observed_at.as_deref().map(parse_datetime).transpose()?,
        );
        body.insert(
            "valid_until",
            row.valid_to.as_deref().map(parse_datetime).transpose()?,
        );
        body.insert("supersedes", Option::<RecordId>::None);
        body.insert("source_span", value(row.content.as_str()));
        body.insert("predicate", Option::<String>::None);
        body.insert("object", Option::<String>::None);
        body.insert("spatial", Value::None);
        body.insert("trigger_when", Value::None);
        body.insert("steps", Value::None);
        body.insert("level", Option::<i64>::None);
        body.insert("covers", Option::<String>::None);
        body.insert("embedding", Value::None);
        self.engine
            .execute_with(
                "UPSERT $id CONTENT $record;",
                vec![("id", value(memory_id(&row.id))), ("record", value(body))],
            )
            .await
    }

    pub async fn replace_working_context(
        &self,
        owner: &str,
        thread_id: &str,
        request: &RememberRequest,
    ) -> SurrealResult<String> {
        let owner = owner.trim();
        let thread_id = thread_id.trim();
        if owner.is_empty() || thread_id.is_empty() {
            return Err(SurrealError::Record(
                "working context requires a non-blank owner and thread id".to_string(),
            ));
        }
        if request.owner.trim() != owner {
            return Err(SurrealError::Record(
                "working context request owner does not match the owner scope".to_string(),
            ));
        }

        let mut next = request.clone();
        next.category = "context".to_string();
        next.about = Some(thread_id.to_string());
        next.source_kind.get_or_insert_with(|| "turn".to_string());
        validate_request(&next)?;
        if next.confidence < CALIBRATION_FLOOR {
            return self.remember(&next).await;
        }

        let owner = owner.to_string();
        let thread_id = thread_id.to_string();
        let record_id = uuid::Uuid::new_v4().to_string();
        let embedding = next.embedding.clone().unwrap_or_else(|| {
            crate::support::HashingEmbedding::default().embed_sync(&next.content)
        });
        if embedding.len() != EMBEDDING_DIMENSION {
            return Err(SurrealError::Record(
                "the local embedder dimension does not match the SurrealDB index".to_string(),
            ));
        }
        let embedding_f64: Vec<f64> = embedding.iter().map(|item| f64::from(*item)).collect();
        let model = crate::support::HashingEmbedding::default()
            .model_name()
            .to_string();
        self.engine
            .transaction(move |transaction| {
                Box::pin(async move {
                    #[derive(Debug, Deserialize, SurrealValue)]
                    struct ActiveContextId {
                        #[serde(default)]
                        record_id: String,
                    }

                    let mut response = transaction
                        .query(
                            "SELECT record_id FROM memory_item \
                             WHERE owner_id = $owner AND category = 'context' \
                               AND about = $thread AND state = 'active' \
                             ORDER BY created_at DESC LIMIT 256;",
                        )
                        .bind(("owner", value(owner.clone())))
                        .bind(("thread", value(thread_id.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!(
                                "cannot read active working context: {error}"
                            ))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!(
                                "cannot read active working context: {error}"
                            ))
                        })?;
                    let active: Vec<ActiveContextId> = response.take(0).map_err(|error| {
                        SurrealError::Query(format!(
                            "cannot decode active working context: {error}"
                        ))
                    })?;
                    let previous = active.first().map(|record| record.record_id.as_str());
                    let body = record_body(
                        &record_id,
                        &next,
                        RecordClass {
                            category: "context",
                            pillar: &next.pillar,
                            state: "active",
                            kind: default_memory_type("context"),
                        },
                        None,
                        previous,
                        &embedding,
                    )?;
                    transaction
                        .query(
                            "UPDATE memory_item \
                             SET state = 'superseded', valid_until = time::now(), \
                                 superseded_by = $new, updated_at = time::now() \
                             WHERE owner_id = $owner AND category = 'context' \
                               AND about = $thread AND state = 'active';",
                        )
                        .bind(("owner", value(owner.clone())))
                        .bind(("thread", value(thread_id.clone())))
                        .bind(("new", value(record_id.clone())))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!(
                                "cannot supersede working context: {error}"
                            ))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!(
                                "cannot supersede working context: {error}"
                            ))
                        })?;
                    transaction
                        .query(
                            "UPSERT $item CONTENT $record; \
                             UPSERT $vector SET record_id = $record_id, owner_id = $owner, \
                                 scope = 'global', embedding = $embedding, \
                                 embedding_dim = $dimension, embedding_model = $model, \
                                 content_hash = NONE, updated_at = time::now();",
                        )
                        .bind(("item", value(memory_id(&record_id))))
                        .bind(("record", value(body)))
                        .bind(("vector", value(vector_id(&record_id))))
                        .bind(("record_id", value(record_id.clone())))
                        .bind(("owner", value(owner)))
                        .bind(("embedding", value(embedding_f64)))
                        .bind(("dimension", value(EMBEDDING_DIMENSION as i64)))
                        .bind(("model", value(model)))
                        .await
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot write working context: {error}"))
                        })?
                        .check()
                        .map_err(|error| {
                            SurrealError::Query(format!("cannot write working context: {error}"))
                        })?;
                    Ok(record_id)
                })
            })
            .await
    }

    pub async fn latest_working_context(
        &self,
        owner: &str,
        thread_id: &str,
    ) -> SurrealResult<Option<MemoryRecord>> {
        if owner.trim().is_empty() || thread_id.trim().is_empty() {
            return Err(SurrealError::Record(
                "working context lookup requires a non-blank owner and thread id".to_string(),
            ));
        }
        let statement = format!(
            "SELECT {RECORD_PROJECTION} FROM memory_item \\
             WHERE owner_id = $owner AND category = 'context' AND about = $thread \\
               AND state = 'active' AND (valid_until IS NONE OR valid_until > time::now()) \\
             ORDER BY created_at DESC LIMIT 1;"
        );
        let rows: Vec<serde_json::Value> = self
            .engine
            .query_with(
                &statement,
                vec![("owner", value(owner)), ("thread", value(thread_id))],
            )
            .await?;
        rows.into_iter().next().map(decode_record).transpose()
    }

    pub async fn reconcile(
        &self,
        new: &RememberRequest,
        existing_id: &str,
    ) -> SurrealResult<ReconcileOutcome> {
        validate_request(new)?;
        let existing = self
            .get_record(&new.owner, existing_id)
            .await?
            .ok_or_else(|| SurrealError::Record(format!("memory `{existing_id}` was not found")))?;
        if existing.state != "active" {
            return Err(SurrealError::Record(format!(
                "memory `{existing_id}` is `{}` and cannot be reconciled; only active records \
                 reconcile",
                existing.state
            )));
        }

        if new.confidence < CALIBRATION_FLOOR {
            let record_id = self.remember(new).await?;
            return Ok(ReconcileOutcome {
                mode: ReconcileMode::Gated,
                new_record_id: record_id,
                uncertainty_record_id: None,
                superseded_record_id: None,
            });
        }

        let authoritative_vs_experiential =
            existing.pillar == "authoritative" && new.pillar == "experiential";
        if authoritative_vs_experiential {
            let new_record_id = self.remember(new).await?;
            let link_request = RememberRequest {
                owner: new.owner.clone(),
                content: format!(
                    "uncertainty: `{}` conflicts with the authoritative record `{}`",
                    new.content, existing.id
                ),
                pillar: "experiential".to_string(),
                category: "uncertainty".to_string(),
                about: new.about.clone().or_else(|| existing.about.clone()),
                source_kind: Some(RECONCILIATION_SOURCE.to_string()),
                source_ref: Some(existing.id.clone()),
                confidence: new.confidence,
                trust: new.trust,
                workspace: new.workspace.clone(),
                project: new.project.clone(),
                ..RememberRequest::default()
            };
            let uncertainty_id = write_record(
                self,
                &link_request,
                "uncertainty",
                "experiential",
                "uncertain",
                default_memory_type("uncertainty"),
                None,
                None,
            )
            .await?;
            for target in [&new_record_id, &existing.id] {
                self.engine
                    .execute_with(
                        "RELATE $from->uncertain_about->$to \
                         SET owner_id = $owner, scope = $scope, created_at = time::now();",
                        vec![
                            ("from", value(memory_id(&uncertainty_id))),
                            ("to", value(memory_id(target))),
                            ("owner", value(new.owner.as_str())),
                            ("scope", value("global")),
                        ],
                    )
                    .await?;
            }
            Ok(ReconcileOutcome {
                mode: ReconcileMode::Uncertainty,
                new_record_id,
                uncertainty_record_id: Some(uncertainty_id),
                superseded_record_id: None,
            })
        } else {
            let new_record_id = write_record(
                self,
                new,
                &new.category,
                &new.pillar,
                "active",
                default_memory_type(&new.category),
                None,
                Some(&existing.id),
            )
            .await?;
            self.close_superseded(&existing.id, &new.owner, &new_record_id)
                .await?;
            Ok(ReconcileOutcome {
                mode: ReconcileMode::Superseded,
                new_record_id,
                uncertainty_record_id: None,
                superseded_record_id: Some(existing.id),
            })
        }
    }

    pub async fn supersede(
        &self,
        old_id: &str,
        new: &RememberRequest,
    ) -> SurrealResult<SupersedeOutcome> {
        validate_request(new)?;
        let old = self
            .get_record(&new.owner, old_id)
            .await?
            .ok_or_else(|| SurrealError::Record(format!("memory `{old_id}` was not found")))?;
        if old.state != "active" {
            return Err(SurrealError::Record(format!(
                "memory `{old_id}` is `{}` and cannot be superseded; only active records \
                 supersede",
                old.state
            )));
        }
        let gated = new.confidence < CALIBRATION_FLOOR;
        let (category, state) = if gated {
            ("uncertainty", "uncertain")
        } else {
            (new.category.as_str(), "active")
        };
        let new_record_id = write_record(
            self,
            new,
            category,
            &new.pillar,
            state,
            default_memory_type(category),
            None,
            Some(&old.id),
        )
        .await?;
        if gated {
            return Ok(SupersedeOutcome {
                new_record_id,
                gated: true,
                chained: false,
            });
        }
        self.close_superseded(&old.id, &new.owner, &new_record_id)
            .await?;
        Ok(SupersedeOutcome {
            new_record_id,
            gated: false,
            chained: true,
        })
    }

    async fn close_superseded(
        &self,
        old_id: &str,
        owner: &str,
        new_record_id: &str,
    ) -> SurrealResult<()> {
        let touched: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "UPDATE memory_item \
                 SET state = 'superseded', valid_until = time::now(), superseded_by = $new, \
                     updated_at = time::now() \
                 WHERE record_id = $rid AND owner_id = $owner AND state = 'active' RETURN AFTER;",
                vec![
                    ("rid", value(old_id)),
                    ("owner", value(owner)),
                    ("new", value(new_record_id)),
                ],
            )
            .await?;
        if touched.is_empty() {
            return Err(SurrealError::Record(format!(
                "memory `{old_id}` changed state concurrently and was not superseded"
            )));
        }
        Ok(())
    }

    pub async fn corroborate(
        &self,
        owner: &str,
        record_id: &str,
        by_agent: &str,
    ) -> SurrealResult<String> {
        if by_agent.trim().is_empty() {
            return Err(SurrealError::Record(
                "the corroborating agent must be named".to_string(),
            ));
        }
        let target = self
            .get_record(owner, record_id)
            .await?
            .ok_or_else(|| SurrealError::Record(format!("memory `{record_id}` was not found")))?;
        if target.state != "active" {
            return Err(SurrealError::Record(format!(
                "memory `{record_id}` is `{}` and cannot be corroborated; only active records \
                 corroborate",
                target.state
            )));
        }
        let req = RememberRequest {
            owner: owner.to_string(),
            content: target.content.clone(),
            pillar: "experiential".to_string(),
            category: target.category.clone(),
            about: target.about.clone(),
            source_kind: Some(CORROBORATION_SOURCE.to_string()),
            source_ref: Some(target.id.clone()),
            source_span: target.source_span.clone(),
            confidence: target.confidence.clamp(0.0, 1.0),
            trust: target.trust.clamp(0.0, 1.0),
            salience: target.salience.clamp(0.0, 1.0),
            ..RememberRequest::default()
        };
        let provenance_id = write_record(
            self,
            &req,
            &target.category,
            "experiential",
            "active",
            CORROBORATION_KIND,
            Some(by_agent),
            None,
        )
        .await?;
        self.engine
            .execute_with(
                "RELATE $from->corroborated_by->$to \
                 SET by_agent = $by, at = time::now(), owner_id = $owner, scope = $scope;",
                vec![
                    ("from", value(memory_id(&provenance_id))),
                    ("to", value(memory_id(&target.id))),
                    ("by", value(by_agent)),
                    ("owner", value(owner)),
                    ("scope", value("global")),
                ],
            )
            .await?;
        Ok(provenance_id)
    }

    pub async fn corroboration_count(&self, owner: &str, record_id: &str) -> SurrealResult<i64> {
        let agents: Vec<String> = self
            .engine
            .query_with(
                "SELECT VALUE by_agent FROM corroborated_by \
                 WHERE out = $target AND owner_id = $owner;",
                vec![
                    ("target", value(memory_id(record_id))),
                    ("owner", value(owner)),
                ],
            )
            .await?;
        let distinct: std::collections::HashSet<String> = agents.into_iter().collect();
        Ok(distinct.len() as i64)
    }

    pub async fn promote_if_corroborated(
        &self,
        owner: &str,
        record_id: &str,
        threshold: i64,
    ) -> SurrealResult<bool> {
        let count = self.corroboration_count(owner, record_id).await?;
        if count < threshold {
            return Ok(false);
        }
        let promoted: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "UPDATE memory_item SET pillar = 'authoritative', updated_at = time::now() \
                 WHERE record_id = $rid AND owner_id = $owner AND state = 'active' RETURN AFTER;",
                vec![("rid", value(record_id)), ("owner", value(owner))],
            )
            .await?;
        Ok(!promoted.is_empty())
    }

    pub async fn associate(
        &self,
        owner: &str,
        from_id: &str,
        to_id: &str,
        kind: &str,
    ) -> SurrealResult<()> {
        if !ASSOCIATION_KINDS.contains(&kind) {
            return Err(SurrealError::Record(format!(
                "unknown association kind `{kind}` (expected one of {})",
                ASSOCIATION_KINDS.join(", ")
            )));
        }
        let from = self
            .get_record(owner, from_id)
            .await?
            .ok_or_else(|| SurrealError::Record(format!("memory `{from_id}` was not found")))?;
        let to = self
            .get_record(owner, to_id)
            .await?
            .ok_or_else(|| SurrealError::Record(format!("memory `{to_id}` was not found")))?;
        if from.owner != to.owner {
            return Err(SurrealError::Record(
                "association edges must stay within one owner".to_string(),
            ));
        }
        self.engine
            .execute_with(
                "RELATE $from->linked_to->$to \
                 SET kind = $kind, confidence = $confidence, at = time::now(), \
                     owner_id = $owner, scope = $scope;",
                vec![
                    ("from", value(memory_id(from_id))),
                    ("to", value(memory_id(to_id))),
                    ("kind", value(kind)),
                    ("confidence", value(0.7f64)),
                    ("owner", value(owner)),
                    ("scope", value("global")),
                ],
            )
            .await
    }

    pub async fn trace_recall(
        &self,
        owner: &str,
        record_id: &str,
        session: Option<&str>,
        query: &str,
        rank: usize,
    ) -> SurrealResult<String> {
        let session = session
            .map(str::to_string)
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        self.engine
            .execute_with(
                "RELATE $session_record->recalled->$item \
                 SET at = time::now(), query = $query, rank = $rank, owner_id = $owner;",
                vec![
                    ("session_record", value(session_id(&session))),
                    ("item", value(memory_id(record_id))),
                    ("query", value(query)),
                    ("rank", value(rank as i64)),
                    ("owner", value(owner)),
                ],
            )
            .await?;
        Ok(session)
    }

    pub async fn reinforcement(
        &self,
        owner: &str,
        record_id: &str,
        window: &str,
    ) -> SurrealResult<i64> {
        let window = parse_duration(window)?;
        #[derive(Debug, Deserialize)]
        struct CountRow {
            #[serde(default)]
            total: Option<i64>,
        }
        let rows: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "SELECT count() AS total FROM recalled \
                 WHERE out = $item AND owner_id = $owner AND at > time::now() - $window \
                 GROUP ALL;",
                vec![
                    ("item", value(memory_id(record_id))),
                    ("owner", value(owner)),
                    ("window", value(window)),
                ],
            )
            .await?;
        let total = rows
            .first()
            .and_then(|row| serde_json::from_value::<CountRow>(row.clone()).ok())
            .and_then(|row| row.total)
            .unwrap_or(0);
        Ok(total)
    }

    pub async fn forget(&self, owner: &str, record_id: &str) -> SurrealResult<bool> {
        let forgotten: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "UPDATE memory_item \
                 SET state = 'forgotten', valid_until = time::now(), updated_at = time::now() \
                 WHERE record_id = $rid AND owner_id = $owner AND state != 'forgotten' \
                 RETURN AFTER;",
                vec![("rid", value(record_id)), ("owner", value(owner))],
            )
            .await?;
        Ok(!forgotten.is_empty())
    }

    pub async fn stale(
        &self,
        owner: &str,
        older_than: &str,
        min_reinforcement: i64,
    ) -> SurrealResult<Vec<StaleRecord>> {
        let older_than = parse_datetime(older_than)?;
        let window = parse_duration(DEFAULT_REINFORCEMENT_WINDOW)?;

        #[derive(Debug, Deserialize)]
        struct StaleCandidate {
            #[serde(default)]
            id: Option<String>,
            #[serde(default)]
            pillar: Option<String>,
            #[serde(default)]
            category: Option<String>,
            #[serde(default)]
            confidence: Option<f64>,
            #[serde(default)]
            created_at: Option<String>,
        }
        #[derive(Debug, Deserialize)]
        struct StaleTrace {
            #[serde(default)]
            record_id: Option<String>,
        }
        #[derive(Debug, Deserialize)]
        struct StaleEnvelope {
            #[serde(default)]
            candidates: Vec<StaleCandidate>,
            #[serde(default)]
            recent: Vec<StaleTrace>,
        }

        let statement = format!(
            "LET $cands = (SELECT {RECORD_PROJECTION} FROM memory_item \
             WHERE owner_id = $owner AND state = 'active' AND created_at < $older_than \
             LIMIT {SCAN_LIMIT}); \
             LET $recent = (SELECT out.record_id AS record_id FROM {recalled} \
             WHERE owner_id = $owner AND at > time::now() - $window LIMIT {SCAN_LIMIT}); \
             RETURN {{ candidates: $cands, recent: $recent }};",
            recalled = MEMORY_RECALLED_EDGE_TABLE,
        );
        let probed: Vec<serde_json::Value> = self
            .engine
            .query_with_at(
                &statement,
                vec![
                    ("owner", value(owner)),
                    ("older_than", value(older_than)),
                    ("window", value(window)),
                ],
                2,
            )
            .await?;
        let envelope = probed
            .first()
            .cloned()
            .map(|value| {
                serde_json::from_value::<StaleEnvelope>(value).map_err(|error| {
                    SurrealError::Query(format!("cannot decode the stale listing: {error}"))
                })
            })
            .transpose()?
            .ok_or_else(|| {
                SurrealError::Query("the stale records statement returned no result".into())
            })?;

        let mut reinforcements: HashMap<String, i64> = HashMap::new();
        for trace in envelope.recent {
            if let Some(record_id) = trace.record_id {
                *reinforcements.entry(record_id).or_insert(0) += 1;
            }
        }
        Ok(envelope
            .candidates
            .into_iter()
            .filter_map(|candidate| {
                let record_id = candidate.id?;
                let count = reinforcements.get(&record_id).copied().unwrap_or(0);
                if count >= min_reinforcement {
                    return None;
                }
                Some(StaleRecord {
                    record_id: record_id.clone(),
                    pillar: candidate.pillar.unwrap_or_else(default_pillar),
                    category: candidate.category.unwrap_or_else(default_category),
                    confidence: candidate.confidence.unwrap_or_else(default_confidence),
                    created_at: candidate.created_at,
                    reinforcements: count,
                })
            })
            .collect())
    }

    pub async fn upsert_parametric_registry(
        &self,
        row: &ParametricRegistryRow,
    ) -> SurrealResult<String> {
        if row.owner.trim().is_empty() {
            return Err(SurrealError::Record(
                "the parametric registry row must name an owner".to_string(),
            ));
        }
        if row.model_id.trim().is_empty() {
            return Err(SurrealError::Record(
                "the parametric registry row must name a model id".to_string(),
            ));
        }
        let record_id = if row.record_id.trim().is_empty() {
            uuid::Uuid::new_v4().to_string()
        } else {
            row.record_id.clone()
        };
        let timestamp = now();
        let created_at = match &row.created_at {
            Some(created_at) => Some(parse_datetime(created_at)?),
            None => Some(timestamp),
        };
        let trained_at = match &row.trained_at {
            Some(trained_at) => Some(parse_datetime(trained_at)?),
            None => None,
        };
        let mut body = Object::new();
        body.insert("record_id", value(record_id.as_str()));
        body.insert("owner_id", value(row.owner.as_str()));
        body.insert("scope", value("global"));
        body.insert("workspace", row.workspace.clone());
        body.insert("project", row.project.clone());
        body.insert("model_id", value(row.model_id.as_str()));
        body.insert("model_name", optional(row.model_name.as_deref()));
        body.insert("provider", optional(row.provider.as_deref()));
        body.insert("version", optional(row.version.as_deref()));
        body.insert("base_model", optional(row.base_model.as_deref()));
        body.insert("training_method", optional(row.training_method.as_deref()));
        body.insert("dataset_ref", optional(row.dataset_ref.as_deref()));
        body.insert("trained_at", trained_at);
        body.insert("repo_ref", optional(row.repo_ref.as_deref()));
        body.insert("notes", optional(row.notes.as_deref()));
        body.insert("created_at", created_at);
        body.insert("updated_at", timestamp);
        self.engine
            .execute_with(
                "UPSERT $item CONTENT $body;",
                vec![
                    (
                        "item",
                        value(RecordId::new(
                            MEMORY_PARAMETRIC_REGISTRY_TABLE,
                            record_id.as_str(),
                        )),
                    ),
                    ("body", value(body)),
                ],
            )
            .await?;
        Ok(record_id)
    }

    pub async fn get_parametric_registry(
        &self,
        owner: &str,
        record_id: &str,
    ) -> SurrealResult<Option<ParametricRegistryRow>> {
        let statement = format!(
            "SELECT {PARAMETRIC_PROJECTION} FROM {table} \
             WHERE record_id = $rid AND owner_id = $owner LIMIT 1;",
            table = MEMORY_PARAMETRIC_REGISTRY_TABLE,
        );
        let rows: Vec<serde_json::Value> = self
            .engine
            .query_with(
                &statement,
                vec![("rid", value(record_id)), ("owner", value(owner))],
            )
            .await?;
        rows.into_iter().next().map(decode_parametric).transpose()
    }

    pub async fn list_parametric_registry(
        &self,
        owner: &str,
        limit: usize,
    ) -> SurrealResult<Vec<ParametricRegistryRow>> {
        let statement = format!(
            "SELECT {PARAMETRIC_PROJECTION} FROM {table} \
             WHERE owner_id = $owner ORDER BY created_at DESC LIMIT {limit};",
            table = MEMORY_PARAMETRIC_REGISTRY_TABLE,
        );
        let rows: Vec<serde_json::Value> = self
            .engine
            .query_with(&statement, vec![("owner", value(owner))])
            .await?;
        rows.into_iter().map(decode_parametric).collect()
    }

    pub async fn delete_parametric_registry(
        &self,
        owner: &str,
        record_id: &str,
    ) -> SurrealResult<bool> {
        let statement = format!(
            "DELETE {table} WHERE record_id = $rid AND owner_id = $owner RETURN BEFORE;",
            table = MEMORY_PARAMETRIC_REGISTRY_TABLE,
        );
        let deleted: Vec<serde_json::Value> = self
            .engine
            .query_with(
                &statement,
                vec![("rid", value(record_id)), ("owner", value(owner))],
            )
            .await?;
        Ok(!deleted.is_empty())
    }

    pub async fn recall_hybrid(&self, query: &RecallQuery) -> SurrealResult<Vec<RecallHit>> {
        if query.owner.trim().is_empty() {
            return Err(SurrealError::Record(
                "the recall owner must be named".to_string(),
            ));
        }
        let query_text = query.query_text.trim().to_string();
        let has_text = !query_text.is_empty();
        let has_vector = !query.query_vector.is_empty();
        if !has_text && !has_vector {
            return Err(SurrealError::Record(
                "the recall needs a query_text, a query_vector, or both".to_string(),
            ));
        }
        if has_vector
            && (query.query_vector.len() != EMBEDDING_DIMENSION
                || query.query_vector.iter().any(|item| !item.is_finite()))
        {
            return Err(SurrealError::Record(format!(
                "query embedding must contain exactly {EMBEDDING_DIMENSION} finite values"
            )));
        }
        let limit = query.limit.clamp(1, 256);
        let pool = limit.saturating_mul(4).clamp(64, 512) as i64;
        let graph_depth = query.graph_depth.clamp(1, 3);
        let window = parse_duration(DEFAULT_REINFORCEMENT_WINDOW)?;
        let embedding: Vec<f64> = query
            .query_vector
            .iter()
            .map(|item| f64::from(*item))
            .collect();

        let state_filter = if query.include_uncertain {
            "state IN ['active', 'uncertain']"
        } else {
            "state = 'active' AND (category IS NONE OR category != 'uncertainty')"
        };
        let scope_filter = if query.scope.as_deref().is_some_and(|v| !v.trim().is_empty()) {
            "AND scope = $scope"
        } else {
            ""
        };
        let filters = format!(
            "owner_id = $owner AND {state_filter} {scope_filter} \
             AND ($workspace = NONE OR workspace = $workspace) \
             AND ($project = NONE OR project = $project) \
             AND ($category = NONE OR category = $category) \
             AND ($about = NONE OR about = $about) \
             AND ($valid_from = NONE OR valid_from <= $valid_from) \
             AND ($valid_until = NONE OR valid_until >= $valid_from) \
             AND (valid_until IS NONE OR valid_until > time::now()) \
             AND confidence >= $minimum_confidence \
             AND (kind IS NONE OR kind != $corroboration_kind)"
        );

        // Collect every node within `graph_depth`, not only those at exactly
        // that depth. `+collect` keeps intermediate hops as well.
        let assoc_hops = format!("@.{{1..{graph_depth}+collect}}(<->linked_to<->memory_item)");
        let rel_hops = format!("@.{{1..{graph_depth}+collect}}(<->memory_rel<->memory_item)");

        let mut statement = String::new();
        if has_text {
            statement.push_str(&format!(
                "LET $lex = ( \
                    SELECT record_id AS id, search::score(0) AS bm25 \
                    FROM memory_item \
                    WHERE {filters} AND content @0@ $q \
                    ORDER BY bm25 DESC LIMIT $pool \
                );\n"
            ));
        }
        if has_vector {
            statement.push_str(&format!(
                "LET $vec = ( \
                    SELECT record_id AS id, \
                           vector::similarity::cosine(embedding, $qv) AS similarity, \
                           vector::distance::knn() AS distance \
                    FROM memory_item \
                    WHERE {filters} AND embedding <|{KNN_CANDIDATES},{KNN_EF}|> $qv \
                    ORDER BY distance LIMIT $pool \
                );\n"
            ));
        }
        match (has_text, has_vector) {
            (true, true) => statement
                .push_str("LET $ids = array::distinct(array::concat($lex.*.id, $vec.*.id));\n"),
            (true, false) => statement.push_str("LET $ids = array::distinct($lex.*.id);\n"),
            (false, true) => statement.push_str("LET $ids = array::distinct($vec.*.id);\n"),
            (false, false) => unreachable!("validated above"),
        }
        statement.push_str(&format!(
            "LET $records = ( \
                SELECT record_id, content, summary, pillar, category, confidence, trust, \
                       salience, success_count, failure_count, covers, about, \
                       source_kind, created_at, \
                       {assoc_hops}.record_id AS associations, \
                       {rel_hops}.record_id AS rel_links \
                FROM memory_item \
                WHERE {filters} AND record_id IN $ids \
                LIMIT $pool \
            );\n"
        ));
        statement.push_str(&format!(
            "LET $traces = (SELECT out.record_id AS record_id FROM {recalled} \
             WHERE owner_id = $owner AND at > time::now() - $window LIMIT {SCAN_LIMIT});\n",
            recalled = MEMORY_RECALLED_EDGE_TABLE,
        ));
        match (has_text, has_vector) {
            (true, true) => {
                statement.push_str(
                    "RETURN { lexical: $lex, vector: $vec, records: $records, traces: $traces };\n",
                );
            }
            (true, false) => {
                statement.push_str(
                    "RETURN { lexical: $lex, vector: [], records: $records, traces: $traces };\n",
                );
            }
            (false, true) => {
                statement.push_str(
                    "RETURN { lexical: [], vector: $vec, records: $records, traces: $traces };\n",
                );
            }
            (false, false) => unreachable!("validated above"),
        }
        let envelope_index = statement.matches(';').count() - 1;

        let probed: Vec<serde_json::Value> = self
            .engine
            .query_with_at(
                &statement,
                vec![
                    ("owner", value(query.owner.as_str())),
                    (
                        "scope",
                        optional(query.scope.as_deref().filter(|v| !v.trim().is_empty())),
                    ),
                    ("workspace", optional(non_empty(&query.workspace))),
                    ("project", optional(non_empty(&query.project))),
                    (
                        "category",
                        optional(query.category.as_deref().filter(|v| !v.trim().is_empty())),
                    ),
                    (
                        "about",
                        optional(query.about.as_deref().filter(|v| !v.trim().is_empty())),
                    ),
                    (
                        "valid_from",
                        optional(
                            query
                                .valid_from
                                .as_deref()
                                .map(parse_datetime)
                                .transpose()?,
                        ),
                    ),
                    (
                        "valid_until",
                        optional(
                            query
                                .valid_until
                                .as_deref()
                                .map(parse_datetime)
                                .transpose()?,
                        ),
                    ),
                    ("minimum_confidence", value(CALIBRATION_FLOOR)),
                    ("q", value(query_text.as_str())),
                    ("qv", value(embedding)),
                    ("pool", value(pool)),
                    ("corroboration_kind", value(CORROBORATION_KIND)),
                    ("window", value(window)),
                ],
                envelope_index,
            )
            .await?;
        let envelope = probed
            .first()
            .cloned()
            .map(|value| {
                serde_json::from_value::<RecallEnvelope>(value).map_err(|error| {
                    SurrealError::Query(format!("cannot decode the recall envelope: {error}"))
                })
            })
            .transpose()?
            .ok_or_else(|| {
                SurrealError::Query("the substrate recall statement returned no result".into())
            })?;

        Ok(blend(query, envelope, limit))
    }

    pub async fn due_intentions(&self, owner: &str, now: &str) -> SurrealResult<Vec<MemoryRecord>> {
        let now = parse_datetime(now)?;
        let statement = format!(
            "SELECT {RECORD_PROJECTION} FROM memory_item \
             WHERE owner_id = $owner AND state = 'active' AND category = 'instructions' \
               AND (valid_until IS NONE OR valid_until > $now) \
               AND ( \
                 (trigger_when.at IS NOT NONE AND trigger_when.at <= $now) \
                 OR (trigger_when.fire_at IS NOT NONE AND trigger_when.fire_at <= $now) \
               ) \
             ORDER BY trigger_when.at ASC LIMIT {SCAN_LIMIT};"
        );
        let probed: Vec<serde_json::Value> = self
            .engine
            .query_with(
                &statement,
                vec![("owner", value(owner)), ("now", value(now))],
            )
            .await?;
        probed.into_iter().map(decode_record).collect()
    }

    pub async fn matching_intentions(
        &self,
        owner: &str,
        event: &str,
    ) -> SurrealResult<Vec<MemoryRecord>> {
        let statement = format!(
            "SELECT {RECORD_PROJECTION} FROM memory_item \
             WHERE owner_id = $owner AND state = 'active' AND category = 'instructions' \
               AND (valid_until IS NONE OR valid_until > time::now()) \
               AND ( \
                 trigger_when.event = $event \
                 OR trigger_when.event_match.kind = $event \
                 OR trigger_when.after_milestone = $event \
                 OR tags CONTAINS $event \
               ) \
             ORDER BY created_at ASC LIMIT {SCAN_LIMIT};"
        );
        let probed: Vec<serde_json::Value> = self
            .engine
            .query_with(
                &statement,
                vec![("owner", value(owner)), ("event", value(event))],
            )
            .await?;
        probed.into_iter().map(decode_record).collect()
    }

    pub async fn mark_intention_done(&self, owner: &str, record_id: &str) -> SurrealResult<bool> {
        self.mark_intention_done_as(owner, record_id, "archived")
            .await
    }

    pub async fn mark_intention_done_as(
        &self,
        owner: &str,
        record_id: &str,
        target_state: &str,
    ) -> SurrealResult<bool> {
        let target = match target_state {
            "derived" => "derived",
            _ => "archived",
        };

        let updated: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "UPDATE memory_item \
                 SET state = $state, trigger_when.fired = true, updated_at = time::now() \
                 WHERE record_id = $rid AND owner_id = $owner \
                   AND (state = 'active' OR (state = 'derived' AND $state = 'archived')) \
                 RETURN AFTER;",
                vec![
                    ("rid", value(record_id)),
                    ("owner", value(owner)),
                    ("state", value(target)),
                ],
            )
            .await?;

        if !updated.is_empty() {
            return Ok(true);
        }

        let existing: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "SELECT state FROM memory_item \
                 WHERE record_id = $rid AND owner_id = $owner \
                   AND (state = $state OR state = 'archived');",
                vec![
                    ("rid", value(record_id)),
                    ("owner", value(owner)),
                    ("state", value(target)),
                ],
            )
            .await?;

        Ok(!existing.is_empty())
    }

    pub async fn reschedule_intention(
        &self,
        owner: &str,
        record_id: &str,
        next_at: &str,
    ) -> SurrealResult<bool> {
        let next_dt = parse_datetime(next_at)?;
        let updated: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "UPDATE memory_item \
                 SET state = 'active', \
                     trigger_when.at = $next_dt, \
                     trigger_when.fire_at = $next_dt, \
                     trigger_when.last_fired_at = time::now(), \
                     updated_at = time::now() \
                 WHERE record_id = $rid AND owner_id = $owner AND category = 'instructions' \
                 RETURN AFTER;",
                vec![
                    ("rid", value(record_id)),
                    ("owner", value(owner)),
                    ("next_dt", value(next_dt)),
                ],
            )
            .await?;
        Ok(!updated.is_empty())
    }

    pub async fn blackboard_post(
        &self,
        owner: &str,
        section: &str,
        key: &str,
        payload: serde_json::Value,
        by: &str,
    ) -> SurrealResult<String> {
        if section.trim().is_empty() {
            return Err(SurrealError::Record(
                "the blackboard section must be named".to_string(),
            ));
        }
        if by.trim().is_empty() {
            return Err(SurrealError::Record(
                "the blackboard writer must be named".to_string(),
            ));
        }
        if !payload.is_object() {
            return Err(SurrealError::Record(
                "the blackboard payload must be a JSON object".to_string(),
            ));
        }
        let content = serde_json::to_string(&payload).map_err(|error| {
            SurrealError::Record(format!("cannot serialize the payload: {error}"))
        })?;
        let record_id = uuid::Uuid::new_v4().to_string();
        let timestamp = now();
        let mut body = Object::new();
        body.insert("record_id", value(record_id.as_str()));
        body.insert("owner_id", value(owner));
        body.insert("scope", value("global"));
        body.insert("swarm_id", value(BLACKBOARD_PARTITION));
        body.insert("topic", value(section));
        body.insert("key", value(key));
        body.insert("content", value(content.as_str()));
        body.insert("content_kind", value("note"));
        body.insert("written_by", value(by));
        body.insert("revision", 1i64);
        body.insert("state", value("active"));
        body.insert("visibility", value("swarm"));
        body.insert("created_at", timestamp);
        body.insert("updated_at", timestamp);
        body.insert("payload", value(payload));
        self.engine
            .execute_with(
                "UPSERT $post CONTENT $body;",
                vec![
                    (
                        "post",
                        value(RecordId::new(MEMORY_BLACKBOARD_TABLE, record_id.clone())),
                    ),
                    ("body", value(body)),
                ],
            )
            .await?;
        Ok(record_id)
    }

    pub async fn blackboard_read(
        &self,
        owner: &str,
        section: &str,
    ) -> SurrealResult<Vec<BlackboardEntry>> {
        let probed: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "SELECT record_id AS id, topic, key, payload, written_by, created_at, updated_at \
                 FROM memory_blackboard \
                 WHERE owner_id = $owner AND swarm_id = $partition AND topic = $section \
                   AND state = 'active' \
                 ORDER BY updated_at DESC LIMIT 256;",
                vec![
                    ("owner", value(owner)),
                    ("partition", value(BLACKBOARD_PARTITION)),
                    ("section", value(section)),
                ],
            )
            .await?;
        probed
            .into_iter()
            .map(|row| {
                serde_json::from_value::<BlackboardEntry>(row).map_err(|error| {
                    SurrealError::Query(format!("cannot decode a blackboard entry: {error}"))
                })
            })
            .collect()
    }

    pub async fn blackboard_read_key(
        &self,
        owner: &str,
        section: &str,
        key: &str,
    ) -> SurrealResult<Option<BlackboardEntry>> {
        let probed: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "SELECT record_id AS id, topic, key, payload, written_by, created_at, updated_at \
                 FROM memory_blackboard \
                 WHERE owner_id = $owner AND swarm_id = $partition AND topic = $section \
                   AND key = $key AND state = 'active' \
                 ORDER BY updated_at DESC LIMIT 1;",
                vec![
                    ("owner", value(owner)),
                    ("partition", value(BLACKBOARD_PARTITION)),
                    ("section", value(section)),
                    ("key", value(key)),
                ],
            )
            .await?;
        probed
            .into_iter()
            .next()
            .map(|row| {
                serde_json::from_value::<BlackboardEntry>(row).map_err(|error| {
                    SurrealError::Query(format!("cannot decode a blackboard entry: {error}"))
                })
            })
            .transpose()
    }

    pub async fn record_procedure_outcome(
        &self,
        owner: &str,
        record_id: &str,
        success: bool,
    ) -> SurrealResult<bool> {
        let (success_increment, failure_increment) = if success { (1i64, 0i64) } else { (0, 1) };
        let statement =
            "UPDATE memory_item SET success_count = success_count + $success_increment, \
               failure_count = failure_count + $failure_increment, \
               confidence = (success_count + $success_increment + 3.0) / \
                 (success_count + failure_count + $success_increment + $failure_increment + 5.0), \
               updated_at = time::now() \
             WHERE record_id = $rid AND owner_id = $owner \
               AND category = 'procedural' AND state = 'active' RETURN AFTER;";
        let updated: Vec<serde_json::Value> = self
            .engine
            .query_with(
                statement,
                vec![
                    ("success_increment", value(success_increment)),
                    ("failure_increment", value(failure_increment)),
                    ("rid", value(record_id)),
                    ("owner", value(owner)),
                ],
            )
            .await?;
        Ok(!updated.is_empty())
    }

    pub async fn write_summary(
        &self,
        owner: &str,
        level: i64,
        covers: &str,
        content: &str,
        embedding: Option<Vec<f32>>,
    ) -> SurrealResult<String> {
        let req = RememberRequest {
            owner: owner.to_string(),
            content: content.to_string(),
            pillar: "consolidation".to_string(),
            category: "summary".to_string(),
            level: Some(level),
            covers: Some(covers.to_string()),
            source_kind: Some("consolidation".to_string()),
            embedding,
            ..RememberRequest::default()
        };
        validate_request(&req)?;
        write_record(
            self,
            &req,
            "summary",
            "consolidation",
            "active",
            default_memory_type("summary"),
            None,
            None,
        )
        .await
    }

    pub async fn get_record(
        &self,
        owner: &str,
        record_id: &str,
    ) -> SurrealResult<Option<MemoryRecord>> {
        if owner.trim().is_empty() || record_id.trim().is_empty() {
            return Err(SurrealError::Record(
                "memory read requires a non-blank owner and record id".into(),
            ));
        }
        let statement = format!("SELECT {RECORD_PROJECTION} FROM $id WHERE owner_id = $owner;");
        let probed: Vec<serde_json::Value> = self
            .engine
            .query_with(
                &statement,
                vec![("id", value(memory_id(record_id))), ("owner", value(owner))],
            )
            .await?;
        probed.into_iter().next().map(decode_record).transpose()
    }

    pub async fn find_active_about(
        &self,
        owner: &str,
        about: &str,
        limit: usize,
    ) -> SurrealResult<Vec<MemoryRecord>> {
        let statement = format!(
            "SELECT {RECORD_PROJECTION} FROM memory_item \
             WHERE owner_id = $owner AND state = 'active' AND about = $about \
               AND (kind IS NONE OR kind != $corroboration_kind) \
             ORDER BY created_at DESC LIMIT $limit;"
        );
        let probed: Vec<serde_json::Value> = self
            .engine
            .query_with(
                &statement,
                vec![
                    ("owner", value(owner)),
                    ("about", value(about)),
                    ("limit", value(limit.clamp(1, 256) as i64)),
                    ("corroboration_kind", value(CORROBORATION_KIND)),
                ],
            )
            .await?;
        probed.into_iter().map(decode_record).collect()
    }

    pub async fn list_records(
        &self,
        query: RecordQuery<'_>,
    ) -> SurrealResult<Vec<MemoryRecord>> {
        let RecordQuery {
            owner,
            workspace,
            project,
            pillar,
            category,
            state,
            about,
            limit,
        } = query;
        if owner.trim().is_empty() {
            return Err(SurrealError::Record(
                "memory read requires a non-blank owner".into(),
            ));
        }
        let mut filters = String::from("owner_id = $owner");
        if !workspace.trim().is_empty() {
            filters.push_str(" AND workspace = $workspace");
        }
        if !project.trim().is_empty() {
            filters.push_str(" AND project = $project");
        }
        if pillar.is_some() {
            filters.push_str(" AND pillar = $pillar");
        }
        if category.is_some() {
            filters.push_str(" AND category = $category");
        }
        if state.is_some() {
            filters.push_str(" AND state = $state");
        }
        if about.is_some() {
            filters.push_str(" AND about = $about");
        }
        let statement = format!(
            "SELECT {RECORD_PROJECTION} FROM memory_item WHERE {filters} \
             ORDER BY created_at ASC LIMIT $limit;"
        );
        let probed: Vec<serde_json::Value> = self
            .engine
            .query_with(
                &statement,
                vec![
                    ("owner", value(owner)),
                    ("workspace", value(workspace)),
                    ("project", value(project)),
                    ("pillar", value(pillar.unwrap_or(""))),
                    ("category", value(category.unwrap_or(""))),
                    ("state", value(state.unwrap_or(""))),
                    ("about", value(about.unwrap_or(""))),
                    ("limit", value(limit.clamp(1, SCAN_LIMIT as usize) as i64)),
                ],
            )
            .await?;
        probed.into_iter().map(decode_record).collect()
    }

    pub async fn list_records_for_service(
        &self,
        owner: &str,
        scope: Option<&str>,
        state: Option<&str>,
        limit: usize,
    ) -> SurrealResult<Vec<MemoryRecord>> {
        if owner.trim().is_empty() {
            return Err(SurrealError::Record(
                "memory read requires a non-blank owner".into(),
            ));
        }
        let filters = Self::service_record_filters(scope, state);
        let statement = format!(
            "SELECT {RECORD_PROJECTION} FROM memory_item WHERE {filters} \
             ORDER BY updated_at DESC LIMIT $limit;"
        );
        let probed: Vec<serde_json::Value> = self
            .engine
            .query_with(
                &statement,
                vec![
                    ("owner", value(owner)),
                    (
                        "scope",
                        optional(scope.filter(|value| !value.trim().is_empty())),
                    ),
                    (
                        "state",
                        optional(state.filter(|value| !value.trim().is_empty())),
                    ),
                    ("limit", value(limit.clamp(1, 2_000) as i64)),
                ],
            )
            .await?;
        probed.into_iter().map(decode_record).collect()
    }

    /// How many records [`Self::list_records_for_service`] would return, as a
    /// COUNT over the same filters instead of a page of full rows.
    pub async fn count_records_for_service(
        &self,
        owner: &str,
        scope: Option<&str>,
        state: Option<&str>,
    ) -> SurrealResult<usize> {
        if owner.trim().is_empty() {
            return Err(SurrealError::Record(
                "memory read requires a non-blank owner".into(),
            ));
        }
        #[derive(Debug, Deserialize)]
        struct CountRow {
            #[serde(default)]
            total: Option<i64>,
        }
        let filters = Self::service_record_filters(scope, state);
        let statement =
            format!("SELECT count() AS total FROM memory_item WHERE {filters} GROUP ALL;");
        let rows: Vec<serde_json::Value> = self
            .engine
            .query_with(
                &statement,
                vec![
                    ("owner", value(owner)),
                    (
                        "scope",
                        optional(scope.filter(|value| !value.trim().is_empty())),
                    ),
                    (
                        "state",
                        optional(state.filter(|value| !value.trim().is_empty())),
                    ),
                ],
            )
            .await?;
        let total = rows
            .first()
            .and_then(|row| serde_json::from_value::<CountRow>(row.clone()).ok())
            .and_then(|row| row.total)
            .unwrap_or(0);
        Ok(total.max(0) as usize)
    }

    /// The WHERE clause shared by the service-facing memory read and count.
    ///
    /// It filters the record's `scope` - the memory isolation key - and never
    /// the `workspace` column: records written through the service carry the
    /// real scope in `scope` while `workspace` may hold the legacy default, so
    /// a workspace filter listed and counted a different set than
    /// `list_typed`/`count_memory_records_by_kind` (MEMM-2).
    fn service_record_filters(scope: Option<&str>, state: Option<&str>) -> String {
        let mut filters = String::from("owner_id = $owner");
        if scope.is_some_and(|value| !value.trim().is_empty()) {
            filters.push_str(" AND scope = $scope");
        }
        if state.is_some_and(|value| !value.trim().is_empty()) {
            filters.push_str(" AND state = $state");
        }
        filters
    }

    pub async fn set_state(
        &self,
        owner: &str,
        record_id: &str,
        state: &str,
    ) -> SurrealResult<bool> {
        let rows: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "UPDATE memory_item SET state = $state, updated_at = time::now() \
                 WHERE record_id = $rid AND owner_id = $owner RETURN AFTER;",
                vec![
                    ("state", value(state)),
                    ("rid", value(record_id)),
                    ("owner", value(owner)),
                ],
            )
            .await?;
        Ok(!rows.is_empty())
    }

    pub async fn close_record(
        &self,
        owner: &str,
        record_id: &str,
        successor: Option<&str>,
        at: &str,
    ) -> SurrealResult<bool> {
        let at = parse_datetime(at)?;
        let rows: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "UPDATE memory_item SET state = 'superseded', valid_until = $at, \
                 valid_to = $at, superseded_by = $successor, updated_at = time::now() \
                 WHERE record_id = $rid AND owner_id = $owner AND state != 'forgotten' \
                 RETURN AFTER;",
                vec![
                    ("at", value(at)),
                    ("successor", optional(successor)),
                    ("rid", value(record_id)),
                    ("owner", value(owner)),
                ],
            )
            .await?;
        Ok(!rows.is_empty())
    }

    pub async fn link_records(
        &self,
        owner: &str,
        from_id: &str,
        to_id: &str,
        kind: &str,
        confidence: f64,
    ) -> SurrealResult<String> {
        if !ASSOCIATION_KINDS.contains(&kind) {
            return Err(SurrealError::Record(format!(
                "unknown association kind `{kind}` (expected one of {})",
                ASSOCIATION_KINDS.join(", ")
            )));
        }
        self.engine
            .execute_with(
                "RELATE $from->linked_to->$to \
                 SET kind = $kind, confidence = $confidence, at = time::now(), \
                     owner_id = $owner, scope = $scope;",
                vec![
                    ("from", value(memory_id(from_id))),
                    ("to", value(memory_id(to_id))),
                    ("kind", value(kind)),
                    ("confidence", value(confidence.clamp(0.0, 1.0))),
                    ("owner", value(owner)),
                    ("scope", value("global")),
                ],
            )
            .await?;
        Ok(format!("{from_id}->{kind}->{to_id}"))
    }

    pub async fn links_from(
        &self,
        owner: &str,
        record_id: &str,
        kind: Option<&str>,
    ) -> SurrealResult<Vec<AssociationRow>> {
        let statement = if kind.is_some() {
            "SELECT in, out, kind, confidence, at FROM linked_to \
             WHERE in = $from AND owner_id = $owner AND kind = $kind \
             ORDER BY at DESC LIMIT 256;"
        } else {
            "SELECT in, out, kind, confidence, at FROM linked_to \
             WHERE in = $from AND owner_id = $owner ORDER BY at DESC LIMIT 256;"
        };
        let rows: Vec<serde_json::Value> = self
            .engine
            .query_with(
                statement,
                vec![
                    ("from", value(memory_id(record_id))),
                    ("owner", value(owner)),
                    ("kind", value(kind.unwrap_or(""))),
                ],
            )
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| AssociationRow {
                from: record_key(row.get("in")),
                to: record_key(row.get("out")),
                kind: row
                    .get("kind")
                    .and_then(|value| value.as_str())
                    .unwrap_or("")
                    .to_string(),
                confidence: row
                    .get("confidence")
                    .and_then(|value| value.as_f64())
                    .unwrap_or(0.7),
                at: row
                    .get("at")
                    .and_then(|value| value.as_str())
                    .map(str::to_string),
            })
            .collect())
    }

    pub async fn recent_traces(
        &self,
        owner: &str,
        record_id: &str,
        limit: usize,
    ) -> SurrealResult<Vec<RecallTraceRow>> {
        let rows: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "SELECT query, rank, at, in AS session FROM recalled \
                 WHERE out = $item AND owner_id = $owner ORDER BY at DESC LIMIT $limit;",
                vec![
                    ("item", value(memory_id(record_id))),
                    ("owner", value(owner)),
                    ("limit", value(limit.clamp(1, SCAN_LIMIT as usize) as i64)),
                ],
            )
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| RecallTraceRow {
                record_id: record_id.to_string(),
                query: row
                    .get("query")
                    .and_then(|value| value.as_str())
                    .unwrap_or("")
                    .to_string(),
                rank: row
                    .get("rank")
                    .and_then(|value| value.as_i64())
                    .unwrap_or(0),
                at: row
                    .get("at")
                    .and_then(|value| value.as_str())
                    .map(str::to_string),
                session: row.get("session").map(|value| record_key(Some(value))),
            })
            .collect())
    }

    pub async fn touch(&self, owner: &str, record_id: &str) -> SurrealResult<bool> {
        let rows: Vec<serde_json::Value> = self
            .engine
            .query_with(
                "UPDATE memory_item SET last_reinforced_at = time::now(), \
                 accessed_at = time::now(), access_count += 1, updated_at = time::now() \
                 WHERE record_id = $rid AND owner_id = $owner RETURN AFTER;",
                vec![("rid", value(record_id)), ("owner", value(owner))],
            )
            .await?;
        Ok(!rows.is_empty())
    }

    pub async fn write_summary_named(
        &self,
        owner: &str,
        level_name: &str,
        covers: &str,
        content: &str,
        embedding: Option<Vec<f32>>,
    ) -> SurrealResult<String> {
        let level: i64 = match level_name {
            "turn-set" | "turn_set" => 0,
            "session" => 1,
            "week" => 2,
            "project" => 3,
            _ => 1,
        };
        let req = RememberRequest {
            owner: owner.to_string(),
            content: content.to_string(),
            category: "summary".to_string(),
            about: Some(level_name.to_string()),
            level: Some(level),
            covers: Some(covers.to_string()),
            embedding,
            ..RememberRequest::default()
        };
        self.remember(&req).await
    }

    pub async fn stale_records(
        &self,
        owner: &str,
        older_than: &str,
        min_reinforcement: i64,
        limit: usize,
    ) -> SurrealResult<Vec<MemoryRecord>> {
        let older_than = parse_datetime(older_than)?;
        let window = parse_duration(DEFAULT_REINFORCEMENT_WINDOW)?;
        #[derive(Debug, Default, Deserialize)]
        struct Envelope {
            #[serde(default)]
            candidates: Vec<serde_json::Value>,
            #[serde(default)]
            recent: Vec<serde_json::Value>,
        }
        let statement = format!(
            "LET $cands = (SELECT {RECORD_PROJECTION} FROM memory_item \
             WHERE owner_id = $owner AND state = 'active' AND created_at < $older_than \
             LIMIT {SCAN_LIMIT}); \
             LET $recent = (SELECT out AS item FROM {recalled} \
             WHERE owner_id = $owner AND at > time::now() - $window LIMIT {SCAN_LIMIT}); \
             RETURN {{ candidates: $cands, recent: $recent }};",
            recalled = MEMORY_RECALLED_EDGE_TABLE,
        );
        let probed: Vec<serde_json::Value> = self
            .engine
            .query_with_at(
                &statement,
                vec![
                    ("owner", value(owner)),
                    ("older_than", value(older_than)),
                    ("window", value(window)),
                ],
                2,
            )
            .await?;
        let envelope: Envelope = probed
            .first()
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|error| {
                SurrealError::Query(format!("cannot decode the stale listing: {error}"))
            })?
            .unwrap_or_default();
        let mut reinforcements: std::collections::HashMap<String, i64> =
            std::collections::HashMap::new();
        for row in &envelope.recent {
            let key = record_key(row.get("item"));
            if !key.is_empty() {
                *reinforcements.entry(key).or_insert(0) += 1;
            }
        }
        let mut records = Vec::new();
        for row in envelope.candidates {
            let record = decode_record(row)?;
            let hits = reinforcements.get(&record.id).copied().unwrap_or(0);
            if hits < min_reinforcement {
                records.push(record);
            }
            if records.len() >= limit {
                break;
            }
        }
        Ok(records)
    }
}

#[derive(Debug, Clone, Deserialize)]
struct LexicalCandidate {
    #[serde(default)]
    id: String,
    #[serde(default)]
    bm25: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
struct VectorCandidate {
    #[serde(default)]
    id: String,
    #[serde(default)]
    similarity: Option<f64>,
    #[serde(default)]
    distance: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
struct RecallRow {
    #[serde(default)]
    record_id: String,
    #[serde(default)]
    content: String,
    #[serde(default)]
    pillar: Option<String>,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    confidence: Option<f64>,
    #[serde(default)]
    trust: Option<f64>,
    #[serde(default)]
    salience: Option<f64>,
    #[serde(default)]
    success_count: Option<i64>,
    #[serde(default)]
    failure_count: Option<i64>,
    #[serde(default)]
    covers: Option<String>,
    #[serde(default)]
    about: Option<String>,
    #[serde(default)]
    source_kind: Option<String>,
    #[serde(default)]
    created_at: Option<String>,
    #[serde(default)]
    associations: Option<Vec<String>>,
    #[serde(default)]
    rel_links: Option<Vec<String>>,
}

#[derive(Debug, Clone, Deserialize)]
struct TraceRow {
    #[serde(default)]
    record_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct RecallEnvelope {
    #[serde(default)]
    lexical: Vec<LexicalCandidate>,
    #[serde(default)]
    vector: Vec<VectorCandidate>,
    #[serde(default)]
    records: Vec<RecallRow>,
    #[serde(default)]
    traces: Vec<TraceRow>,
}

pub fn non_empty(text: &str) -> Option<&str> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

fn graph_context(row: &RecallRow) -> Vec<String> {
    let mut context: Vec<String> = Vec::new();
    for link in row
        .associations
        .iter()
        .flatten()
        .chain(row.rel_links.iter().flatten())
    {
        let key = clean_record_key(link);
        if key != row.record_id && !key.is_empty() && !context.contains(&key) {
            context.push(key);
        }
    }
    context
}

/// Sort key used for substrate-side selection. Mirrors the plugin strategy's
/// key so its later `order_hits` pass cannot change which rows survive.
fn recall_hit_sort_key(hit: &RecallHit) -> SortKey {
    let successes = hit.success_count.max(0);
    let failures = hit.failure_count.max(0);
    SortKey {
        at: (!hit.at.is_empty()).then(|| hit.at.clone()),
        salience: hit.salience as f32,
        success_ratio: if successes + failures > 0 {
            successes as f32 / (successes + failures) as f32
        } else {
            0.0
        },
        score: hit.score,
        covers_to: hit.covers.clone(),
    }
}

fn blend(query: &RecallQuery, envelope: RecallEnvelope, limit: usize) -> Vec<RecallHit> {
    let lexical: HashMap<String, f64> = envelope
        .lexical
        .iter()
        .filter_map(|candidate| candidate.bm25.map(|bm25| (candidate.id.clone(), bm25)))
        .collect();
    let max_bm25 = lexical
        .values()
        .copied()
        .fold(0.0f64, |best, bm25| best.max(bm25));
    let vector: HashMap<String, &VectorCandidate> = envelope
        .vector
        .iter()
        .map(|candidate| (candidate.id.clone(), candidate))
        .collect();
    let records: HashMap<String, RecallRow> = envelope
        .records
        .into_iter()
        .map(|record| (record.record_id.clone(), record))
        .collect();
    let mut reinforcements: HashMap<String, i64> = HashMap::new();
    for trace in envelope.traces {
        if let Some(record_id) = trace.record_id {
            *reinforcements.entry(record_id).or_insert(0) += 1;
        }
    }

    let mut weights = [
        query.weights.vector.max(0.0),
        query.weights.text.max(0.0),
        query.weights.graph.max(0.0),
    ];
    let total = weights[0] + weights[1] + weights[2];
    weights = if total <= f32::EPSILON {
        [1.0f32 / 3.0; 3]
    } else {
        [weights[0] / total, weights[1] / total, weights[2] / total]
    };

    let mut union: Vec<String> = Vec::with_capacity(lexical.len() + vector.len());
    for id in lexical.keys().chain(vector.keys()) {
        if !union.contains(id) {
            union.push(id.clone());
        }
    }

    let mut hits: Vec<RecallHit> = union
        .into_iter()
        .filter_map(|id| {
            let record = records.get(&id)?;
            let semantic = match vector.get(&id).copied() {
                Some(candidate) => match candidate.similarity {
                    Some(similarity) => similarity.clamp(0.0, 1.0) as f32,
                    None => match candidate.distance {
                        Some(distance) => (1.0 - distance).clamp(0.0, 1.0) as f32,
                        None => 0.0,
                    },
                },
                None => 0.0,
            };
            let text_score = match (lexical.get(&id).copied(), max_bm25 > 0.0) {
                (Some(bm25), true) => (bm25 / max_bm25).clamp(0.0, 1.0) as f32,
                _ => 0.0,
            };
            let associations = graph_context(record);
            let graph_score = (associations.len().min(GRAPH_SCORE_SATURATION) as f32)
                / GRAPH_SCORE_SATURATION as f32;
            let base = weights[0] * semantic + weights[1] * text_score + weights[2] * graph_score;
            let confidence = record
                .confidence
                .unwrap_or(DEFAULT_CONFIDENCE)
                .clamp(0.0, 1.0);
            let trust = record.trust.unwrap_or(DEFAULT_TRUST).clamp(0.0, 1.0);
            let prior = 0.5 + 0.25 * confidence as f32 + 0.25 * trust as f32;
            let recent = reinforcements.get(&id).copied().unwrap_or(0).min(5);
            let boost = 1.0 + 0.04 * recent as f32;
            let score = (base * prior * boost).clamp(0.0, 1.0);
            Some(RecallHit {
                record_id: record.record_id.clone(),
                text: record.content.clone(),
                score,
                pillar: record.pillar.clone().unwrap_or_else(default_pillar),
                category: record.category.clone().unwrap_or_else(default_category),
                confidence,
                trust,
                source: record
                    .source_kind
                    .clone()
                    .unwrap_or_else(|| "unknown".into()),
                at: record.created_at.clone().unwrap_or_default(),
                associations,
                reinforcement: reinforcements.get(&id).copied().unwrap_or(0),
                salience: record.salience.unwrap_or(DEFAULT_SALIENCE).clamp(0.0, 1.0),
                success_count: record.success_count.unwrap_or(0).max(0),
                failure_count: record.failure_count.unwrap_or(0).max(0),
                covers: record.covers.clone(),
                about: record.about.clone(),
            })
        })
        .collect();

    // Selection must honour the requested order, not raw relevance: the
    // plugin re-sorts for presentation after this point, so truncating by
    // score first would silently drop the top Recency/SuccessRatio rows.
    hits.sort_by(|a, b| {
        compare_by(
            query.order,
            &recall_hit_sort_key(a),
            &recall_hit_sort_key(b),
        )
        .then_with(|| a.record_id.cmp(&b.record_id))
    });
    hits.truncate(limit);
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MEMM-2: the service-facing read and count must filter the record's
    /// `scope` (the memory isolation key), never the `workspace` column - the
    /// two disagreed and `/api/memory/records?scope=` listed a different set
    /// than the status counts.
    #[test]
    fn the_service_record_filters_use_the_memory_scope() {
        let scoped = MemorySubstrate::service_record_filters(Some("bot:alpha"), Some("active"));
        assert!(scoped.contains("scope = $scope"), "{scoped}");
        assert!(!scoped.contains("workspace"), "{scoped}");
        assert!(scoped.contains("state = $state"), "{scoped}");

        let unscoped = MemorySubstrate::service_record_filters(None, None);
        assert!(!unscoped.contains("scope = $scope"), "{unscoped}");
        assert!(!unscoped.contains("state = $state"), "{unscoped}");
    }

    /// Regression (logic audit L4): the consolidation expiry sweep reads only
    /// `expires_at`; substrate records kept the retention deadline solely in
    /// `valid_until`, so they were never reclaimed. The record body must carry
    /// the deadline in both fields.
    #[test]
    fn record_body_derives_expires_at_from_valid_until() {
        let req = RememberRequest {
            content: "expires with the retention policy".to_string(),
            owner: "owner".to_string(),
            workspace: Some("workspace".to_string()),
            valid_until: Some("2027-01-01T00:00:00Z".to_string()),
            ..Default::default()
        };
        let body = record_body(
            "memory:test",
            &req,
            RecordClass {
                category: "knowledge",
                pillar: "experiential",
                state: "active",
                kind: "semantic",
            },
            None,
            None,
            &[],
        )
        .expect("body builds");

        assert_eq!(
            body.get("expires_at"),
            body.get("valid_until"),
            "expires_at must carry the retention deadline, not stay null"
        );
        assert!(
            body.get("expires_at").is_some_and(|value| !value.is_null()),
            "a valid_until deadline must produce a real expires_at"
        );
    }

    /// Without a deadline both fields stay absent together (no invented
    /// expiry). `NONE` is the only absence `option<datetime>` accepts; `NULL`
    /// is rejected by the schema.
    #[test]
    fn record_body_without_deadline_keeps_both_none() {
        let req = RememberRequest {
            content: "no deadline".to_string(),
            owner: "owner".to_string(),
            workspace: Some("workspace".to_string()),
            ..Default::default()
        };
        let body = record_body(
            "memory:test",
            &req,
            RecordClass {
                category: "knowledge",
                pillar: "experiential",
                state: "active",
                kind: "semantic",
            },
            None,
            None,
            &[],
        )
        .expect("body builds");

        assert_eq!(
            body.get("expires_at"),
            Some(&Value::None),
            "no deadline means no invented expiry"
        );
        assert_eq!(
            body.get("valid_until"),
            Some(&Value::None),
            "no deadline remains an explicit absence"
        );
    }

    /// Regression: `recall_hybrid` must select under `query.order` before it
    /// truncates. With score-first selection the newer, higher-success row is
    /// dropped for Recency/SuccessRatio even though the plugin later re-sorts.
    #[test]
    fn blend_applies_requested_order_before_truncating() {
        let row = |id: &str, at: &str, salience: f64, success: i64, failure: i64| RecallRow {
            record_id: id.to_string(),
            content: id.to_string(),
            pillar: None,
            category: None,
            confidence: Some(1.0),
            trust: Some(1.0),
            salience: Some(salience),
            success_count: Some(success),
            failure_count: Some(failure),
            covers: None,
            about: None,
            source_kind: None,
            created_at: Some(at.to_string()),
            associations: None,
            rel_links: None,
        };
        let envelope = RecallEnvelope {
            lexical: vec![
                LexicalCandidate {
                    id: "old-hot".into(),
                    bm25: Some(10.0),
                },
                LexicalCandidate {
                    id: "new-cold".into(),
                    bm25: Some(1.0),
                },
            ],
            vector: Vec::new(),
            records: vec![
                row("old-hot", "2020-01-01T00:00:00Z", 0.1, 0, 10),
                row("new-cold", "2025-01-01T00:00:00Z", 0.9, 10, 0),
            ],
            traces: Vec::new(),
        };
        let mut query = RecallQuery::new("owner", "deploy", Vec::new());
        query.limit = 1;

        query.order = RecallOrder::Recency;
        let hits = blend(&query, envelope.clone(), 1);
        assert_eq!(hits.len(), 1);
        assert_eq!(
            hits[0].record_id, "new-cold",
            "Recency must select the newer row even when its relevance is lower"
        );

        query.order = RecallOrder::SuccessRatio;
        let hits = blend(&query, envelope.clone(), 1);
        assert_eq!(
            hits[0].record_id, "new-cold",
            "SuccessRatio must select the row with the better ratio"
        );

        query.order = RecallOrder::Relevance;
        let hits = blend(&query, envelope, 1);
        assert_eq!(
            hits[0].record_id, "old-hot",
            "Relevance must still select the highest-scoring row"
        );
    }
}
