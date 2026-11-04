//! The convenience builder around Swiftide's indexing pipeline.
//!
//! The pipeline is Swiftide's: [`swiftide_indexing::Pipeline`] with its file loader,
//! markdown chunker and batch embedder. What this module adds is the wiring Phoenix
//! needs — the shared SurrealDB engine as the persistence layer and the node cache —
//! while keeping the embedding model abstract: any [`swiftide_core::EmbeddingModel`]
//! works, and no provider is hard-depended on.
//!
//! ```no_run
//! # use phoenix_graph_engine::rag::{RagPipeline, SurrealNodeStore};
//! # async fn example(
//! #     engine: phoenix_storage_surrealdb::engine::SurrealEngine,
//! #     embedder: impl swiftide_core::EmbeddingModel + 'static,
//! # ) -> anyhow::Result<()> {
//! let store = SurrealNodeStore::with_embedding_dimension(engine, 384).await?;
//! RagPipeline::new("./docs", store)
//!     .with_extensions(&["md", "txt"])
//!     .run(embedder)
//!     .await?;
//! # Ok(())
//! # }
//! ```

use std::path::PathBuf;

use swiftide_core::EmbeddingModel;
use swiftide_indexing::Pipeline;
use swiftide_indexing::loaders::FileLoader;
use swiftide_indexing::transformers::{ChunkMarkdown, Embed};

use crate::rag::cache::SurrealNodeCache;
use crate::rag::store::SurrealNodeStore;

/// A configured indexing run: load a directory, chunk it, embed it, store it.
///
/// Defaults: `.md` and `.txt` files, chunks of at most 2,000 characters, embeddings
/// batched in tens.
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
    /// Index the directory `root` into `store`.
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

    /// Skip inputs that this cache has already seen.
    ///
    /// Without a cache every run re-processes every file; the store's upserts stay
    /// idempotent either way, but the embedding work is repeated.
    #[must_use]
    pub fn with_cache(mut self, cache: SurrealNodeCache) -> Self {
        self.cache = Some(cache);
        self
    }

    /// Only load files with these extensions. Defaults to `md` and `txt`.
    #[must_use]
    pub fn with_extensions(mut self, extensions: &[impl AsRef<str>]) -> Self {
        self.extensions = extensions
            .iter()
            .map(|extension| extension.as_ref().to_string())
            .collect();
        self
    }

    /// The maximum number of characters per chunk. Defaults to 2,000.
    #[must_use]
    pub fn with_chunk_max_characters(mut self, max_characters: usize) -> Self {
        self.chunk_max_characters = max_characters;
        self
    }

    /// How many chunks to embed per model call. Defaults to 10.
    #[must_use]
    pub fn with_embed_batch_size(mut self, batch_size: usize) -> Self {
        self.embed_batch_size = batch_size;
        self
    }

    /// Run the pipeline to completion.
    ///
    /// The embedding model stays abstract: any Swiftide [`EmbeddingModel`]
    /// implementation works, from a cloud client to a local embedder.
    pub async fn run(self, embedder: impl EmbeddingModel + 'static) -> anyhow::Result<()> {
        let mut pipeline = Pipeline::from_loader(
            FileLoader::new(&self.root).with_extensions(&self.extensions),
        );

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
