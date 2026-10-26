use std::sync::Arc;

use async_trait::async_trait;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::{MemoryError, RecallHit, RecallMode, RecallQuery, Retriever, Result};

/// Dense-vector retrieval. Embeds the query with the registered local embedder,
/// then KNN over `memory_vector` (joined to scoped `memory_item`).
pub struct VectorHnswRetriever {
    backend: Arc<SurrealDbBackend>,
}

impl VectorHnswRetriever {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self {
        Self { backend }
    }
}

#[async_trait]
impl Retriever for VectorHnswRetriever {
    fn mode(&self) -> RecallMode {
        RecallMode::Vector
    }

    async fn recall<T: DeserializeOwned + Send + Sync>(
        &self,
        query: &RecallQuery,
    ) -> Result<Vec<RecallHit<T>>> {
        let emb = self
            .backend
            .embedder()
            .ok_or_else(|| MemoryError::Unsupported("no embedder registered".into()))?;
        let vec = match &query.vector {
            Some(v) => v.clone(),
            None => emb.embed(&query.text).await?,
        };
        let scored = self
            .backend
            .vector_search(&vec, &query.context.owner, &query.context.scope, query.limit)
            .await?;
        // Hydrate full records by id.
        let mut hits = Vec::new();
        for (id, score) in scored {
            if let Some(rec) = self.backend.get::<T>(&query.context, &id).await? {
                hits.push(RecallHit {
                    record: rec,
                    score,
                    mode: RecallMode::Vector,
                });
            }
        }
        Ok(hits)
    }
}
