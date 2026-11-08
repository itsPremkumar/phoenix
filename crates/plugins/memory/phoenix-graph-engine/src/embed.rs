//! The offline embedder of last resort.
//!
//! Graph engineering needs vectors for its hybrid candidate generation, and it
//! must work with no API key, no network and no GPU. This embedder hashes word
//! and character-trigram features into a fixed-width signed vector and
//! normalizes it — the same technique as Phoenix's memory store. It captures
//! lexical overlap well and paraphrase poorly; a configured provider embedder
//! replaces it through the same `Embedder` trait.

use async_trait::async_trait;
use phoenix_models::embeddings::Embedder;

/// The dimension the graph schema's HNSW indexes are declared at.
pub const GRAPH_EMBEDDING_DIMENSION: usize = 384;

/// A deterministic feature-hashing embedder.
#[derive(Debug, Clone)]
pub struct HashingEmbedder {
    dimensions: usize,
    model_name: String,
}

impl HashingEmbedder {
    /// An embedder at the schema's vector dimension.
    pub fn new() -> Self {
        HashingEmbedder {
            dimensions: GRAPH_EMBEDDING_DIMENSION,
            model_name: "graph-hashing-v1".to_string(),
        }
    }

    /// The embedding, without the async wrapper.
    pub fn embed_sync(&self, text: &str) -> Vec<f32> {
        let mut vector = vec![0f32; self.dimensions];
        let lowered = text.to_lowercase();
        let mut tokens: Vec<String> = Vec::new();
        for token in lowered.split(|c: char| !c.is_alphanumeric()) {
            if token.chars().count() >= 2 {
                tokens.push(token.to_string());
            }
        }
        // Character trigrams tolerate morphology and typos.
        let mut features = tokens.clone();
        for token in &tokens {
            for chunk in token.as_bytes().chunks(3) {
                if chunk.len() == 3 {
                    features.push(String::from_utf8_lossy(chunk).to_string());
                }
            }
        }
        for feature in &features {
            let hash = fnv1a(feature);
            let bucket = (hash % self.dimensions as u64) as usize;
            let sign = if (hash >> 63) & 1 == 1 { -1.0 } else { 1.0 };
            vector[bucket] += sign;
        }
        let norm: f32 = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
        if norm > 0.0 {
            for value in vector.iter_mut() {
                *value /= norm;
            }
        }
        vector
    }
}

impl Default for HashingEmbedder {
    fn default() -> Self {
        HashingEmbedder::new()
    }
}

/// FNV-1a: fast, well-distributed, stable across runs and platforms.
fn fnv1a(token: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in token.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[async_trait]
impl Embedder for HashingEmbedder {
    fn is_local_computation(&self) -> bool {
        true
    }
    async fn embed(&self, text: &str) -> phoenix_core::Result<Vec<f32>> {
        Ok(self.embed_sync(text))
    }

    async fn embed_batch(&self, texts: &[String]) -> phoenix_core::Result<Vec<Vec<f32>>> {
        Ok(texts.iter().map(|text| self.embed_sync(text)).collect())
    }

    fn dimensions(&self) -> usize {
        self.dimensions
    }

    fn model_name(&self) -> &str {
        &self.model_name
    }
}

/// Explicit keyword-only query lane. It never substitutes incompatible hashing
/// vectors for records indexed by a different configured embedding model.
pub(crate) struct NoModelEmbedder;

#[async_trait]
impl Embedder for NoModelEmbedder {
    fn is_local_computation(&self) -> bool {
        true
    }
    async fn embed(&self, _text: &str) -> phoenix_core::Result<Vec<f32>> {
        Err(phoenix_core::PhoenixError::Unavailable(
            "model embedding is excluded from this read-only query budget".into(),
        ))
    }
    fn model_name(&self) -> &str {
        "keyword-only"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedding_is_deterministic_and_normalized() {
        let embedder = HashingEmbedder::default();
        let a = embedder.embed_sync("Phoenix is a Rust rebuild of Alpha");
        let b = embedder.embed_sync("Phoenix is a Rust rebuild of Alpha");
        assert_eq!(a, b);
        assert_eq!(a.len(), GRAPH_EMBEDDING_DIMENSION);
        let norm: f32 = a.iter().map(|value| value * value).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-4, "norm was {norm}");
        let different = embedder.embed_sync("SurrealDB stores the knowledge graph");
        let dot: f32 = a.iter().zip(&different).map(|(x, y)| x * y).sum();
        assert!(dot < 1.0);
    }
}
