use std::sync::Arc;

use async_trait::async_trait;
use serde::de::DeserializeOwned;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::{RecallHit, RecallMode, RecallQuery, Retriever, Result};
use crate::retrieval::exact_keyed::ExactKeyedRetriever;
use crate::retrieval::lexical_bm25::LexicalBm25Retriever;
use crate::retrieval::vector_hnsw::VectorHnswRetriever;

const RRF_K: usize = 60;

/// Fuses lexical (BM25) and vector (KNN) rank lists with Reciprocal Rank Fusion.
/// The fusion happens in Rust (single fused list crosses the wire), matching the
/// project's "fuse only after fixtures pass" rule.
pub struct HybridRrfRetriever {
    exact: ExactKeyedRetriever,
    lexical: LexicalBm25Retriever,
    vector: VectorHnswRetriever,
}

impl HybridRrfRetriever {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self {
        Self {
            exact: ExactKeyedRetriever::new(backend.clone()),
            lexical: LexicalBm25Retriever::new(backend.clone()),
            vector: VectorHnswRetriever::new(backend),
        }
    }

    fn rrf_score(rank: usize) -> f32 {
        1.0 / (RRF_K as f32 + rank as f32 + 1.0)
    }
}

#[async_trait]
impl Retriever for HybridRrfRetriever {
    fn mode(&self) -> RecallMode {
        RecallMode::Hybrid
    }

    async fn recall<T: DeserializeOwned + Send + Sync>(
        &self,
        query: &RecallQuery,
    ) -> Result<Vec<RecallHit<T>>> {
        // Exact key short-circuit.
        if query.key.is_some() {
            return self.exact.recall(query).await;
        }
        let mut lexical = self.lexical.recall(query).await?;
        let mut vector = self.vector.recall(query).await?;
        lexical.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
        vector.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));

        use std::collections::HashMap;
        let mut fused: HashMap<String, (f32, RecallHit<T>)> = HashMap::new();
        for (rank, hit) in lexical.iter().enumerate() {
            let e = fused.entry(hit.record.id.clone()).or_insert_with(|| {
                (0.0, hit.clone())
            });
            e.0 += Self::rrf_score(rank);
        }
        for (rank, hit) in vector.iter().enumerate() {
            let e = fused.entry(hit.record.id.clone()).or_insert_with(|| {
                (0.0, hit.clone())
            });
            e.0 += Self::rrf_score(rank);
        }
        let mut out: Vec<RecallHit<T>> = fused.into_values().map(|(_, h)| h).collect();
        out.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
        out.truncate(query.limit);
        // Store fused RRF score on the hit.
        for (i, hit) in out.iter_mut().enumerate() {
            hit.score = Self::rrf_score(i);
            hit.mode = RecallMode::Hybrid;
        }
        Ok(out)
    }
}
