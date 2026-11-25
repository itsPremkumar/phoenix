use async_trait::async_trait;
use phoenix_core::Result;
use phoenix_models::embeddings::Embedder;

#[derive(Debug, Clone)]
pub struct HashingEmbedder {
    embedding: phoenix_storage_surrealdb::support::HashingEmbedding,
}

impl HashingEmbedder {
    pub const DEFAULT_DIMENSIONS: usize =
        phoenix_storage_surrealdb::support::HashingEmbedding::DEFAULT_DIMENSIONS;

    pub fn new(dimensions: usize) -> Self {
        HashingEmbedder {
            embedding: phoenix_storage_surrealdb::support::HashingEmbedding::new(dimensions),
        }
    }

    pub fn model_name(&self) -> &str {
        self.embedding.model_name()
    }

    pub fn dimensions(&self) -> usize {
        self.embedding.dimensions()
    }
}

impl Default for HashingEmbedder {
    fn default() -> Self {
        HashingEmbedder::new(HashingEmbedder::DEFAULT_DIMENSIONS)
    }
}

#[async_trait]
impl Embedder for HashingEmbedder {
    fn is_local_computation(&self) -> bool {
        true
    }
    async fn embed(&self, text: &str) -> Result<Vec<f32>> {
        Ok(self.embed_sync(text))
    }
}

impl HashingEmbedder {
    pub fn embed_sync(&self, text: &str) -> Vec<f32> {
        self.embedding.embed_sync(text)
    }
}

pub fn embedder_for(config: &phoenix_config::Config) -> std::sync::Arc<dyn Embedder> {
    match phoenix_models::embeddings::embedder_from_config(config) {
        Ok(Some(embedder)) => std::sync::Arc::from(embedder),
        Ok(None) => {
            if config.memory.local_embedder {
                tracing::warn!(
                    "no local/remote embedding model configured; falling back to HashingEmbedder (semantic HNSW/DISKANN recall will use deterministic token hashing)"
                );
                std::sync::Arc::new(HashingEmbedder::default())
            } else {
                std::sync::Arc::new(NullEmbedder)
            }
        }
        Err(error) => {
            tracing::warn!(
                %error,
                "the configured embedding provider could not be built; using the local embedder"
            );
            std::sync::Arc::new(HashingEmbedder::default())
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct NullEmbedder;

#[async_trait]
impl Embedder for NullEmbedder {
    fn is_local_computation(&self) -> bool {
        true
    }
    async fn embed(&self, _text: &str) -> Result<Vec<f32>> {
        Ok(Vec::new())
    }

    fn model_name(&self) -> &str {
        "none"
    }
}