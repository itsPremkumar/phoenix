use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use surrealdb::types::{Datetime, SurrealValue, Value};

use crate::engine::{optional, value};
use crate::error::{SurrealError, SurrealResult};
use crate::repositories::memory::SurrealMemoryStore;
use crate::schema::{
    EMBEDDING_DIMENSION, MEMORY_RELATION_TABLE, MEMORY_TABLE, MEMORY_VECTOR_TABLE,
};
// Byte-identical helper lives canonically in
// phoenix-storage-contracts::memory_substrate; imported so call sites are
// unchanged.
use phoenix_storage_contracts::memory_substrate::non_empty;

const GRAPH_SCORE_SATURATION: usize = 3;

pub use crate::repositories::common::RecallWeights;

/// Canonical recall contract (owned by `phoenix-storage-contracts`). The
/// endpoint-shaped DTOs below stay as wire/boundary shapes; the `From` impls
/// are the adapters between them and the canonical types.
pub use phoenix_storage_contracts::memory_substrate::{
    RecallHit as CanonicalRecallHit, RecallOrder as CanonicalRecallOrder,
    RecallQuery as CanonicalRecallQuery, SortKey as CanonicalSortKey,
};

/// Canonical names re-exported verbatim. The endpoint-shaped DTOs remain at
/// the module root because out-of-scope consumers still construct them by
/// name (e.g. `phoenix-memory-service` builds `recall::RecallHit` with a
/// `graph_context` field).
pub mod canonical {
    pub use phoenix_storage_contracts::memory_substrate::{RecallHit, RecallQuery};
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

/// Canonical -> endpoint query. The canonical `scope` is folded into the
/// endpoint `workspace` when the latter is empty, preserving the substrate's
/// owner/scope filter. The canonical limit default (20) is preserved as-is.
impl From<&CanonicalRecallQuery> for RecallQuery {
    fn from(query: &CanonicalRecallQuery) -> Self {
        let workspace = if query.workspace.trim().is_empty() {
            query.scope.clone().unwrap_or_default()
        } else {
            query.workspace.clone()
        };
        Self {
            workspace,
            project: query.project.clone(),
            owner: query.owner.clone(),
            query_text: query.query_text.clone(),
            query_vector: query.query_vector.clone(),
            limit: query.limit,
            weights: query.weights,
            graph_depth: query.graph_depth,
        }
    }
}

impl From<CanonicalRecallQuery> for RecallQuery {
    fn from(query: CanonicalRecallQuery) -> Self {
        Self::from(&query)
    }
}

/// Endpoint -> canonical query. `all_scopes` is expressed by a missing scope;
/// a named workspace becomes the canonical scope, matching the plugin
/// strategy's adapter.
impl From<&RecallQuery> for CanonicalRecallQuery {
    fn from(query: &RecallQuery) -> Self {
        Self {
            owner: query.owner.clone(),
            workspace: query.workspace.clone(),
            scope: non_empty(&query.workspace).map(str::to_string),
            project: query.project.clone(),
            query_text: query.query_text.clone(),
            query_vector: query.query_vector.clone(),
            limit: query.limit,
            weights: query.weights,
            graph_depth: query.graph_depth,
            include_uncertain: false,
            category: None,
            about: None,
            valid_from: None,
            valid_until: None,
            order: CanonicalRecallOrder::Relevance,
        }
    }
}

impl From<RecallQuery> for CanonicalRecallQuery {
    fn from(query: RecallQuery) -> Self {
        Self::from(&query)
    }
}

/// `associations` (canonical) is the same signal as `graph_context` (endpoint).
impl From<&CanonicalRecallHit> for RecallHit {
    fn from(hit: &CanonicalRecallHit) -> Self {
        Self {
            record_id: hit.record_id.clone(),
            text: hit.text.clone(),
            score: hit.score,
            source: hit.source.clone(),
            at: hit.at.clone(),
            graph_context: hit.associations.clone(),
        }
    }
}

impl From<CanonicalRecallHit> for RecallHit {
    fn from(hit: CanonicalRecallHit) -> Self {
        Self::from(&hit)
    }
}

impl From<&RecallHit> for CanonicalRecallHit {
    fn from(hit: &RecallHit) -> Self {
        Self {
            record_id: hit.record_id.clone(),
            text: hit.text.clone(),
            score: hit.score,
            source: hit.source.clone(),
            at: hit.at.clone(),
            associations: hit.graph_context.clone(),
            ..Self::default()
        }
    }
}

impl From<RecallHit> for CanonicalRecallHit {
    fn from(hit: RecallHit) -> Self {
        Self::from(&hit)
    }
}

fn lexical_candidates() -> String {
    format!(
        r#"LET $lex = (
    SELECT record_id AS id, search::score(0) AS bm25
    FROM {MEMORY_TABLE}
    WHERE owner_id = $owner AND state = 'active'
      AND ($workspace = NONE OR workspace = $workspace)
      AND ($project = NONE OR project = $project)
      AND content @0@ $q
    ORDER BY bm25 DESC
    LIMIT $pool
);
"#
    )
}

fn vector_candidates() -> String {
    format!(
        r#"LET $vec = (
    SELECT record_id AS id, vector::distance::knn() AS distance
    FROM {MEMORY_VECTOR_TABLE}
    WHERE owner_id = $owner AND embedding <|128,256|> $v
    ORDER BY distance
    LIMIT $pool
);
"#
    )
}

const UNION_IDS: &str = "LET $ids = array::distinct(array::concat($lex.*.id, $vec.*.id));\n";

const UNION_IDS_VECTOR_ONLY: &str = "LET $ids = array::distinct($vec.*.id);\n";

fn hydration(graph_depth: u8) -> String {
    let hops =
        format!("<->{MEMORY_RELATION_TABLE}<->{MEMORY_TABLE}").repeat(usize::from(graph_depth));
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
    FROM {MEMORY_TABLE}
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
            "{}{UNION_IDS_VECTOR_ONLY}{}{ENVELOPE_VECTOR_ONLY}",
            vector_candidates(),
            hydration(graph_depth)
        )
    } else {
        format!(
            "{}{}{UNION_IDS}{}{ENVELOPE}",
            lexical_candidates(),
            vector_candidates(),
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
            &format!(
                "UPDATE {MEMORY_TABLE} \
                 SET workspace = $workspace, project = $project \
                 WHERE owner_id = $owner AND record_id = $id RETURN NONE;"
            ),
            vec![
                ("owner", value(owner)),
                ("id", value(record_id)),
                ("workspace", optional(workspace)),
                ("project", optional(project)),
            ],
        )
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(id: &str, links: Vec<Value>) -> RecallRecordRow {
        RecallRecordRow {
            record_id: id.to_string(),
            content: format!("content-{id}"),
            summary: None,
            source_kind: Some("test".to_string()),
            source_ref: None,
            created_at: "2026-01-01T00:00:00Z"
                .parse()
                .expect("valid RFC3339 datetime"),
            graph_links: Some(links),
        }
    }

    fn query(limit: usize) -> RecallQuery {
        RecallQuery {
            limit,
            weights: RecallWeights {
                vector: 0.6,
                text: 0.3,
                graph: 0.1,
            },
            ..RecallQuery::new("owner-a", "deploy", vec![])
        }
    }

    #[test]
    fn golden_ranking_blends_vector_text_and_graph_then_truncates() {
        let envelope = RecallEnvelope {
            lexical: vec![
                LexicalCandidate {
                    id: "r1".into(),
                    bm25: 1.0,
                },
                LexicalCandidate {
                    id: "r2".into(),
                    bm25: 0.5,
                },
            ],
            vector: vec![
                VectorCandidate {
                    id: "r1".into(),
                    distance: 0.1,
                },
                VectorCandidate {
                    id: "r2".into(),
                    distance: 0.2,
                },
                VectorCandidate {
                    id: "r3".into(),
                    distance: 0.15,
                },
            ],
            records: vec![
                record("r1", vec![]),
                record("r2", vec![value("⟨memory_item:r1⟩")]),
                record(
                    "r3",
                    vec![value("⟨memory_item:r1⟩"), value("⟨memory_item:r2⟩")],
                ),
            ],
        };
        let hits = blend(&query(3), envelope, 3);
        assert_eq!(
            hits.iter()
                .map(|hit| hit.record_id.as_str())
                .collect::<Vec<_>>(),
            vec!["r1", "r2", "r3"]
        );
        assert!((hits[0].score - 0.84).abs() < 0.001, "{}", hits[0].score);
        assert!((hits[1].score - 0.6633).abs() < 0.001, "{}", hits[1].score);
        assert!((hits[2].score - 0.5767).abs() < 0.001, "{}", hits[2].score);
        assert!(hits[2].graph_context.contains(&"r2".to_string()));

        let truncated = blend(
            &query(2),
            RecallEnvelope {
                lexical: vec![],
                vector: vec![
                    VectorCandidate {
                        id: "r1".into(),
                        distance: 0.2,
                    },
                    VectorCandidate {
                        id: "r2".into(),
                        distance: 0.2,
                    },
                ],
                records: vec![record("r1", vec![]), record("r2", vec![])],
            },
            2,
        );
        assert_eq!(truncated.len(), 2);
        assert_eq!(truncated[0].record_id, "r1", "ties break by record id");
    }

    #[test]
    fn canonical_adapters_map_associations_and_pin_default_limits() {
        let canonical_query = CanonicalRecallQuery::new("owner-a", "deploy", vec![]);
        assert_eq!(canonical_query.limit, 20, "canonical default is 20");
        let endpoint = RecallQuery::from(&canonical_query);
        assert_eq!(endpoint.limit, 20);
        let restored = CanonicalRecallQuery::from(&endpoint);
        assert_eq!(restored.limit, 20);
        assert_eq!(restored.owner, "owner-a");

        let hit = RecallHit {
            record_id: "r1".into(),
            text: "content".into(),
            score: 0.5,
            source: "test".into(),
            at: "2026-01-01T00:00:00Z".into(),
            graph_context: vec!["r2".into(), "r3".into()],
        };
        let canonical_hit = CanonicalRecallHit::from(&hit);
        assert_eq!(canonical_hit.associations, hit.graph_context);
        let restored_hit = RecallHit::from(&canonical_hit);
        assert_eq!(restored_hit.graph_context, hit.graph_context);
        assert_eq!(restored_hit.record_id, hit.record_id);
        assert_eq!(restored_hit.score, hit.score);
    }

    #[test]
    fn canonical_order_signals_match_the_plugin_ranking() {
        let key = |at: &str, score: f32| CanonicalSortKey {
            at: Some(at.to_string()),
            score,
            ..CanonicalSortKey::default()
        };
        let a = key("2026-01-01T00:00:00Z", 0.9);
        let b = key("2026-02-01T00:00:00Z", 0.5);
        assert_eq!(
            phoenix_storage_contracts::memory_substrate::compare_by(
                CanonicalRecallOrder::Recency,
                &a,
                &b
            ),
            std::cmp::Ordering::Greater,
            "the newer record ranks first"
        );
        assert_eq!(
            phoenix_storage_contracts::memory_substrate::compare_by(
                CanonicalRecallOrder::Relevance,
                &a,
                &b
            ),
            std::cmp::Ordering::Greater,
            "relevance falls back to score"
        );
    }
}
