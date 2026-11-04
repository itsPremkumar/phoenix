//! The node cache: which pipeline inputs have already been indexed.
//!
//! Swiftide's pipeline consults a [`swiftide_core::NodeCache`] before transforming a
//! node, so re-running an ingestion over unchanged files skips the work instead of
//! embedding it twice. This module implements that trait on top of Phoenix's shared
//! SurrealDB engine, in the same spirit as Swiftide's own `Redb` cache: an embedded
//! store, no external service.
//!
//! The cache table is `rag_node_cache`, `SCHEMAFULL`, with one `key` field carrying a
//! `UNIQUE` index. The key *is* the record id, so a cache entry is written through the
//! SDK's typed entry points and no record id is ever interpolated into a query string
//! (the same rule the storage backend's engine follows everywhere else).

use anyhow::Result;
use async_trait::async_trait;
use surrealdb::types::{RecordId, SurrealValue};
use swiftide_core::{NodeCache, indexing::TextNode};

use crate::rag::error::RagResult;

/// The SurrealDB table holding the seen-node keys.
pub const RAG_NODE_CACHE_TABLE: &str = "rag_node_cache";

/// A Swiftide node cache backed by Phoenix's shared SurrealDB engine.
///
/// Nodes are keyed by the id Swiftide derives for them (the parent id of a chunked
/// node, so a file that produced chunks is either fully cached or not cached at all).
/// An optional prefix namespaces the keys, which is the manual invalidation knob:
/// change the prefix and every entry is invisible to the next run.
#[derive(Clone)]
pub struct SurrealNodeCache {
    engine: phoenix_storage_surrealdb::engine::SurrealEngine,
    prefix: String,
}

impl std::fmt::Debug for SurrealNodeCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SurrealNodeCache")
            .field("prefix", &self.prefix)
            .finish_non_exhaustive()
    }
}

/// The single record shape of `rag_node_cache`.
#[derive(Debug, Clone, surrealdb::types::SurrealValue)]
struct CacheRow {
    key: String,
}

impl SurrealNodeCache {
    /// Create a cache on `engine` with the default key prefix, applying the schema.
    pub async fn new(
        engine: phoenix_storage_surrealdb::engine::SurrealEngine,
    ) -> RagResult<Self> {
        Self::with_prefix(engine, "swiftide").await
    }

    /// Create a cache on `engine` with an explicit key prefix.
    ///
    /// The schema statements are idempotent, so constructing a cache over an engine
    /// that already has the table is a no-op, and several caches can share one engine.
    pub async fn with_prefix(
        engine: phoenix_storage_surrealdb::engine::SurrealEngine,
        prefix: impl Into<String>,
    ) -> RagResult<Self> {
        let cache = Self {
            engine,
            prefix: prefix.into(),
        };
        cache.apply_schema().await?;
        Ok(cache)
    }

    /// The engine this cache runs on.
    pub fn engine(&self) -> &phoenix_storage_surrealdb::engine::SurrealEngine {
        &self.engine
    }

    /// Define the table, its field and its unique index.
    ///
    /// Every statement is `IF NOT EXISTS`, so this is idempotent and safe to run on
    /// every construction.
    async fn apply_schema(&self) -> RagResult<()> {
        const SCHEMA: &str = r#"
            DEFINE TABLE IF NOT EXISTS rag_node_cache SCHEMAFULL;
            DEFINE FIELD IF NOT EXISTS key ON TABLE rag_node_cache TYPE string;
            DEFINE INDEX IF NOT EXISTS rag_node_cache_key
                ON TABLE rag_node_cache FIELDS key UNIQUE;
        "#;
        self.engine.execute(SCHEMA).await?;
        Ok(())
    }

    /// The cache key for a node id: `prefix.id`.
    fn key_for_id(&self, id: uuid::Uuid) -> String {
        format!("{}.{}", self.prefix, id)
    }

    /// Whether the key has been marked as seen.
    async fn has_key(&self, key: &str) -> bool {
        // The record id *is* the key, and `select` escapes it, so a UUID that
        // contains SurrealQL's graph arrow cannot corrupt a query.
        let record_id = RecordId::new(RAG_NODE_CACHE_TABLE, key);
        match self.engine.db().select::<Option<CacheRow>>(record_id).await {
            Ok(Some(_)) => true,
            Ok(None) => false,
            Err(error) => {
                tracing::error!(%error, table = RAG_NODE_CACHE_TABLE, "cannot read the RAG node cache");
                false
            }
        }
    }

    /// Mark the key as seen.
    async fn mark_key(&self, key: &str) {
        let record_id = RecordId::new(RAG_NODE_CACHE_TABLE, key);
        let result: std::result::Result<Option<CacheRow>, _> = self
            .engine
            .db()
            .upsert(record_id)
            .content(CacheRow {
                key: key.to_string(),
            })
            .await;
        if let Err(error) = result {
            tracing::error!(%error, table = RAG_NODE_CACHE_TABLE, "cannot write the RAG node cache");
        }
    }

    /// Remove every cached key.
    pub async fn clear(&self) -> RagResult<()> {
        self.engine
            .execute(&format!("DELETE {RAG_NODE_CACHE_TABLE};"))
            .await?;
        Ok(())
    }
}

#[async_trait]
impl NodeCache for SurrealNodeCache {
    type Input = String;

    async fn get(&self, node: &TextNode) -> bool {
        // A chunk node is cached when its first ancestor is cached, which is how the
        // pipeline asks "has this input file been indexed already".
        let id = node.parent_id().unwrap_or_else(|| node.id());
        self.has_key(&self.key_for_id(id)).await
    }

    async fn set(&self, node: &TextNode) {
        let id = node.parent_id().unwrap_or_else(|| node.id());
        self.mark_key(&self.key_for_id(id)).await;
    }

    async fn set_by_id(&self, id: uuid::Uuid) {
        self.mark_key(&self.key_for_id(id)).await;
    }

    async fn clear(&self) -> Result<()> {
        SurrealNodeCache::clear(self).await?;
        Ok(())
    }

    fn name(&self) -> &'static str {
        "SurrealNodeCache"
    }
}
