use std::sync::Arc;

use async_trait::async_trait;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::{MemoryError, RecallHit, RecallMode, RecallQuery, Retriever, Result};

/// BM25 / full-text retrieval over the `text` field, scoped by owner+scope.
pub struct LexicalBm25Retriever {
    backend: Arc<SurrealDbBackend>,
}

impl LexicalBm25Retriever {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self {
        Self { backend }
    }
}

#[async_trait]
impl Retriever for LexicalBm25Retriever {
    fn mode(&self) -> RecallMode {
        RecallMode::Lexical
    }

    async fn recall<T: DeserializeOwned + Send + Sync>(
        &self,
        query: &RecallQuery,
    ) -> Result<Vec<RecallHit<T>>> {
        if query.text.is_empty() {
            return Ok(Vec::new());
        }
        let mut res = self
            .backend
            .db()
            .query(
                "SELECT * FROM memory_item \
                 WHERE owner = $owner AND scope = $scope AND state = 'active' \
                 AND text @0@ $q \
                 ORDER BY score DESC LIMIT $limit",
            )
            .bind(("owner", query.context.owner.clone()))
            .bind(("scope", query.context.scope.clone()))
            .bind(("q", query.text.clone()))
            .bind(("limit", query.limit as i64))
            .await
            .map_err(|e| MemoryError::Retrieval(e.to_string()))?;

        let rows: Vec<Value> = res
            .take(0)
            .map_err(|e| MemoryError::Retrieval(e.to_string()))?;
        Ok(rows
            .into_iter()
            .filter_map(|v| {
                let id = v.get("id")?.as_str()?.to_string();
                let value = v.get("content")?.clone();
                let t: T = serde_json::from_value(value).ok()?;
                // Best-effort reconstruction of a minimal record.
                let record = crate::core::MemoryRecord {
                    id,
                    owner: query.context.owner.clone(),
                    scope: query.context.scope.clone(),
                    kind: crate::core::MemoryKind::from_str(
                        v.get("kind")?.as_str().unwrap_or("knowledge"),
                    )
                    .unwrap_or(crate::core::MemoryKind::Knowledge),
                    tier: crate::core::CognitiveTier::Semantic,
                    value: t,
                    provenance: crate::core::Provenance::default(),
                    temporal: crate::core::TriTemporal::default(),
                    confidence: v.get("confidence")?.as_f64()? as f32,
                    state: crate::core::LifecycleState::Active,
                    revision: 0,
                    created_at: crate::core::Timestamp(0),
                    updated_at: crate::core::Timestamp(0),
                    embedding_status: crate::core::EmbeddingStatus::Pending,
                };
                Some(RecallHit {
                    record,
                    score: 0.9,
                    mode: RecallMode::Lexical,
                })
            })
            .collect())
    }
}
