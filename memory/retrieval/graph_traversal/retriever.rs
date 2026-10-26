use std::sync::Arc;

use async_trait::async_trait;
use serde::de::DeserializeOwned;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::{MemoryError, RecallHit, RecallMode, RecallQuery, Retriever, Result};

/// Expands the seed records through relevant graph edges with depth ≤ 2 and a
/// strict fan-out cap; excludes out-of-scope / forgotten facts.
pub struct GraphTraversalRetriever {
    backend: Arc<SurrealDbBackend>,
}

impl GraphTraversalRetriever {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self {
        Self { backend }
    }
}

#[async_trait]
impl Retriever for GraphTraversalRetriever {
    fn mode(&self) -> RecallMode {
        RecallMode::Graph
    }

    async fn recall<T: DeserializeOwned + Send + Sync>(
        &self,
        query: &RecallQuery,
    ) -> Result<Vec<RecallHit<T>>> {
        let seed = query
            .key
            .clone()
            .or_else(|| query.text.clone().into().into())
            .ok_or_else(|| MemoryError::Validation("graph traversal requires a seed id".into()))?;
        let hops = query.hops.unwrap_or(2).min(2);
        let ids = self
            .backend
            .expand(&seed, hops, &query.context.owner, &query.context.scope)
            .await?;
        let mut hits = Vec::new();
        for id in ids.into_iter().take(query.limit) {
            if let Some(rec) = self.backend.get::<T>(&query.context, &id).await? {
                hits.push(RecallHit {
                    record: rec,
                    score: 0.75,
                    mode: RecallMode::Graph,
                });
            }
        }
        Ok(hits)
    }
}
