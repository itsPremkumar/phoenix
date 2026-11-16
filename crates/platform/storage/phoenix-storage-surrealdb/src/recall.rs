use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use surrealdb::types::{Datetime, SurrealValue, Value};

use crate::engine::{optional, value};
use crate::error::{SurrealError, SurrealResult};
use crate::repositories::memory::SurrealMemoryStore;
use crate::schema::EMBEDDING_DIMENSION;

const GRAPH_SCORE_SATURATION: usize = 3;

const KNN_CANDIDATES: usize = 128;
const KNN_EF: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RecallWeights {
    #[serde(default = "default_vector_weight")]
    pub vector: f32,
    #[serde(default = "default_text_weight")]
    pub text: f32,
    #[serde(default = "default_graph_weight")]
    pub graph: f32,
}

fn default_vector_weight() -> f32 {
    0.6
}

fn default_text_weight() -> f32 {
    0.3
}

fn default_graph_weight() -> f32 {
    0.1
}

impl Default for RecallWeights {
    fn default() -> Self {
        Self {
            vector: default_vector_weight(),
            text: default_text_weight(),
            graph: default_graph_weight(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecallQuery {
    #[serde(default)]
    pub workspace: String,
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub owner: String,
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
}

fn default_limit() -> usize {
    20
}

fn default_graph_depth() -> u8 {
    1
}

impl RecallQuery {
    pub fn new(owner: &str, query_text: &str, query_vector: Vec<f32>) -> Self {
        Self {
            workspace: String::new(),
            project: String::new(),
            owner: owner.to_string(),
            query_text: query_text.to_string(),
            query_vector,
            limit: default_limit(),
            weights: RecallWeights::default(),
            graph_depth: default_graph_depth(),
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
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub at: String,
    #[serde(default)]
    pub graph_context: Vec<String>,
}

const LEXICAL_CANDIDATES: &str = r#"LET $lex = (
    SELECT record_id AS id, search::score(0) AS bm25
    FROM memory_item
    WHERE owner_id = $owner AND state = 'active'
      AND ($workspace = NONE OR workspace = $workspace)
      AND ($project = NONE OR project = $project)
      AND content @0@ $q
    ORDER BY bm25 DESC
    LIMIT $pool
);
"#;

const VECTOR_CANDIDATES: &str = r#"LET $vec = (
    SELECT record_id AS id, vector::distance::knn() AS distance
    FROM memory_vector
    WHERE owner_id = $owner AND embedding <|128,256|> $v
    ORDER BY distance
    LIMIT $pool
);
"#;

const UNION_IDS: &str = "LET $ids = array::distinct(array::concat($lex.*.id, $vec.*.id));\n";

const UNION_IDS_VECTOR_ONLY: &str = "LET $ids = array::distinct($vec.*.id);\n";

fn hydration(graph_depth: u8) -> String {
    let hops = "<->memory_rel<->memory_item".repeat(usize::from(graph_depth));
    format!(
        r#"LET $records = (
    SELECT
        record_id,
        content,
        summary,
        source_kind,
        source_ref,
        created_at,
        {hops}.record_id AS graph_links
    FROM memory_item
    WHERE owner_id = $owner AND state = 'active'
      AND ($workspace = NONE OR workspace = $workspace)
      AND ($project = NONE OR project = $project)
      AND record_id IN $ids
    LIMIT $pool
);
"#
    )
}

const ENVELOPE: &str = "RETURN { lexical: $lex, vector: $vec, records: $records };\n";

const ENVELOPE_VECTOR_ONLY: &str = "RETURN { lexical: [], vector: $vec, records: $records };\n";

#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct LexicalCandidate {
    id: String,
    bm25: f64,
}

#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct VectorCandidate {
    id: String,
    distance: f64,
}

#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct RecallRecordRow {
    record_id: String,
    content: String,
    summary: Option<String>,
    source_kind: Option<String>,
    source_ref: Option<String>,
    created_at: Datetime,
    #[serde(default)]
    graph_links: Option<Vec<Value>>,
}

#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct RecallEnvelope {
    #[serde(default)]
    lexical: Vec<LexicalCandidate>,
    #[serde(default)]
    vector: Vec<VectorCandidate>,
    #[serde(default)]
    records: Vec<RecallRecordRow>,
}

fn record_key(value: Value) -> Option<String> {
    let json = value.into_json_value();
    let raw = match &json {
        serde_json::Value::String(text) => text.as_str(),
        _ => return None,
    };
    let key = raw
        .split_once(':')
        .map(|(_, key)| key)
        .unwrap_or(raw)
        .trim_start_matches('⟨')
        .trim_end_matches('⟩')
        .trim_matches('`');
    if key.is_empty() {
        None
    } else {
        Some(key.to_string())
    }
}

pub async fn recall_hybrid(
    store: &SurrealMemoryStore,
    q: &RecallQuery,
) -> SurrealResult<Vec<RecallHit>> {
    if q.query_vector.len() != EMBEDDING_DIMENSION
        || q.query_vector.iter().any(|item| !item.is_finite())
    {
        return Err(SurrealError::Record(format!(
            "query embedding must contain exactly {EMBEDDING_DIMENSION} finite values"
        )));
    }
    let limit = q.limit.clamp(1, 256);
    let pool = limit.saturating_mul(4).clamp(64, 512) as i64;
    let graph_depth = q.graph_depth.clamp(1, 3);

    let query_text = q.query_text.trim();
    let statement = if query_text.is_empty() {
        format!(
            "{VECTOR_CANDIDATES}{UNION_IDS_VECTOR_ONLY}{}{ENVELOPE_VECTOR_ONLY}",
            hydration(graph_depth)
        )
    } else {
        format!(
            "{LEXICAL_CANDIDATES}{VECTOR_CANDIDATES}{UNION_IDS}{}{ENVELOPE}",
            hydration(graph_depth)
        )
    };
    let envelope_index = if query_text.is_empty() { 3 } else { 4 };

    let embedding: Vec<f64> = q.query_vector.iter().map(|item| *item as f64).collect();
    let params = vec![
        ("owner", value(q.owner.as_str())),
        ("q", value(query_text)),
        ("workspace", optional(non_empty(&q.workspace))),
        ("project", optional(non_empty(&q.project))),
        ("pool", value(pool)),
        ("v", value(embedding)),
    ];

    let envelopes: Vec<RecallEnvelope> = store
        .engine()
        .query_with_at(&statement, params, envelope_index)
        .await?;
    let envelope = envelopes.into_iter().next().ok_or_else(|| {
        SurrealError::Query("the hybrid recall statement returned no result".into())
    })?;

    Ok(blend(q, envelope, limit))
}

fn non_empty(text: &str) -> Option<&str> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

fn blend(q: &RecallQuery, envelope: RecallEnvelope, limit: usize) -> Vec<RecallHit> {
    let lexical: HashMap<String, f64> = envelope
        .lexical
        .iter()
        .map(|candidate| (candidate.id.clone(), candidate.bm25))
        .collect();
    let max_bm25 = lexical
        .values()
        .copied()
        .fold(0.0f64, |best, bm25| best.max(bm25));
    let distances: HashMap<String, f64> = envelope
        .vector
        .iter()
        .map(|candidate| (candidate.id.clone(), candidate.distance))
        .collect();
    let records: HashMap<String, RecallRecordRow> = envelope
        .records
        .into_iter()
        .map(|record| (record.record_id.clone(), record))
        .collect();

    let mut weights = [
        q.weights.vector.max(0.0),
        q.weights.text.max(0.0),
        q.weights.graph.max(0.0),
    ];
    let total = weights[0] + weights[1] + weights[2];
    if total <= f32::EPSILON {
        weights = [1.0f32 / 3.0; 3];
    } else {
        weights = [weights[0] / total, weights[1] / total, weights[2] / total];
    }

    let mut union: Vec<String> = Vec::with_capacity(lexical.len() + distances.len());
    for id in lexical.keys().chain(distances.keys()) {
        if !union.contains(id) {
            union.push(id.clone());
        }
    }

    let mut hits: Vec<RecallHit> = union
        .into_iter()
        .filter_map(|id| {
            let record = records.get(&id)?;
            let distance = distances.get(&id).copied();
            let bm25 = lexical.get(&id).copied();
            let similarity = match distance {
                Some(distance) => (1.0 - distance).clamp(0.0, 1.0),
                None => 0.0,
            };
            let text_score = match (bm25, max_bm25 > 0.0) {
                (Some(bm25), true) => (bm25 / max_bm25).clamp(0.0, 1.0),
                _ => 0.0,
            };
            let graph_context = graph_context(record);
            let graph_score = (graph_context.len().min(GRAPH_SCORE_SATURATION) as f32)
                / GRAPH_SCORE_SATURATION as f32;
            let score = weights[0] * similarity as f32
                + weights[1] * text_score as f32
                + weights[2] * graph_score;
            Some(RecallHit {
                record_id: record.record_id.clone(),
                text: record.content.clone(),
                score,
                source: record
                    .source_kind
                    .clone()
                    .unwrap_or_else(|| "unknown".into()),
                at: record.created_at.to_string(),
                graph_context,
            })
        })
        .collect();

    hits.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.record_id.cmp(&b.record_id))
    });
    hits.truncate(limit);
    hits
}

fn graph_context(record: &RecallRecordRow) -> Vec<String> {
    let mut context: Vec<String> = Vec::new();
    for link in record.graph_links.iter().flatten() {
        if let Some(key) = record_key(link.clone()) {
            if key != record.record_id && !context.contains(&key) {
                context.push(key);
            }
        }
    }
    context
}

pub async fn stamp_memory_tenancy(
    store: &SurrealMemoryStore,
    owner: &str,
    record_id: &str,
    workspace: Option<&str>,
    project: Option<&str>,
) -> SurrealResult<()> {
    store
        .engine()
        .execute_with(
            "UPDATE memory_item \
             SET workspace = $workspace, project = $project \
             WHERE owner_id = $owner AND record_id = $id RETURN NONE;",
            vec![
                ("owner", value(owner)),
                ("id", value(record_id)),
                ("workspace", optional(workspace)),
                ("project", optional(project)),
            ],
        )
        .await
}
