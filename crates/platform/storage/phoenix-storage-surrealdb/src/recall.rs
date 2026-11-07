//! One-query hybrid memory recall: vector KNN + BM25 full-text + graph context.
//!
//! This is the storage-side implementation of the SurrealDB integration plan's
//! headline read-side play (`docs/SURREALDB4_FEATURES_INTEGRATION_PLAN.md`, §4
//! Play 1, with the analyzer/index work of Play 7). Recall is **one SurrealQL
//! statement and one engine round-trip**:
//!
//! ```surql
//! LET $lex = (SELECT record_id AS id, search::score(0) AS bm25
//!             FROM memory_item WHERE ... AND content @0@ $q ...);   -- BM25 half
//! LET $vec = (SELECT record_id AS id, vector::distance::knn() AS distance
//!             FROM memory_vector WHERE ... AND embedding <|128,256|> $v ...); -- HNSW half
//! LET $ids = array::distinct(array::concat($lex.*.id, $vec.*.id));
//! LET $records = (SELECT ..., <->memory_rel<->memory_item.record_id AS graph_links
//!                 FROM memory_item WHERE record_id IN $ids ...);    -- graph context
//! RETURN { lexical: $lex, vector: $vec, records: $records };
//! ```
//!
//! # Why the weighted blend runs in Rust, not in the statement
//!
//! The plan's illustrative statement blends scores with an arithmetic expression
//! inside `ORDER BY`. SurrealDB 3.3.5 (the engine this crate is pinned to, and the
//! floor this file must work on) has two in-database fusion helpers — `search::rrf()`
//! for rank fusion, used by [`crate::repositories::memory::SurrealMemoryStore::recall`]
//! — but no way to *weight and normalize* heterogeneous scales (unbounded BM25,
//! `[0, 2]` cosine distance) across two candidate sets inside one expression without
//! per-row subquery joins. Rather than risk engine-specific expression support, the
//! statement returns the two candidate arrays plus the hydrated, graph-annotated
//! records, and [`recall_hybrid`] applies a documented, deterministic weighted blend
//! in Rust. It still reads as one logical recall: one statement, one round-trip, and
//! the caller receives one ranked hit list.
//!
//! Every SurrealDB feature used here exists in 3.3.5 and is verified by this crate's
//! tests: `DEFINE ANALYZER ... snowball(...)` and `FULLTEXT ... BM25` indexes
//! (Play 7), the HNSW index and the `<|K,EF|>` KNN operator (prefiltered by `WHERE`),
//! and `TYPE RELATION` traversal with `<-`/`->`/`<->` arrows.
//!
//! # Scoping
//!
//! The recall is scoped by owner (always), plus the workspace/project tenancy stamp
//! when the caller sets them. The full-text and hydration halves filter
//! workspace/project *inside the database*. The vector table only carries the owner
//! stamp, so its candidates are narrowed by the hydration step: a candidate whose
//! record does not hydrate (wrong workspace, wrong project, retired, or missing) is
//! dropped, and no hit can escape its scope.
//!
//! # Provenance and the graph
//!
//! Graph context rides on the existing `memory_rel` edge table
//! (`TYPE RELATION IN memory_item OUT memory_item`), which [`crate::MemoryRepository`]
//! writes through `link`/`link_phoenix_relation`; the edge already carries
//! `owner_id`/`scope`, and Phoenix only ever creates edges between records of the
//! same owner, so a neighbor reached through a hit's edges stays inside the owner's
//! partition. No new provenance edge is defined: `memory_rel` *is* the provenance
//! edge (`kind`, `weight`, `valid_from`/`valid_to`).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use surrealdb::types::{Datetime, SurrealValue, Value};

use crate::engine::{optional, value};
use crate::error::{SurrealError, SurrealResult};
use crate::repositories::memory::SurrealMemoryStore;
use crate::schema::EMBEDDING_DIMENSION;

/// How many graph neighbours count as "fully connected" for the graph term of the
/// blend. A record with at least this many distinct `memory_rel` neighbours scores
/// `1.0` on the graph signal; fewer neighbours score proportionally. The cap keeps
/// one hub record from dominating a whole recall through its degree alone.
const GRAPH_SCORE_SATURATION: usize = 3;

/// The KNN shape of the vector half: candidate count and search breadth, as literals
/// (the engine requires the `<|K,EF|>` operands to be literals). These are the same
/// values the crate's RRF recall uses, so both recalls traverse the same HNSW index
/// with the same budget.
const KNN_CANDIDATES: usize = 128;
const KNN_EF: usize = 256;

/// How much each signal contributes to a hit's blended score.
///
/// The defaults put semantics first (vector), ranked text second, and graph
/// connectivity as a light tie-breaker, and sum to `1.0`. Weights are normalized
/// before blending, so any non-negative weights produce a score in `[0, 1]`;
/// a weights value that is all zero falls back to equal thirds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RecallWeights {
    /// Weight of the HNSW cosine-similarity signal.
    #[serde(default = "default_vector_weight")]
    pub vector: f32,
    /// Weight of the BM25 full-text signal.
    #[serde(default = "default_text_weight")]
    pub text: f32,
    /// Weight of the `memory_rel` connectivity signal.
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

/// One hybrid recall request.
///
/// `workspace`/`project`/`owner` scope the recall; an empty `workspace` or `project`
/// means "no filter on that axis". `query_text` drives the BM25 half (skipped when
/// blank); `query_vector` drives the HNSW half (required, `EMBEDDING_DIMENSION`
/// values). The two halves can describe different intents — that is what makes the
/// weights meaningful.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecallQuery {
    /// The workspace whose records may be returned. Empty means unfiltered.
    #[serde(default)]
    pub workspace: String,
    /// The project whose records may be returned. Empty means unfiltered.
    #[serde(default)]
    pub project: String,
    /// The owner whose records may be returned. Always applied.
    #[serde(default)]
    pub owner: String,
    /// The text the BM25 half searches for. Blank disables the full-text half.
    #[serde(default)]
    pub query_text: String,
    /// The embedding the HNSW half searches with. Must carry exactly
    /// [`EMBEDDING_DIMENSION`] finite values.
    #[serde(default)]
    pub query_vector: Vec<f32>,
    /// How many hits to return.
    #[serde(default = "default_limit")]
    pub limit: usize,
    /// How much each signal counts.
    #[serde(default)]
    pub weights: RecallWeights,
    /// How many `memory_rel` hops the graph context walks (1..=3).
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
    /// A recall with the default weights, limit, and graph depth.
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

/// One recalled record, best first in the caller's result vector.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecallHit {
    /// Phoenix's own identifier for the memory record.
    #[serde(default)]
    pub record_id: String,
    /// The record's text.
    #[serde(default)]
    pub text: String,
    /// The blended score in `[0, 1]`. Higher is better.
    #[serde(default)]
    pub score: f32,
    /// Where the record came from (its `source_kind`), `"unknown"` when unstamped.
    #[serde(default)]
    pub source: String,
    /// When the record was created, as the engine stored it.
    #[serde(default)]
    pub at: String,
    /// The `record_id`s of the records linked to this one through `memory_rel`
    /// (both directions, `graph_depth` hops, deduplicated).
    #[serde(default)]
    pub graph_context: Vec<String>,
}

// ---------------------------------------------------------------------------
// The statement
// ---------------------------------------------------------------------------

/// The BM25 half (Play 7): the record's `content` under the stemming
/// `memory_text_analyzer`. The `@0@`/`search::score(0)` pairing is the house form of
/// the engine's match operator. `$workspace`/`$project` are `NONE` when the caller
/// left that axis empty, which turns the predicate into "no filter" — the same
/// soft-filter idiom the repository listings use.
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

/// The HNSW half: the vector table's KNN operator, prefiltered by the owner stamp.
/// The vector table carries no workspace/project columns by design (the embedding is
/// derived data), so tenancy beyond the owner is enforced when the records hydrate.
const VECTOR_CANDIDATES: &str = r#"LET $vec = (
    SELECT record_id AS id, vector::distance::knn() AS distance
    FROM memory_vector
    WHERE owner_id = $owner AND embedding <|128,256|> $v
    ORDER BY distance
    LIMIT $pool
);
"#;

/// The candidate union, deduplicated in the database.
const UNION_IDS: &str = "LET $ids = array::distinct(array::concat($lex.*.id, $vec.*.id));\n";

/// The vector-only variant of the union (no `$lex` is bound when the text half is off).
const UNION_IDS_VECTOR_ONLY: &str = "LET $ids = array::distinct($vec.*.id);\n";

/// Hydrate the candidates as records — inside the statement, in the same round-trip —
/// with the workspace/project/state predicates that make a candidate a hit, and with
/// the `memory_rel` graph context as one projection: the bidirectional traversal over
/// `graph_depth` hops, which covers incoming and outgoing edges alike. `records`
/// doubles as the graph-context subquery, bounded by the candidate pool.
fn hydration(graph_depth: u8) -> String {
    // `memory_rel` runs `memory_item <-> memory_item`, so a depth-d context is the
    // bidirectional arrow repeated d times. `graph_depth` is clamped to 1..=3 before
    // this is called, and the repeated fragment is a fixed literal: no user data is
    // ever interpolated into the traversal.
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

/// The statement's single result: the two candidate arrays and the hydrated records.
const ENVELOPE: &str = "RETURN { lexical: $lex, vector: $vec, records: $records };\n";

/// The envelope variant used when the text half is off: no `$lex` is bound, so the
/// lexical array is an empty literal.
const ENVELOPE_VECTOR_ONLY: &str = "RETURN { lexical: [], vector: $vec, records: $records };\n";

// ---------------------------------------------------------------------------
// Statement output shapes (the engine's side of the envelope)
// ---------------------------------------------------------------------------

/// One BM25 candidate, as the lexical half returns it.
#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct LexicalCandidate {
    id: String,
    bm25: f64,
}

/// One KNN candidate, as the vector half returns it.
#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct VectorCandidate {
    id: String,
    distance: f64,
}

/// One hydrated record with its graph context.
#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct RecallRecordRow {
    record_id: String,
    content: String,
    summary: Option<String>,
    source_kind: Option<String>,
    source_ref: Option<String>,
    created_at: Datetime,
    /// The `<->memory_rel<->memory_item.record_id` projection — `NONE` when the
    /// record has no `memory_rel` edges at all.
    #[serde(default)]
    graph_links: Option<Vec<Value>>,
}

/// The statement's `RETURN { ... }` value.
#[derive(Debug, Clone, Deserialize, SurrealValue)]
struct RecallEnvelope {
    #[serde(default)]
    lexical: Vec<LexicalCandidate>,
    #[serde(default)]
    vector: Vec<VectorCandidate>,
    #[serde(default)]
    records: Vec<RecallRecordRow>,
}

/// Strip the `table:` prefix and the `⟨⟩`/backtick escaping the engine adds when a
/// record id is stringified, leaving Phoenix's own key. Graph projections return the
/// neighbor's `record_id` string directly, but the engine may hand back a record id
/// value depending on the projection shape, so the decode accepts both.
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

/// Run the hybrid recall.
///
/// See the [module documentation](self) for the statement shape, the blend model,
/// and the 3.3.5 compatibility notes. One statement, one round-trip; the weighted
/// blend runs in Rust on the statement's candidate arrays.
///
/// # Errors
///
/// - [`SurrealError::Record`] when `query_vector` is not exactly
///   [`EMBEDDING_DIMENSION`] finite values.
/// - Query errors surface the failing statement, as everywhere in this crate.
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
    // The candidate pool feeds both halves; four candidates per returned hit is the
    // same pool shape the crate's RRF recall uses.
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
    // The `RETURN { ... }` is the last statement of the assembled string.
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

/// `Some(text)` when the tenancy stamp is set, `None` when the axis is unfiltered.
fn non_empty(text: &str) -> Option<&str> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

/// The deterministic weighted blend over the statement's candidate arrays.
///
/// * vector signal: the HNSW cosine distance `d` — the engine's cosine distance is
///   `1 - cosine_similarity` — becomes similarity `(1 - d)` clamped to `[0, 1]`, so
///   an orthogonal embedding scores `0` and the nearest one approaches `1`. (The
///   clamp floors the negative similarities two anti-aligned embeddings can produce;
///   "semantically opposed" and "unrelated" both score `0`.) A record the vector
///   half did not reach scores `0`.
/// * text signal: BM25 divided by the best BM25 in this recall's candidate set, so
///   the best lexical hit scores `1.0` regardless of the corpus; a record the text
///   half did not reach scores `0`.
/// * graph signal: the record's distinct `memory_rel` neighbours, saturating at
///   [`GRAPH_SCORE_SATURATION`].
///
/// The three signals are combined with the caller's weights, normalized to sum to
/// one (an all-zero weight set falls back to equal thirds), which keeps the final
/// score in `[0, 1]`. Ties break by record id so the same recall is reproducible.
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

    // The candidate union: lexical candidates first, then vector-only ones.
    // Duplicates are dropped in place. Candidates the hydration dropped (out of
    // scope, retired, missing) have no record and are excluded, which is what
    // enforces tenancy on the vector half.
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
                source: record.source_kind.clone().unwrap_or_else(|| "unknown".into()),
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

/// The record's deduplicated neighbour keys (incoming and outgoing edges alike),
/// excluding the record itself (a multi-hop walk can return to its origin).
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

/// Stamp the workspace/project tenancy axes onto one of the owner's memory records.
///
/// The memory write paths predate the project stamp, so the recall exposes the stamp
/// as its own small, owner-fenced operation: callers that run project-scoped recalls
/// stamp the records they write, legacy records stay `NONE`, and the recall's
/// `($project = NONE OR project = $project)` predicate keeps treating `NONE` as
/// "unfiltered".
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
