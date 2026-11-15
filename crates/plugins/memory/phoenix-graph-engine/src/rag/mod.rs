//! Phoenix's RAG integration: [Swiftide](https://swiftide.rs) streaming ingestion on
//! top of Phoenix's shared SurrealDB engine.
//!
//! Phoenix keeps one durable store — SurrealDB — and everything that persists reads
//! and writes through the same engine ([`phoenix_storage_surrealdb`]). RAG is no
//! exception. This crate brings Swiftide's indexing pipeline (load, chunk, embed) to
//! that engine with three pieces:
//!
//! * [`SurrealNodeCache`] — Swiftide's [`swiftide_core::NodeCache`] on the engine, so
//!   re-running an ingestion skips what has already been indexed;
//! * [`SurrealNodeStore`] — Swiftide's [`swiftide_core::Persist`] on the engine: the
//!   chunks land in the `rag_node` table, with an HNSW vector index when an embedding
//!   dimension is configured;
//! * [`RagPipeline`] — the convenience builder that wires a directory of files
//!   through Swiftide's loader, chunker and batch embedder into the store. The
//!   embedding model stays abstract: any [`swiftide_core::EmbeddingModel`]
//!   implementation works, and no embedding provider is depended on.

#![deny(missing_docs)]

pub mod cache;
pub mod error;
pub mod pipeline;
pub mod store;

pub use cache::SurrealNodeCache;
pub use error::{RagError, RagResult};
pub use pipeline::RagPipeline;
pub use store::{ScoredNode, StoredNode, SurrealNodeStore, VectorIndexKind, VectorScalarType};

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use async_trait::async_trait;
    use phoenix_storage_surrealdb::engine::SurrealEngine;
    use swiftide_core::chat_completion::errors::LanguageModelError;
    use swiftide_core::indexing::EmbeddedField;
    use swiftide_core::indexing::TextNode;
    use swiftide_core::type_aliases::{Embedding, Embeddings};
    use swiftide_core::{EmbeddingModel, NodeCache, Persist};

    use super::*;

    async fn engine() -> SurrealEngine {
        SurrealEngine::open_in_memory()
            .await
            .expect("the in-memory engine must open")
    }

    /// A deterministic, provider-free embedder that counts its calls, so tests can
    /// prove the cache actually skipped work.
    #[derive(Clone, Debug)]
    struct CountingEmbedder {
        dimension: usize,
        calls: Arc<AtomicUsize>,
    }

    impl CountingEmbedder {
        fn new(dimension: usize) -> (Self, Arc<AtomicUsize>) {
            let calls = Arc::new(AtomicUsize::new(0));
            (
                Self {
                    dimension,
                    calls: Arc::clone(&calls),
                },
                calls,
            )
        }
    }

    #[async_trait]
    impl EmbeddingModel for CountingEmbedder {
        async fn embed(&self, input: Vec<String>) -> Result<Embeddings, LanguageModelError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(input
                .iter()
                .map(|text| hash_embedding(text, self.dimension))
                .collect())
        }
    }

    /// A stable, nonzero embedding derived from the text bytes.
    fn hash_embedding(text: &str, dimension: usize) -> Embedding {
        let mut vector = vec![0.0f32; dimension];
        for (index, byte) in text.bytes().enumerate() {
            vector[index % dimension] += byte as f32 + 1.0;
        }
        vector[0] += 1.0;
        vector
    }

    #[tokio::test]
    async fn cache_dedups_nodes() {
        let engine = engine().await;
        let cache = SurrealNodeCache::new(engine.clone()).await.unwrap();

        let node = TextNode::new("cache me");
        assert!(!cache.get(&node).await);
        cache.set(&node).await;
        assert!(cache.get(&node).await);

        // Marking by id is what the pipeline does for chunks that made it through.
        let other = TextNode::new("cache me too");
        cache.set_by_id(other.id()).await;
        assert!(cache.get(&other).await);

        // Rebuilding the cache on the same engine is idempotent and keeps entries.
        let rebuilt = SurrealNodeCache::new(engine).await.unwrap();
        assert!(rebuilt.get(&node).await);
        assert_eq!(rebuilt.name(), "SurrealNodeCache");

        rebuilt.clear().await.unwrap();
        assert!(!rebuilt.get(&node).await);
        assert!(!rebuilt.get(&other).await);
    }

    #[tokio::test]
    async fn store_roundtrips_nodes() {
        let store = SurrealNodeStore::new(engine().await).await.unwrap();

        let node = StoredNode {
            id: "11111111-1111-1111-1111-111111111111".to_string(),
            path: Some("docs/readme.md".to_string()),
            chunk: "hello phoenix".to_string(),
            embedding: Some(vec![0.25, 0.5, 0.75]),
            metadata: Some(serde_json::json!({"title": "Readme", "rank": 2})),
        };
        store.store_node(node.clone()).await.unwrap();
        // Upserting the same id twice is one record.
        store.store_node(node.clone()).await.unwrap();

        assert_eq!(store.count().await.unwrap(), 1);
        assert_eq!(store.fetch_all().await.unwrap(), vec![node.clone()]);

        store.remove_node(&node.id).await.unwrap();
        assert_eq!(store.count().await.unwrap(), 0);
        assert!(store.fetch_all().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn persist_trait_stores_swiftide_nodes() {
        let store = SurrealNodeStore::new(engine().await).await.unwrap();

        let mut node = TextNode::new("a chunk of documentation".to_string());
        node.path = PathBuf::from("docs/manual.md");
        node.vectors = Some(HashMap::from([(
            EmbeddedField::Combined,
            vec![1.0, 2.0, 3.0],
        )]));
        node.metadata.insert("kind", "doc");

        <SurrealNodeStore as Persist>::setup(&store).await.unwrap();
        let stored = <SurrealNodeStore as Persist>::store(&store, node.clone())
            .await
            .unwrap();
        assert_eq!(stored, node);

        let nodes = store.fetch_all().await.unwrap();
        assert_eq!(nodes.len(), 1);
        let fetched = &nodes[0];
        assert_eq!(fetched.id, node.id().to_string());
        assert_eq!(fetched.path.as_deref(), Some("docs/manual.md"));
        assert_eq!(fetched.chunk, "a chunk of documentation");
        assert_eq!(fetched.embedding.as_deref(), Some(&[1.0, 2.0, 3.0][..]));
        assert_eq!(
            fetched.metadata.as_ref().unwrap()["kind"],
            serde_json::json!("doc")
        );
    }

    #[tokio::test]
    async fn search_returns_nearest_first() {
        let store = SurrealNodeStore::with_embedding_dimension(engine().await, 4)
            .await
            .unwrap();

        for (id, chunk, embedding) in [
            (
                "22222222-0000-0000-0000-000000000001",
                "near",
                vec![1.0, 0.0, 0.0, 0.0],
            ),
            (
                "22222222-0000-0000-0000-000000000002",
                "far",
                vec![-1.0, 0.0, 0.0, 0.0],
            ),
            (
                "22222222-0000-0000-0000-000000000003",
                "mid",
                vec![0.0, 1.0, 0.0, 0.0],
            ),
        ] {
            store
                .store_node(StoredNode {
                    id: id.to_string(),
                    path: None,
                    chunk: chunk.to_string(),
                    embedding: Some(embedding),
                    metadata: None,
                })
                .await
                .unwrap();
        }

        let hits = store.search(&[1.0, 0.0, 0.0, 0.0], 2).await.unwrap();
        assert_eq!(hits.len(), 2);
        assert!(hits[0].distance <= hits[1].distance);
        assert_eq!(hits[0].node.chunk, "near");
        assert_eq!(hits[1].node.chunk, "mid");

        // A query of the wrong dimension is rejected before it reaches the index.
        assert!(store.search(&[1.0, 0.0], 2).await.is_err());

        // A store without a dimension cannot search at all.
        let plain = SurrealNodeStore::new(engine().await).await.unwrap();
        assert!(plain.search(&[1.0, 0.0, 0.0, 0.0], 2).await.is_err());
    }

    #[tokio::test]
    async fn pipeline_indexes_and_the_cache_skips_reruns() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("one.md"),
            "# Phoenix\n\nA local-first agent.\n\n## Storage\n\nOne engine, one rule.\n",
        )
        .unwrap();
        std::fs::write(
            directory.path().join("two.md"),
            "# Caches\n\nNever embed the same thing twice.\n",
        )
        .unwrap();

        let store = SurrealNodeStore::with_embedding_dimension(engine().await, 8)
            .await
            .unwrap();
        let cache = SurrealNodeCache::new(store.engine().clone()).await.unwrap();
        let (embedder, calls) = CountingEmbedder::new(8);

        RagPipeline::new(directory.path(), store.clone())
            .with_cache(cache)
            .run(embedder)
            .await
            .unwrap();

        let chunks = store.fetch_all().await.unwrap();
        assert!(chunks.len() >= 2, "both files must produce chunks");
        assert!(chunks
            .iter()
            .all(|node| node.embedding.as_ref().is_some_and(|v| v.len() == 8)));

        let calls_after_first_run = calls.load(Ordering::SeqCst);
        assert!(calls_after_first_run > 0);

        // A second run over the same directory is filtered out by the cache: the
        // embedder is never called again and the store holds exactly the same nodes.
        let (embedder, _) = CountingEmbedder::new(8);
        RagPipeline::new(directory.path(), store.clone())
            .with_cache(SurrealNodeCache::new(store.engine().clone()).await.unwrap())
            .run(embedder)
            .await
            .unwrap();

        assert_eq!(calls.load(Ordering::SeqCst), calls_after_first_run);
        assert_eq!(store.fetch_all().await.unwrap(), chunks);
    }
}
