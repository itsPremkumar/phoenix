use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::letta::error::LettaResult;
use crate::letta::schema::{MESSAGE_SEARCH_TABLE, MESSAGE_SEARCH_VECTOR_TABLE};
use crate::letta::store::LettaStore;

pub const RRF_K: f64 = 60.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchMode {
    Lexical,
    Vector,
    Hybrid,
}

impl SearchMode {
    pub fn as_str(self) -> &'static str {
        match self {
            SearchMode::Lexical => "lexical",
            SearchMode::Vector => "vector",
            SearchMode::Hybrid => "hybrid",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "lexical" => Some(SearchMode::Lexical),
            "vector" => Some(SearchMode::Vector),
            "hybrid" => Some(SearchMode::Hybrid),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageEntry {
    pub message_id: String,
    pub thread_id: String,
    pub run_id: Option<String>,
    pub agent_id: Option<String>,
    pub role: String,
    pub content: String,
    pub owner_id: String,
    pub scope: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MessageHit {
    pub message_id: String,
    pub thread_id: String,
    pub run_id: Option<String>,
    pub agent_id: Option<String>,
    pub role: String,
    pub content: String,
    pub created_at: String,
    pub rrf_score: Option<f64>,
    pub bm25: Option<f64>,
    pub distance: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct SearchQuery {
    pub text: String,
    pub owner_id: String,
    pub scope: String,
    pub vector: Option<Vec<f32>>,
    pub limit: usize,
    pub candidate_pool: usize,
    pub mode: SearchMode,
}

impl SearchQuery {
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

    pub fn hybrid(text: &str, owner_id: &str, scope: &str, vector: Vec<f32>, limit: usize) -> Self {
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchOutcome {
    pub hits: Vec<MessageHit>,
    pub strategy: String,
    pub duration_us: f64,
    pub candidates: usize,
}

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

#[derive(Clone)]
pub struct MessageSearchStore {
    store: LettaStore,
}

impl MessageSearchStore {
    pub fn new(store: LettaStore) -> Self {
        Self { store }
    }

    pub fn store(&self) -> &LettaStore {
        &self.store
    }

    pub async fn index(&self, entry: &MessageEntry) -> LettaResult<()> {
        let key = crate::letta::blocks::block_key(&entry.owner_id, &entry.scope, &entry.message_id);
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

    pub async fn index_batch(&self, entries: &[MessageEntry]) -> LettaResult<()> {
        for entry in entries {
            self.index(entry).await?;
        }
        Ok(())
    }

    pub async fn set_embedding(
        &self,
        message_id: &str,
        owner_id: &str,
        scope: &str,
        vector: &[f32],
        model: Option<&str>,
    ) -> LettaResult<()> {
        let key = crate::letta::blocks::block_key(owner_id, scope, message_id);
        let body = serde_json::json!({
            "message_id": message_id,
            "owner_id": owner_id,
            "scope": scope,
            "embedding": vector,
            "embedding_dim": vector.len() as i64,
            "embedding_model": model,
            "updated_at": crate::letta::time::now(),
        });
        self.store
            .engine()
            .upsert(MESSAGE_SEARCH_VECTOR_TABLE, &key, body)
            .await
    }

    pub async fn remove(&self, owner_id: &str, scope: &str, message_id: &str) -> LettaResult<()> {
        let key = crate::letta::blocks::block_key(owner_id, scope, message_id);
        self.store.engine().delete(MESSAGE_SEARCH_TABLE, &key).await
    }

    pub async fn search(&self, query: &SearchQuery) -> LettaResult<SearchOutcome> {
        let started = std::time::Instant::now();
        let limit = query.limit.clamp(1, 256);
        let pool = query.candidate_pool.clamp(1, 512);

        let use_vector =
            matches!(query.mode, SearchMode::Vector | SearchMode::Hybrid) && query.vector.is_some();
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
        Ok(rows.into_iter().map(|row| (row.role, row.count)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mode_round_trips() {
        for mode in [SearchMode::Lexical, SearchMode::Vector, SearchMode::Hybrid] {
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
