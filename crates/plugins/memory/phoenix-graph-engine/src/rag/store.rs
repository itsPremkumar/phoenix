use anyhow::Result;
use async_trait::async_trait;
use surrealdb::types::{RecordId, RecordIdKey, SurrealValue};
use swiftide_core::{
    indexing::{EmbeddedField, IndexingStream, Node},
    Persist,
};

use crate::rag::error::{RagError, RagResult};

pub const RAG_NODE_TABLE: &str = "rag_node";

const HNSW_EF: usize = 256;

#[derive(Debug, Clone, PartialEq)]
pub struct StoredNode {
    pub id: String,
    pub path: Option<String>,
    pub chunk: String,
    pub embedding: Option<Vec<f32>>,
    pub metadata: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScoredNode {
    pub node: StoredNode,
    pub distance: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VectorIndexKind {
    #[default]
    Hnsw,
    DiskAnn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VectorScalarType {
    #[default]
    F32,
    F16,
}

#[derive(Clone)]
pub struct SurrealNodeStore {
    engine: phoenix_storage_surrealdb::engine::SurrealEngine,
    embedding_dimension: Option<usize>,
    index_kind: VectorIndexKind,
    scalar_type: VectorScalarType,
}

impl std::fmt::Debug for SurrealNodeStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SurrealNodeStore")
            .field("embedding_dimension", &self.embedding_dimension)
            .field("index_kind", &self.index_kind)
            .field("scalar_type", &self.scalar_type)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, surrealdb::types::SurrealValue)]
struct RagNodeContent {
    path: Option<String>,
    chunk: String,
    embedding: Option<Vec<f32>>,
    metadata: Option<serde_json::Value>,
}

#[derive(Debug, Clone, surrealdb::types::SurrealValue)]
struct RagNodeRow {
    id: RecordId,
    path: Option<String>,
    chunk: String,
    embedding: Option<Vec<f32>>,
    metadata: Option<serde_json::Value>,
}

#[derive(Debug, Clone, surrealdb::types::SurrealValue)]
struct RagNodeHitRow {
    id: RecordId,
    path: Option<String>,
    chunk: String,
    embedding: Option<Vec<f32>>,
    metadata: Option<serde_json::Value>,
    distance: f64,
}

#[derive(Debug, Clone, surrealdb::types::SurrealValue)]
struct CountRow {
    total: i64,
}

impl SurrealNodeStore {
    pub async fn new(engine: phoenix_storage_surrealdb::engine::SurrealEngine) -> RagResult<Self> {
        Self::with_embedding_dimension_opt(engine, None).await
    }

    pub async fn with_embedding_dimension(
        engine: phoenix_storage_surrealdb::engine::SurrealEngine,
        dimension: usize,
    ) -> RagResult<Self> {
        Self::with_embedding_options(
            engine,
            Some(dimension),
            VectorIndexKind::Hnsw,
            VectorScalarType::F32,
        )
        .await
    }

    pub async fn with_diskann_dimension(
        engine: phoenix_storage_surrealdb::engine::SurrealEngine,
        dimension: usize,
        scalar_type: VectorScalarType,
    ) -> RagResult<Self> {
        Self::with_embedding_options(
            engine,
            Some(dimension),
            VectorIndexKind::DiskAnn,
            scalar_type,
        )
        .await
    }

    async fn with_embedding_dimension_opt(
        engine: phoenix_storage_surrealdb::engine::SurrealEngine,
        embedding_dimension: Option<usize>,
    ) -> RagResult<Self> {
        Self::with_embedding_options(
            engine,
            embedding_dimension,
            VectorIndexKind::Hnsw,
            VectorScalarType::F32,
        )
        .await
    }

    async fn with_embedding_options(
        engine: phoenix_storage_surrealdb::engine::SurrealEngine,
        embedding_dimension: Option<usize>,
        index_kind: VectorIndexKind,
        scalar_type: VectorScalarType,
    ) -> RagResult<Self> {
        let store = Self {
            engine,
            embedding_dimension,
            index_kind,
            scalar_type,
        };
        store.apply_schema().await?;
        Ok(store)
    }

    pub fn engine(&self) -> &phoenix_storage_surrealdb::engine::SurrealEngine {
        &self.engine
    }

    pub fn embedding_dimension(&self) -> Option<usize> {
        self.embedding_dimension
    }

    async fn apply_schema(&self) -> RagResult<()> {
        const SCHEMA: &str = r#"
            DEFINE TABLE IF NOT EXISTS rag_node SCHEMAFULL;
            DEFINE FIELD IF NOT EXISTS path ON TABLE rag_node TYPE option<string>;
            DEFINE FIELD IF NOT EXISTS chunk ON TABLE rag_node TYPE string;
            DEFINE FIELD IF NOT EXISTS embedding ON TABLE rag_node TYPE option<array<float>>;
            DEFINE FIELD IF NOT EXISTS metadata ON TABLE rag_node TYPE option<object> FLEXIBLE;
        "#;
        self.engine.execute(SCHEMA).await?;

        if let Some(dimension) = self.embedding_dimension {
            let algo = match self.index_kind {
                VectorIndexKind::Hnsw => "HNSW",
                VectorIndexKind::DiskAnn => "DISKANN",
            };
            let scalar = match self.scalar_type {
                VectorScalarType::F32 => "F32",
                VectorScalarType::F16 => "F16",
            };
            let index = format!(
                r#"
                DEFINE INDEX IF NOT EXISTS rag_node_embedding
                    ON TABLE {RAG_NODE_TABLE}
                    FIELDS embedding
                    {algo} DIMENSION {dimension} DIST COSINE TYPE {scalar};
                "#
            );
            self.engine.execute(&index).await?;
        }
        Ok(())
    }

    pub async fn store_node(&self, node: StoredNode) -> RagResult<()> {
        let record_id = RecordId::new(RAG_NODE_TABLE, node.id.as_str());
        let content = RagNodeContent {
            path: node.path,
            chunk: node.chunk,
            embedding: node.embedding,
            metadata: node.metadata,
        };
        let _: Option<RagNodeContent> =
            self.engine
                .db()
                .upsert(record_id)
                .content(content)
                .await
                .map_err(|error| db_error("cannot store the RAG node", error))?;
        Ok(())
    }

    pub async fn remove_node(&self, id: &str) -> RagResult<()> {
        let _: Option<RagNodeRow> = self
            .engine
            .db()
            .delete(RecordId::new(RAG_NODE_TABLE, id))
            .await
            .map_err(|error| db_error("cannot remove the RAG node", error))?;
        Ok(())
    }

    pub async fn fetch_all(&self) -> RagResult<Vec<StoredNode>> {
        let statement =
            format!("SELECT id, path, chunk, embedding, metadata FROM {RAG_NODE_TABLE};");
        let rows: Vec<RagNodeRow> = self.engine.query(&statement).await?;
        Ok(rows.into_iter().map(node_from_row).collect())
    }

    pub async fn count(&self) -> RagResult<i64> {
        let statement = format!("SELECT count() AS total FROM {RAG_NODE_TABLE} GROUP ALL;");
        let rows: Vec<CountRow> = self.engine.query(&statement).await?;
        Ok(rows.first().map(|row| row.total).unwrap_or(0))
    }

    pub async fn search(
        &self,
        query_embedding: &[f32],
        limit: usize,
    ) -> RagResult<Vec<ScoredNode>> {
        let Some(dimension) = self.embedding_dimension else {
            return Err(RagError::Other(anyhow::anyhow!(
                "vector search needs an embedding dimension; construct the store with \
                 `with_embedding_dimension`"
            )));
        };
        if query_embedding.len() != dimension {
            return Err(RagError::Other(anyhow::anyhow!(
                "the query embedding has {} dimensions, but the index is declared at {dimension}",
                query_embedding.len()
            )));
        }

        let statement = format!(
            r#"
            SELECT id, path, chunk, embedding, metadata, vector::distance::knn() AS distance
            FROM {RAG_NODE_TABLE}
            WHERE embedding <|{limit},{HNSW_EF}|> $v
            ORDER BY distance;
            "#
        );
        let rows: Vec<RagNodeHitRow> = self
            .engine
            .query_with(&statement, vec![("v", value_vec(query_embedding))])
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| ScoredNode {
                node: StoredNode {
                    id: id_string(&row.id),
                    path: row.path,
                    chunk: row.chunk,
                    embedding: row.embedding,
                    metadata: row.metadata,
                },
                distance: row.distance,
            })
            .collect())
    }

    async fn persist_node(&self, node: &Node<String>) -> RagResult<()> {
        let content = RagNodeContent {
            path: path_of_node(node),
            chunk: node.chunk.clone(),
            embedding: embedding_of_node(node),
            metadata: metadata_of_node(node),
        };
        let record_id = RecordId::new(RAG_NODE_TABLE, node.id().to_string());
        let _: Option<RagNodeContent> =
            self.engine
                .db()
                .upsert(record_id)
                .content(content)
                .await
                .map_err(|error| db_error("cannot store the RAG node", error))?;
        Ok(())
    }
}

fn db_error(context: &str, error: surrealdb::Error) -> phoenix_storage_surrealdb::SurrealError {
    phoenix_storage_surrealdb::SurrealError::Record(format!("{context}: {error}"))
}

fn value_vec(embedding: &[f32]) -> surrealdb::types::Value {
    phoenix_storage_surrealdb::engine::value(embedding.to_vec())
}

fn path_of_node(node: &Node<String>) -> Option<String> {
    if node.path.as_os_str().is_empty() {
        None
    } else {
        Some(node.path.display().to_string())
    }
}

fn embedding_of_node(node: &Node<String>) -> Option<Vec<f32>> {
    let vectors = node.vectors.as_ref()?;
    vectors
        .get(&EmbeddedField::Combined)
        .or_else(|| vectors.get(&EmbeddedField::Chunk))
        .or_else(|| vectors.values().next())
        .cloned()
}

fn metadata_of_node(node: &Node<String>) -> Option<serde_json::Value> {
    if node.metadata.is_empty() {
        return None;
    }
    let mut object = serde_json::Map::new();
    for (key, item) in node.metadata.iter() {
        object.insert(key.clone(), item.clone());
    }
    Some(serde_json::Value::Object(object))
}

fn id_string(record_id: &RecordId) -> String {
    match &record_id.key {
        RecordIdKey::String(key) => key.clone(),
        other => format!("{other:?}"),
    }
}

fn node_from_row(row: RagNodeRow) -> StoredNode {
    StoredNode {
        id: id_string(&row.id),
        path: row.path,
        chunk: row.chunk,
        embedding: row.embedding,
        metadata: row.metadata,
    }
}

#[async_trait]
impl Persist for SurrealNodeStore {
    type Input = String;
    type Output = String;

    async fn setup(&self) -> Result<()> {
        self.apply_schema().await?;
        Ok(())
    }

    async fn store(&self, node: Node<String>) -> Result<Node<String>> {
        self.persist_node(&node).await?;
        Ok(node)
    }

    async fn batch_store(&self, nodes: Vec<Node<String>>) -> IndexingStream<String> {
        let mut results = Vec::with_capacity(nodes.len());
        for node in nodes {
            match self.persist_node(&node).await {
                Ok(()) => results.push(Ok(node)),
                Err(error) => results.push(Err(error.into())),
            }
        }
        IndexingStream::iter(results)
    }

    fn name(&self) -> &'static str {
        "SurrealNodeStore"
    }
}
