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

/// The exact reason logged when `memory.local_embedder = true` selects the
/// built-in embedder. This build ships no semantic local embedding model:
/// [`HashingEmbedder`] is deterministic token hashing, so callers must not
/// mistake it for a semantic model.
pub const LOCAL_EMBEDDER_REASON: &str =
    "memory.local_embedder = true, but this build has no local embedding model; \
     using HashingEmbedder (deterministic token hashing, not semantic embeddings). \
     Configure memory.embedding_provider for semantic recall, or set \
     memory.local_embedder = false to disable vector recall";

pub fn embedder_for(config: &phoenix_config::Config) -> std::sync::Arc<dyn Embedder> {
    match phoenix_models::embeddings::embedder_from_config(config) {
        Ok(Some(embedder)) => std::sync::Arc::from(embedder),
        Ok(None) => {
            if config.memory.local_embedder {
                warn_local_embedder_once();
                std::sync::Arc::new(HashingEmbedder::default())
            } else {
                std::sync::Arc::new(NullEmbedder)
            }
        }
        Err(error) => {
            if config.memory.local_embedder {
                tracing::warn!(
                    %error,
                    "the configured embedding provider could not be built; \
                     using HashingEmbedder because memory.local_embedder = true"
                );
                std::sync::Arc::new(HashingEmbedder::default())
            } else {
                tracing::warn!(
                    %error,
                    "the configured embedding provider could not be built; \
                     memory.local_embedder = false, so vector recall is disabled"
                );
                std::sync::Arc::new(NullEmbedder)
            }
        }
    }
}

/// The embedder is constructed once per memory worker, so gate the local
/// notice to keep a healthy start from printing the same warning four times.
fn warn_local_embedder_once() {
    static WARNED: std::sync::Once = std::sync::Once::new();
    WARNED.call_once(|| tracing::warn!("{}", LOCAL_EMBEDDER_REASON));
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

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_config::{Config, ProviderConfig};
    use phoenix_core::ProviderKind;

    fn config_with_local_provider() -> Config {
        let mut config = Config::default();
        config.memory.embedding_provider = Some("local-ollama".into());
        config.memory.embedding_model = Some("nomic-embed-text".into());
        config.providers.push(ProviderConfig {
            id: "local-ollama".into(),
            kind: ProviderKind::Ollama,
            base_url: phoenix_config::ports::ollama_base_url(),
            ..ProviderConfig::default()
        });
        config
    }

    #[test]
    fn an_available_local_provider_is_not_replaced_by_the_hashing_embedder() {
        let embedder = embedder_for(&config_with_local_provider());
        assert_eq!(embedder.model_name(), "nomic-embed-text");
        assert_ne!(
            embedder.model_name(),
            HashingEmbedder::default().model_name()
        );
    }

    #[test]
    fn the_local_embedder_states_the_missing_local_model_instead_of_silently_swapping() {
        // `local_embedder` defaults to true and no provider is configured.
        let embedder = embedder_for(&Config::default());
        assert_eq!(
            embedder.model_name(),
            HashingEmbedder::default().model_name()
        );
        assert!(
            LOCAL_EMBEDDER_REASON.contains("no local embedding model"),
            "the notice must name what is missing: {LOCAL_EMBEDDER_REASON}"
        );
        assert!(
            LOCAL_EMBEDDER_REASON.contains("HashingEmbedder"),
            "the notice must name the embedder actually in use: {LOCAL_EMBEDDER_REASON}"
        );
        assert!(
            !LOCAL_EMBEDDER_REASON.contains("falling back"),
            "the hashing embedder is the configured local embedder, not a fallback: \
             {LOCAL_EMBEDDER_REASON}"
        );
    }

    #[test]
    fn a_broken_provider_with_the_local_embedder_disabled_yields_no_embedder() {
        let mut config = Config::default();
        config.memory.local_embedder = false;
        config.memory.embedding_provider = Some("missing".into());
        config.memory.embedding_model = Some("text-embedding-3-small".into());
        assert_eq!(embedder_for(&config).model_name(), "none");
    }

    #[test]
    fn a_broken_provider_with_the_local_embedder_enabled_uses_hashing() {
        let mut config = Config::default();
        config.memory.embedding_provider = Some("missing".into());
        config.memory.embedding_model = Some("text-embedding-3-small".into());
        assert_eq!(
            embedder_for(&config).model_name(),
            HashingEmbedder::default().model_name()
        );
    }
}
