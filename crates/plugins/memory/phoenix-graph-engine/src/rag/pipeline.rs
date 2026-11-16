use std::path::PathBuf;

use swiftide_core::EmbeddingModel;
use swiftide_indexing::loaders::FileLoader;
use swiftide_indexing::transformers::{ChunkMarkdown, Embed};
use swiftide_indexing::Pipeline;

use crate::rag::cache::SurrealNodeCache;
use crate::rag::store::SurrealNodeStore;

#[derive(Debug, Clone)]
pub struct RagPipeline {
    root: PathBuf,
    extensions: Vec<String>,
    chunk_max_characters: usize,
    embed_batch_size: usize,
    cache: Option<SurrealNodeCache>,
    store: SurrealNodeStore,
}

impl RagPipeline {
    pub fn new(root: impl Into<PathBuf>, store: SurrealNodeStore) -> Self {
        Self {
            root: root.into(),
            extensions: vec!["md".to_string(), "txt".to_string()],
            chunk_max_characters: 2_000,
            embed_batch_size: 10,
            cache: None,
            store,
        }
    }

    #[must_use]
    pub fn with_cache(mut self, cache: SurrealNodeCache) -> Self {
        self.cache = Some(cache);
        self
    }

    #[must_use]
    pub fn with_extensions(mut self, extensions: &[impl AsRef<str>]) -> Self {
        self.extensions = extensions
            .iter()
            .map(|extension| extension.as_ref().to_string())
            .collect();
        self
    }

    #[must_use]
    pub fn with_chunk_max_characters(mut self, max_characters: usize) -> Self {
        self.chunk_max_characters = max_characters;
        self
    }

    #[must_use]
    pub fn with_embed_batch_size(mut self, batch_size: usize) -> Self {
        self.embed_batch_size = batch_size;
        self
    }

    pub async fn run(self, embedder: impl EmbeddingModel + 'static) -> anyhow::Result<()> {
        let mut pipeline =
            Pipeline::from_loader(FileLoader::new(&self.root).with_extensions(&self.extensions));

        if let Some(cache) = self.cache {
            pipeline = pipeline.filter_cached(cache);
        }

        pipeline
            .then_chunk(ChunkMarkdown::from_max_characters(
                self.chunk_max_characters,
            ))
            .then_in_batch(Embed::new(embedder).with_batch_size(self.embed_batch_size))
            .then_store_with(self.store)
            .run()
            .await?;
        Ok(())
    }
}
