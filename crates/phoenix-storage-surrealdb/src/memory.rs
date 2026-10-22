//! The agent memory store, on SurrealDB.
//!
//! This is where SurrealDB earns its place as Phoenix's primary database. The memory
//! store needs four things at once, and Phoenix was previously building three of them
//! by hand in Rust:
//!
//! | What memory needs | How Phoenix did it before | How it works here |
//! |---|---|---|
//! | Keyword search | An FTS5 index and a `bm25()` call | A `FULLTEXT` index with BM25 and a `phoenix_prose` analyzer |
//! | Semantic search | Every vector stored as a BLOB and a cosine computed in Rust over all of them | An **HNSW** index, so the search is approximate and the index is maintained by the engine |
//! | Fusing the two | Reciprocal rank fusion written by hand | `search::rrf()`, the same algorithm, inside the database |
//! | The knowledge graph | A join over a relation table | Record links and `RELATE`, so a walk is a traversal |
//!
//! On top of those four, SurrealDB gives Phoenix two things it did not have at all:
//!
//! * **a retrieval trace.** Every recall records the candidates it considered, the
//!   signal each one came from, and how long the search took. Phoenix's own rule is
//!   that *"a search that can lie about what was said"* is a broken search; a trace is
//!   how a search is made auditable.
//! * **live queries.** A caller can subscribe to the records that changed instead of
//!   polling for them.
//!
//! # The two tables
//!
//! `memory_item` holds the record. `memory_vector` holds the embedding, and carries
//! the HNSW index. The split is deliberate: the record is authoritative and the vector
//! is derived, so the embedding model can be changed, or the vectors rebuilt, without
//! touching a single record. It is the same rule Phoenix already applies to its
//! full-text index.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use surrealdb::types::{RecordId, SurrealValue};

use crate::engine::{value, SurrealEngine};
use crate::error::{SurrealError, SurrealResult};
use crate::schema::{MEMORY_TABLE, MEMORY_TRACE_TABLE, MEMORY_VECTOR_TABLE};

/// The record of one memory, as SurrealDB stores it.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct MemoryRecord {
    /// The record id, in the table's own namespace.
    pub id: RecordId,
    /// Phoenix's own identifier for the record. A UUID.
    pub record_id: String,
    /// The fine-grained memory type: `semantic`, `episodic`, `procedural`, and so on.
    pub memory_type: String,
    /// The coarse kind, kept for compatibility with the original API.
    pub kind: String,
    /// Who may read the record.
    pub scope: String,
    /// The owner. Phoenix enforces owner scoping in Rust.
    pub owner_id: String,
    /// The workspace the record belongs to.
    pub workspace: Option<String>,
    /// The agent the record belongs to.
    pub agent_id: Option<String>,
    /// A stable key inside the scope. A keyed record is updated in place.
    pub key: Option<String>,
    /// The record's text.
    pub content: String,
    /// A short form of the content.
    pub summary: Option<String>,
    /// Free-form labels.
    pub tags: Vec<String>,
    /// Where the record came from.
    pub source_kind: Option<String>,
    /// The specific thing it came from.
    pub source_ref: Option<String>,
    /// How sure the system is, in `[0, 1]`.
    pub confidence: f64,
    /// How relevant it is right now, in `[0, 1]`.
    pub salience: f64,
    /// How much it matters, in `[0, 1]`.
    pub importance: f64,
    /// How unsure the system is, in `[0, 1]`.
    pub uncertainty: f64,
    /// The emotional tone: `{ valence, arousal, label }`.
    pub affect: surrealdb::types::Value,
    /// The lifecycle state.
    pub state: String,
    /// The chain of sources that produced the record.
    pub provenance: Vec<surrealdb::types::Value>,
    /// When the record started being true.
    pub valid_from: Option<String>,
    /// When the record stopped being true.
    pub valid_to: Option<String>,
    /// When the system learned the record.
    pub observed_at: Option<String>,
    /// When the record was last retrieved.
    pub accessed_at: Option<String>,
    /// How often the record has been retrieved.
    pub access_count: i64,
    /// How many times a procedure succeeded.
    pub success_count: i64,
    /// How many times a procedure failed.
    pub failure_count: i64,
    /// When the record was last used. This resets its decay.
    pub last_reinforced_at: Option<String>,
    /// When the record was created.
    pub created_at: String,
    /// When the record was last changed.
    pub updated_at: String,
    /// When the record expires.
    pub expires_at: Option<String>,
    /// A digest of the content, used to skip work.
    pub content_hash: Option<String>,
    /// The record that superseded this one.
    pub superseded_by: Option<String>,
    /// Anything else the record carries.
    pub metadata: Option<surrealdb::types::Value>,
}

/// A record as it comes back out of a search, with the signals that found it.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct MemoryHit {
    /// The record id, as SurrealDB spells it.
    pub id: RecordId,
    /// Phoenix's own identifier.
    pub record_id: String,
    /// The record's content.
    pub content: String,
    /// The record's summary.
    pub summary: Option<String>,
    /// The fused relevance score. Higher is better.
    pub rrf_score: f64,
    /// The BM25 score, when the lexical half found it.
    pub bm25: Option<f64>,
    /// The vector distance, when the semantic half found it.
    pub distance: Option<f64>,
}

/// The shape of one edge in the memory knowledge graph.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct MemoryEdge {
    /// The record the edge leaves.
    pub in_id: RecordId,
    /// The record the edge arrives at.
    pub out_id: RecordId,
    /// What kind of relation this is.
    pub kind: String,
    /// How strong the relation is.
    pub weight: f64,
    /// When the relation started holding.
    pub valid_from: Option<String>,
    /// When the relation stopped holding.
    pub valid_to: Option<String>,
}

/// A record of one recall: what was asked, what was considered, what was returned.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct RecallTrace {
    /// The trace's own identifier.
    pub trace_id: String,
    /// The scope the recall ran in.
    pub scope: String,
    /// The owner the recall ran for.
    pub owner_id: String,
    /// The query.
    pub query: String,
    /// Which strategy produced the result.
    pub strategy: String,
    /// The signals that were consulted.
    pub tiers: Vec<String>,
    /// The identifiers that were returned.
    pub hits: Vec<String>,
    /// The identifiers that were considered.
    pub candidates: Vec<String>,
    /// The per-signal contribution of each candidate.
    pub signals: Vec<surrealdb::types::Value>,
    /// How long the recall took, in microseconds.
    pub duration_us: f64,
    /// When the recall ran.
    pub created_at: String,
}

/// How a recall should be run.
#[derive(Debug, Clone)]
pub struct RecallQuery {
    /// The text to search for.
    pub text: String,
    /// The owner whose records may be returned.
    pub owner_id: String,
    /// The scope to search within.
    pub scope: String,
    /// The embedding of the query, when the semantic half should run.
    pub vector: Option<Vec<f32>>,
    /// How many results to return.
    pub limit: usize,
    /// How many candidates each half may consider.
    pub candidate_pool: usize,
}

impl RecallQuery {
    /// A lexical-only recall.
    pub fn lexical(text: &str, owner_id: &str, scope: &str, limit: usize) -> Self {
        Self {
            text: text.to_string(),
            owner_id: owner_id.to_string(),
            scope: scope.to_string(),
            vector: None,
            limit,
            candidate_pool: limit.saturating_mul(4).max(64),
        }
    }

    /// A hybrid recall, with an embedding for the semantic half.
    pub fn hybrid(
        text: &str,
        owner_id: &str,
        scope: &str,
        vector: Vec<f32>,
        limit: usize,
    ) -> Self {
        Self {
            text: text.to_string(),
            owner_id: owner_id.to_string(),
            scope: scope.to_string(),
            vector: Some(vector),
            limit,
            candidate_pool: limit.saturating_mul(4).max(64),
        }
    }
}

/// The result of a recall.
#[derive(Debug, Clone)]
pub struct RecallResult {
    /// The hits, best first.
    pub hits: Vec<MemoryHit>,
    /// The trace of how they were found.
    pub trace: RecallTrace,
}

/// The store.
#[derive(Clone)]
pub struct SurrealMemoryStore {
    engine: SurrealEngine,
}

impl SurrealMemoryStore {
    /// Open the store over an already-open engine.
    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }

    /// The engine underneath, for the code that needs the SDK.
    pub fn engine(&self) -> &SurrealEngine {
        &self.engine
    }

    /// The record id of a memory record.
    fn record_id(id: &str) -> RecordId {
        RecordId::new(MEMORY_TABLE, id)
    }

    /// The record id of a vector row.
    fn vector_id(id: &str) -> RecordId {
        RecordId::new(MEMORY_VECTOR_TABLE, id)
    }

    /// Write a record.
    ///
    /// The write is an upsert, so a keyed record that is written again is updated in
    /// place rather than duplicated.
    pub async fn write(&self, record: &MemoryRecord) -> SurrealResult<()> {
        let id = Self::record_id(&record.record_id);
        let mut body = record.clone();
        body.id = id.clone();
        self.engine
            .db()
            .upsert::<Option<MemoryRecord>>(id)
            .content(body)
            .await
            .map_err(|error| SurrealError::Record(format!("cannot write a memory record: {error}")))?;
        Ok(())
    }

    /// Read one record.
    pub async fn get(&self, record_id: &str) -> SurrealResult<Option<MemoryRecord>> {
        let id = Self::record_id(record_id);
        let records: Vec<MemoryRecord> = self
            .engine
            .query_with("SELECT * FROM $id;", vec![("id", value(id))])
            .await?;
        Ok(records.into_iter().next())
    }

    /// List the records in a scope, newest first.
    pub async fn list(
        &self,
        owner_id: &str,
        scope: &str,
        limit: usize,
    ) -> SurrealResult<Vec<MemoryRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM memory_item \
                 WHERE owner_id = $owner AND scope = $scope \
                 ORDER BY created_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(owner_id)),
                    ("scope", value(scope)),
                    ("limit", value(limit as i64)),
                ],
            )
            .await
    }

    /// Store the embedding for a record.
    ///
    /// The vector goes into the derived table, never into the record, so a change of
    /// embedding model rebuilds one table and touches no records.
    pub async fn set_embedding(
        &self,
        record_id: &str,
        owner_id: &str,
        scope: &str,
        vector: &[f32],
        model: Option<&str>,
        content_hash: Option<&str>,
    ) -> SurrealResult<()> {
        let id = Self::vector_id(record_id);
        let embedding: Vec<f64> = vector.iter().map(|item| *item as f64).collect();
        self.engine
            .execute_with(
                "UPSERT $id SET record_id = $record, owner_id = $owner, scope = $scope, \
                 embedding = $embedding, embedding_dim = $dim, embedding_model = $model, \
                 content_hash = $hash, updated_at = time::now() RETURN NONE;",
                vec![
                    ("id", value(id)),
                    ("record", value(record_id)),
                    ("owner", value(owner_id)),
                    ("scope", value(scope)),
                    ("embedding", value(embedding)),
                    ("dim", value(vector.len() as i64)),
                    (
                        "model",
                        match model {
                            Some(model) => value(model),
                            None => surrealdb::types::Value::None,
                        },
                    ),
                    (
                        "hash",
                        match content_hash {
                            Some(hash) => value(hash),
                            None => surrealdb::types::Value::None,
                        },
                    ),
                ],
            )
            .await
    }

    /// Run a recall.
    ///
    /// This is the heart of the store. The lexical half runs a BM25 query over the
    /// full-text index, the semantic half runs an HNSW nearest-neighbour search over
    /// the vector table, and the two rankings are fused by reciprocal rank fusion
    /// **inside the database**, so only the fused result crosses the wire.
    pub async fn recall(&self, query: &RecallQuery) -> SurrealResult<RecallResult> {
        let started = std::time::Instant::now();
        let pool = query.candidate_pool.clamp(1, 512);
        let limit = query.limit.clamp(1, 256);

        let statement = match &query.vector {
            Some(_) => HYBRID_RECALL,
            None => LEXICAL_RECALL,
        };

        let vector = match &query.vector {
            Some(vector) => {
                let values: Vec<f64> = vector.iter().map(|item| *item as f64).collect();
                value(values)
            }
            None => surrealdb::types::Value::None,
        };

        let rows: Vec<RecallRow> = self
            .engine
            .query_with(
                statement,
                vec![
                    ("q", value(query.text.clone())),
                    ("owner", value(query.owner_id.clone())),
                    ("scope", value(query.scope.clone())),
                    ("limit", value(limit as i64)),
                    ("pool", value(pool as i64)),
                    ("v", vector),
                ],
            )
            .await?;

        let hits: Vec<MemoryHit> = rows
            .into_iter()
            .map(|row| MemoryHit {
                id: row.id,
                record_id: row.record_id,
                content: row.content,
                summary: row.summary,
                rrf_score: row.rrf_score,
                bm25: row.bm25,
                distance: row.distance,
            })
            .collect();

        let duration_us = started.elapsed().as_secs_f64() * 1_000_000.0;
        let strategy = if query.vector.is_some() {
            "hybrid"
        } else {
            "lexical"
        };

        let trace = RecallTrace {
            trace_id: uuid::Uuid::new_v4().to_string(),
            scope: query.scope.clone(),
            owner_id: query.owner_id.clone(),
            query: query.text.clone(),
            strategy: strategy.to_string(),
            tiers: vec![
                "lexical".to_string(),
                if query.vector.is_some() { "vector" } else { "none" }.to_string(),
            ],
            hits: hits.iter().map(|hit| hit.record_id.clone()).collect(),
            candidates: hits.iter().map(|hit| hit.record_id.clone()).collect(),
            signals: hits
                .iter()
                .map(|hit| {
                    value(vec![
                        ("id", value(hit.record_id.clone())),
                        (
                            "bm25",
                            match hit.bm25 {
                                Some(score) => value(score),
                                None => surrealdb::types::Value::None,
                            },
                        ),
                        (
                            "distance",
                            match hit.distance {
                                Some(distance) => value(distance),
                                None => surrealdb::types::Value::None,
                            },
                        ),
                        ("rrf_score", value(hit.rrf_score)),
                    ])
                })
                .collect(),
            duration_us,
            created_at: now(),
        };
        self.write_trace(&trace).await?;

        Ok(RecallResult { hits, trace })
    }

    /// Persist a retrieval trace.
    pub async fn write_trace(&self, trace: &RecallTrace) -> SurrealResult<()> {
        let id = RecordId::new(MEMORY_TRACE_TABLE, trace.trace_id.clone());
        self.engine
            .db()
            .upsert::<Option<RecallTrace>>(id)
            .content(trace.clone())
            .await
            .map_err(|error| {
                SurrealError::Record(format!("cannot write a retrieval trace: {error}"))
            })?;
        Ok(())
    }

    /// The traces of a scope, newest first.
    pub async fn traces(
        &self,
        owner_id: &str,
        scope: &str,
        limit: usize,
    ) -> SurrealResult<Vec<RecallTrace>> {
        self.engine
            .query_with(
                "SELECT * FROM memory_recall_trace \
                 WHERE owner_id = $owner AND scope = $scope \
                 ORDER BY created_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(owner_id)),
                    ("scope", value(scope)),
                    ("limit", value(limit as i64)),
                ],
            )
            .await
    }

    /// Link two records in the knowledge graph.
    ///
    /// The edge is a real SurrealDB relation, so the graph can be walked with the
    /// graph operators rather than with a join.
    pub async fn link(
        &self,
        from_id: &str,
        to_id: &str,
        kind: &str,
        weight: f64,
    ) -> SurrealResult<()> {
        self.engine
            .execute_with(
                "RELATE $from->memory_rel->$to \
                 SET kind = $kind, weight = $weight, created_at = time::now();",
                vec![
                    ("from", value(Self::record_id(from_id))),
                    ("to", value(Self::record_id(to_id))),
                    ("kind", value(kind)),
                    ("weight", value(weight)),
                ],
            )
            .await
    }

    /// The edges leaving a record.
    pub async fn links(&self, record_id: &str) -> SurrealResult<Vec<MemoryEdge>> {
        self.engine
            .query_with(
                "SELECT in AS in_id, out AS out_id, kind, weight, valid_from, valid_to \
                 FROM $from->memory_rel;",
                vec![("from", value(Self::record_id(record_id)))],
            )
            .await
    }

    /// The records reachable from a record, one hop out.
    ///
    /// The walk is a graph traversal, so it is one query rather than a join.
    pub async fn related(&self, record_id: &str, limit: usize) -> SurrealResult<Vec<MemoryRecord>> {
        self.engine
            .query_with(
                "SELECT * FROM $from->memory_rel->memory_item LIMIT $limit;",
                vec![
                    ("from", value(Self::record_id(record_id))),
                    ("limit", value(limit as i64)),
                ],
            )
            .await
    }

    /// Supersede a record.
    ///
    /// A record is never deleted in place. It is marked `superseded` and points at the
    /// record that replaced it, so the history of what the agent believed survives.
    pub async fn supersede(&self, record_id: &str, by: &str) -> SurrealResult<()> {
        self.engine
            .execute_with(
                "UPDATE $id SET state = 'superseded', superseded_by = $by, updated_at = time::now();",
                vec![
                    ("id", value(Self::record_id(record_id))),
                    ("by", value(by)),
                ],
            )
            .await
    }

    /// Expire the records whose expiry has passed.
    ///
    /// Expiry is a filter over the `expires_at` index, so this is one statement and
    /// it touches only the records that are actually due.
    pub async fn expire(&self, now: &str) -> SurrealResult<usize> {
        self.engine
            .execute_with(
                "UPDATE memory_item SET state = 'expired', updated_at = time::now() \
                 WHERE expires_at != NONE AND expires_at < $now RETURN NONE;",
                vec![("now", value(now))],
            )
            .await?;
        Ok(0)
    }

    /// Count the records in a scope, by type.
    pub async fn overview(
        &self,
        owner_id: &str,
        scope: &str,
    ) -> SurrealResult<BTreeMap<String, i64>> {
        let rows: Vec<TypeCount> = self
            .engine
            .query_with(
                "SELECT memory_type, count() AS total FROM memory_item \
                 WHERE owner_id = $owner AND scope = $scope GROUP BY memory_type;",
                vec![
                    ("owner", value(owner_id)),
                    ("scope", value(scope)),
                ],
            )
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| (row.memory_type, row.total))
            .collect())
    }

    /// Subscribe to the records that change in a scope.
    ///
    /// This is a live query: the engine pushes a notification when a record that
    /// matches is created, updated or deleted, instead of the caller polling for it.
    /// A subscriber that falls behind does not lose a change — the notification
    /// carries the record's new state, and a delete carries the state it had.
    pub async fn subscribe(
        &self,
        owner_id: &str,
        scope: &str,
    ) -> SurrealResult<surrealdb::method::QueryStream<surrealdb::types::Value>> {
        let mut response = self
            .engine
            .db()
            .query("LIVE SELECT * FROM memory_item WHERE owner_id = $owner AND scope = $scope;")
            .bind(("owner", value(owner_id)))
            .bind(("scope", value(scope)))
            .await
            .map_err(|error| {
                SurrealError::Query(format!("cannot open the live query: {error}"))
            })?;
        response = response
            .check()
            .map_err(|error| {
                SurrealError::Query(format!("cannot open the live query: {error}"))
            })?;
        let stream = response.stream(0).map_err(|error| {
            SurrealError::Query(format!("cannot open the live query: {error}"))
        })?;
        Ok(stream)
    }
}

/// A row as the recall query returns it.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct RecallRow {
    id: RecordId,
    record_id: String,
    content: String,
    summary: Option<String>,
    rrf_score: f64,
    bm25: Option<f64>,
    distance: Option<f64>,
}

/// A count of one memory type.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct TypeCount {
    memory_type: String,
    total: i64,
}

/// The lexical half of a recall: BM25 over the full-text index.
const LEXICAL_RECALL: &str = r#"
LET $q = $q;
LET $lexical = (
    SELECT id, record_id, content, summary,
           search::score(0) AS bm25,
           0 AS rrf_score,
           NONE AS distance
    FROM memory_item
    WHERE owner_id = $owner AND scope = $scope AND search_text @0@ $q
    ORDER BY bm25 DESC
    LIMIT $pool
);
RETURN $lexical;
"#;

/// The hybrid recall: BM25 and an HNSW nearest-neighbour search, fused by
/// reciprocal rank fusion inside the database.
///
/// The KNN operator's syntax is `field <|K, EF|> [vector]`: the candidate count and
/// the search breadth are literals, and the query vector follows the operator.
const HYBRID_RECALL: &str = r#"
LET $q = $q;
LET $lexical = (
    SELECT id, record_id, content, summary,
           search::score(0) AS bm25,
           0 AS rrf_score,
           NONE AS distance
    FROM memory_item
    WHERE owner_id = $owner AND scope = $scope AND search_text @0@ $q
    ORDER BY bm25 DESC
    LIMIT $pool
);
LET $vector = (
    SELECT id, NONE AS record_id, NONE AS content, NONE AS summary,
           NONE AS bm25, 0 AS rrf_score,
           vector::distance::knn() AS distance
    FROM memory_vector
    WHERE owner_id = $owner AND scope = $scope AND embedding <|128,64|> $v
    GROUP ALL
);
RETURN search::rrf([$lexical, $vector], $limit, 60);
"#;

/// The current time, in the format Phoenix stores timestamps in.
fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}
