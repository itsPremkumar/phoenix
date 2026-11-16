use anyhow::Result;
use async_trait::async_trait;
use surrealdb::types::{RecordId, SurrealValue};
use swiftide_core::{indexing::TextNode, NodeCache};

use crate::rag::error::RagResult;

pub const RAG_NODE_CACHE_TABLE: &str = "rag_node_cache";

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

#[derive(Debug, Clone, surrealdb::types::SurrealValue)]
struct CacheRow {
    key: String,
}

impl SurrealNodeCache {
    pub async fn new(engine: phoenix_storage_surrealdb::engine::SurrealEngine) -> RagResult<Self> {
        Self::with_prefix(engine, "swiftide").await
    }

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

    pub fn engine(&self) -> &phoenix_storage_surrealdb::engine::SurrealEngine {
        &self.engine
    }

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

    fn key_for_id(&self, id: uuid::Uuid) -> String {
        format!("{}.{}", self.prefix, id)
    }

    async fn has_key(&self, key: &str) -> bool {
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
