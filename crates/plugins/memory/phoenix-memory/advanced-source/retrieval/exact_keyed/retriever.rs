use std::sync::Arc;

use async_trait::async_trait;
use serde::de::DeserializeOwned;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::{MemoryError, RecallHit, RecallMode, RecallQuery, Retriever, Result};

/// Deterministic key/ID lookup. Always first in the retrieval ladder.
pub struct ExactKeyedRetriever {
    backend: Arc<SurrealDbBackend>,
}

impl ExactKeyedRetriever {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self {
        Self { backend }
    }
}

#[async_trait]
impl Retriever for ExactKeyedRetriever {
    fn mode(&self) -> RecallMode {
        RecallMode::ExactKeyed
    }

    async fn recall<T: DeserializeOwned + Send + Sync>(
        &self,
        query: &RecallQuery,
    ) -> Result<Vec<RecallHit<T>>> {
        let key = query
            .key
            .clone()
            .ok_or_else(|| MemoryError::Validation("exact_keyed requires `key`".into()))?;
        match self.backend.get::<T>(&query.context, &key).await? {
            Some(record) => Ok(vec![RecallHit {
                record,
                score: 1.0,
                mode: RecallMode::ExactKeyed,
            }]),
            None => Ok(Vec::new()),
        }
    }
}
