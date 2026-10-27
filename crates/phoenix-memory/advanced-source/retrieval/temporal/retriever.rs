use std::sync::Arc;

use async_trait::async_trait;
use serde::de::DeserializeOwned;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::{RecallHit, RecallMode, RecallQuery, Retriever, Result, Timestamp};

/// Returns records whose validity interval covers the query time. The query time
/// comes from `RecallQuery.text` parsed as a millis timestamp, else "now".
pub struct TemporalRetriever {
    backend: Arc<SurrealDbBackend>,
}

impl TemporalRetriever {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self {
        Self { backend }
    }
}

#[async_trait]
impl Retriever for TemporalRetriever {
    fn mode(&self) -> RecallMode {
        RecallMode::Temporal
    }

    async fn recall<T: DeserializeOwned + Send + Sync>(
        &self,
        query: &RecallQuery,
    ) -> Result<Vec<RecallHit<T>>> {
        let t = if let Ok(ms) = query.text.parse::<i64>() {
            Timestamp(ms)
        } else {
            Timestamp::now()
        };
        let ids = self
            .backend
            .valid_at(t, &query.context.owner, &query.context.scope)
            .await?;
        let mut hits = Vec::new();
        for id in ids.into_iter().take(query.limit) {
            if let Some(rec) = self.backend.get::<T>(&query.context, &id).await? {
                hits.push(RecallHit {
                    record: rec,
                    score: 0.8,
                    mode: RecallMode::Temporal,
                });
            }
        }
        Ok(hits)
    }
}
