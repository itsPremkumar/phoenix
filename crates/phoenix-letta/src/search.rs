//! Message search: finding a past conversation.
//!
//! Phoenix already searches the agent's *memory* — the records it decided were
//! worth keeping. This module searches the other thing: the **transcript**. Every
//! message an agent ever sent or received, across every thread and every agent,
//! findable by what was said.
//!
//! # Three ways to search
//!
//! | Mode | What it uses | What it finds |
//! |---|---|---|
//! | `lexical` | A full-text index with BM25 | The exact identifier, the exact error message, the exact name. |
//! | `vector` | An HNSW index over the embedding | The same thing said in different words. |
//! | `hybrid` | Both, fused by reciprocal rank fusion | Everything, ranked. |
//!
//! The hybrid mode is the default because the two halves fail in different places.
//! A keyword search misses "the place where we retry the upload" when the
//! transcript said "the endpoint that stutters"; a vector search misses an
//! identifier nobody would ever paraphrase, like `ERR_UPLOAD_4093`. Fusing them
//! keeps both.
//!
//! The fusion happens **inside the database**, with `search::rrf()`, so only the
//! fused result crosses the wire. The same algorithm, the same constant (`60`),
//! as the memory store uses — two searches that rank differently for no reason are
//! worse than one search that is slightly worse.
//!
//! # The index is derived
//!
//! The search table is a projection of the transcript, not the transcript itself.
//! It can be rebuilt at any time from the messages, and the embedding can be
//! replaced without touching a message. That is the same rule the memory store
//! follows: the record is authoritative and the index is derived.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::LettaResult;
use crate::schema::{MESSAGE_SEARCH_TABLE, MESSAGE_SEARCH_VECTOR_TABLE};
use crate::store::LettaStore;

/// The reciprocal-rank-fusion constant.
///
/// Sixty is the value the reference implementation uses and the value the memory
/// store uses. It is the point at which a rank's contribution has decayed enough
/// that a much better result below it can still overtake a much worse result above
/// it.
pub const RRF_K: f64 = 60.0;

/// How a search should run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchMode {
    /// The keyword half only.
    Lexical,
    /// The semantic half only.
    Vector,
    /// Both halves, fused.
    Hybrid,
}

impl SearchMode {
    /// The mode's name.
    pub fn as_str(self) -> &'static str {
        match self {
            SearchMode::Lexical => "lexical",
            SearchMode::Vector => "vector",
            SearchMode::Hybrid => "hybrid",
        }
    }

    /// Parse a mode name.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "lexical" => Some(SearchMode::Lexical),
            "vector" => Some(SearchMode::Vector),
            "hybrid" => Some(SearchMode::Hybrid),
            _ => None,
        }
    }
}

/// A message, as the search index holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageEntry {
    /// The message's own identifier.
    pub message_id: String,
    /// The thread it belongs to.
    pub thread_id: String,
    /// The run it belongs to.
    pub run_id: Option<String>,
    /// The agent that produced it.
    pub agent_id: Option<String>,
    /// Who said it: `user`, `assistant`, `tool` or `system`.
    pub role: String,
    /// What was said.
    pub content: String,
    /// The owner.
    pub owner_id: String,
    /// The scope.
    pub scope: String,
    /// When it was said.
    pub created_at: String,
}

/// A search result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MessageHit {
    /// The message.
    pub message_id: String,
    /// The thread it belongs to.
    pub thread_id: String,
    /// The run it belongs to.
    pub run_id: Option<String>,
    /// The agent that produced it.
    pub agent_id: Option<String>,
    /// Who said it.
    pub role: String,
    /// What was said.
    pub content: String,
    /// When it was said.
    pub created_at: String,
    /// The fused score, when the search was hybrid.
    pub rrf_score: Option<f64>,
    /// The keyword score, when the keyword half found it.
    pub bm25: Option<f64>,
    /// The vector distance, when the semantic half found it.
    pub distance: Option<f64>,
}

/// How a search should run.
#[derive(Debug, Clone)]
pub struct SearchQuery {
    /// What to search for.
    pub text: String,
    /// The owner whose messages may be returned.
    pub owner_id: String,
    /// The scope to search within.
    pub scope: String,
    /// The embedding of the query, when the semantic half should run.
    pub vector: Option<Vec<f32>>,
    /// How many results to return.
    pub limit: usize,
    /// How many candidates each half may consider.
    pub candidate_pool: usize,
    /// Which halves to run.
    pub mode: SearchMode,
}

impl SearchQuery {
    /// A lexical search.
    pub fn lexical(text: &str, owner_id: &str, scope: &str, limit: usize) -> Self {
        Self {
            text: text.to_string(),
            owner_id: owner_id.to_string(),
            scope: scope.to_string(),
            vector: None,
            limit,
            candidate_pool: limit.saturating_mul(4).max(64),
            mode: SearchMode::Lexical,
        }
    }

    /// A hybrid search.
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
            mode: SearchMode::Hybrid,
        }
    }
}

/// The outcome of a search.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchOutcome {
    /// The hits, best first.
    pub hits: Vec<MessageHit>,
    /// Which strategy produced the result.
    pub strategy: String,
    /// How long the search took, in microseconds.
    pub duration_us: f64,
    /// How many candidates each half considered.
    pub candidates: usize,
}

/// The lexical search: BM25 over the full-text index.
const LEXICAL_SEARCH: &str = r#"
SELECT id, message_id, thread_id, run_id, agent_id, role, content, created_at,
       search::score(0) AS bm25,
       NONE AS rrf_score,
       NONE AS distance
FROM message_search
WHERE owner_id = $owner AND scope = $scope AND content @0@ $q
ORDER BY bm25 DESC
LIMIT $pool;
"#;

/// The hybrid search: BM25 and an HNSW nearest-neighbour search, fused inside the
/// database.
const HYBRID_SEARCH: &str = r#"
LET $lexical = (
    SELECT id, message_id, thread_id, run_id, agent_id, role, content, created_at,
           search::score(0) AS bm25,
           NONE AS rrf_score,
           NONE AS distance
    FROM message_search
    WHERE owner_id = $owner AND scope = $scope AND content @0@ $q
    ORDER BY bm25 DESC
    LIMIT $pool
);
LET $vector = (
    SELECT id, NONE AS message_id, NONE AS thread_id, NONE AS run_id, NONE AS agent_id,
           NONE AS role, NONE AS content, NONE AS created_at,
           NONE AS bm25, NONE AS rrf_score,
           vector::distance::knn() AS distance
    FROM message_search_vector
    WHERE owner_id = $owner AND scope = $scope AND embedding <|128,64|> $v
    GROUP ALL
);
RETURN search::rrf([$lexical, $vector], $limit, 60);
"#;

/// A row of the search result, as the engine returns it.
#[derive(Debug, Clone, Deserialize)]
struct SearchRow {
    #[serde(default)]
    message_id: String,
    #[serde(default)]
    thread_id: String,
    #[serde(default)]
    run_id: Option<String>,
    #[serde(default)]
    agent_id: Option<String>,
    #[serde(default)]
    role: String,
    #[serde(default)]
    content: String,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    rrf_score: Option<f64>,
    #[serde(default)]
    bm25: Option<f64>,
    #[serde(default)]
    distance: Option<f64>,
}

/// The store of the searchable transcript.
#[derive(Clone)]
pub struct MessageSearchStore {
    store: LettaStore,
}

impl MessageSearchStore {
    /// Open the store.
    pub fn new(store: LettaStore) -> Self {
        Self { store }
    }

    /// The store underneath.
    pub fn store(&self) -> &LettaStore {
        &self.store
    }

    /// Index a message.
    pub async fn index(&self, entry: &MessageEntry) -> LettaResult<()> {
        let key = crate::blocks::block_key(&entry.owner_id, &entry.scope, &entry.message_id);
        let body = serde_json::json!({
            "message_id": entry.message_id,
            "thread_id": entry.thread_id,
            "run_id": entry.run_id,
            "agent_id": entry.agent_id,
            "role": entry.role,
            "content": entry.content,
            "owner_id": entry.owner_id,
            "scope": entry.scope,
            "created_at": entry.created_at,
        });
        self.store
            .engine()
            .upsert(MESSAGE_SEARCH_TABLE, &key, body)
            .await
    }

    /// Index a batch of messages.
    pub async fn index_batch(&self, entries: &[MessageEntry]) -> LettaResult<()> {
        for entry in entries {
            self.index(entry).await?;
        }
        Ok(())
    }

    /// Store the embedding of a message.
    pub async fn set_embedding(
        &self,
        message_id: &str,
        owner_id: &str,
        scope: &str,
        vector: &[f32],
        model: Option<&str>,
    ) -> LettaResult<()> {
        let key = crate::blocks::block_key(owner_id, scope, message_id);
        let body = serde_json::json!({
            "message_id": message_id,
            "owner_id": owner_id,
            "scope": scope,
            "embedding": vector,
            "embedding_dim": vector.len() as i64,
            "embedding_model": model,
            "updated_at": crate::time::now(),
        });
        self.store
            .engine()
            .upsert(MESSAGE_SEARCH_VECTOR_TABLE, &key, body)
            .await
    }

    /// Remove a message from the index.
    pub async fn remove(&self, owner_id: &str, scope: &str, message_id: &str) -> LettaResult<()> {
        let key = crate::blocks::block_key(owner_id, scope, message_id);
        self.store
            .engine()
            .delete(MESSAGE_SEARCH_TABLE, &key)
            .await
    }

    /// Run a search.
    pub async fn search(&self, query: &SearchQuery) -> LettaResult<SearchOutcome> {
        let started = std::time::Instant::now();
        let limit = query.limit.clamp(1, 256);
        let pool = query.candidate_pool.clamp(1, 512);

        let use_vector = matches!(query.mode, SearchMode::Vector | SearchMode::Hybrid)
            && query.vector.is_some();
        let statement = if use_vector {
            HYBRID_SEARCH
        } else {
            LEXICAL_SEARCH
        };

        let vector = match &query.vector {
            Some(values) => serde_json::json!(values),
            None => serde_json::Value::Null,
        };

        let rows: Vec<SearchRow> = self
            .store
            .engine()
            .query_with(
                statement,
                serde_json::json!({
                    "q": query.text,
                    "owner": query.owner_id,
                    "scope": query.scope,
                    "limit": limit as i64,
                    "pool": pool as i64,
                    "v": vector,
                }),
            )
            .await?;

        let hits: Vec<MessageHit> = rows
            .into_iter()
            .filter(|row| !row.message_id.is_empty())
            .map(|row| MessageHit {
                message_id: row.message_id,
                thread_id: row.thread_id,
                run_id: row.run_id,
                agent_id: row.agent_id,
                role: row.role,
                content: row.content,
                created_at: row.created_at,
                rrf_score: row.rrf_score,
                bm25: row.bm25,
                distance: row.distance,
            })
            .collect();

        let strategy = match query.mode {
            SearchMode::Lexical => "lexical",
            SearchMode::Vector => "vector",
            SearchMode::Hybrid if use_vector => "hybrid",
            SearchMode::Hybrid => "lexical",
        };

        Ok(SearchOutcome {
            hits,
            strategy: strategy.to_string(),
            duration_us: started.elapsed().as_secs_f64() * 1_000_000.0,
            candidates: pool,
        })
    }

    /// How many messages are indexed for an owner.
    pub async fn count(&self, owner_id: &str, scope: &str) -> LettaResult<BTreeMap<String, i64>> {
        #[derive(Deserialize)]
        struct Row {
            role: String,
            count: i64,
        }

        let rows: Vec<Row> = self
            .store
            .engine()
            .query_with(
                "SELECT role, count() AS count FROM message_search \
                 WHERE owner_id = $owner AND scope = $scope \
                 GROUP BY role;",
                serde_json::json!({ "owner": owner_id, "scope": scope }),
            )
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| (row.role, row.count))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mode_round_trips() {
        for mode in [
            SearchMode::Lexical,
            SearchMode::Vector,
            SearchMode::Hybrid,
        ] {
            assert_eq!(SearchMode::parse(mode.as_str()), Some(mode));
        }
        assert_eq!(SearchMode::parse("nonsense"), None);
    }

    #[test]
    fn a_lexical_query_has_no_vector() {
        let query = SearchQuery::lexical("retry", "owner", "workspace", 10);
        assert!(query.vector.is_none());
        assert_eq!(query.mode, SearchMode::Lexical);
        assert_eq!(query.candidate_pool, 64);
    }

    #[test]
    fn a_hybrid_query_carries_the_vector() {
        let query = SearchQuery::hybrid("retry", "owner", "workspace", vec![0.1, 0.2], 10);
        assert!(query.vector.is_some());
        assert_eq!(query.mode, SearchMode::Hybrid);
    }
}
