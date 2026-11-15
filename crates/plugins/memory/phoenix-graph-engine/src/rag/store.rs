//! The node store: ingested chunks, persisted in SurrealDB.
//!
//! Swiftide's pipeline hands finished nodes to a [`swiftide_core::Persist`]
//! implementation; this module implements that trait on top of Phoenix's shared
//! SurrealDB engine, so RAG data lives in the same datastore as everything else
//! Phoenix stores.
//!
//! The table is `rag_node`, `SCHEMAFULL`:
//!
//! | field | type | note |
//! |---|---|---|
//! | `id` | string | the record id: Swiftide's content-derived node UUID |
//! | `path` | `option<string>` | the file the chunk came from, when there was one |
//! | `chunk` | `string` | the chunk text |
//! | `embedding` | `option<array<float>>` | the node's dense embedding, when embedded |
//! | `metadata` | `option<object>` | Swiftide node metadata as a JSON object; `FLEXIBLE`, so its nested keys need no declaration |
//!
//! The record id *is* the node id, and it is written through the SDK's typed entry
//! points (`upsert` with a [`RecordId`]), never interpolated into SurrealQL: a UUID
//! contains hyphens, which the SurrealQL parser would read as a graph arrow.
//!
//! When the store is constructed with an embedding dimension, an `HNSW` index is
//! defined at that dimension so [`SurrealNodeStore::search`] can run approximate
//! nearest-neighbour queries. (SurrealDB 3.x removed `MTREE`; `HNSW` is the vector
//! index it supports, and the one Phoenix's own `memory_vector` table uses.)

use anyhow::Result;
use async_trait::async_trait;
use surrealdb::types::{RecordId, RecordIdKey, SurrealValue};
use swiftide_core::{
    indexing::{EmbeddedField, IndexingStream, Node},
    Persist,
};

use crate::rag::error::{RagError, RagResult};

/// The SurrealDB table holding the ingested chunks.
pub const RAG_NODE_TABLE: &str = "rag_node";

/// The HNSW search expansion used by vector search. Matches the expansion the
/// storage backend's memory recall uses.
const HNSW_EF: usize = 256;

/// One ingested chunk as it is stored and read back.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredNode {
    /// Swiftide's content-derived node UUID. Also the record id.
    pub id: String,
    /// The file the chunk came from, when the node was loaded from a file.
    pub path: Option<String>,
    /// The chunk text.
    pub chunk: String,
    /// The dense embedding, when the node was embedded.
    pub embedding: Option<Vec<f32>>,
    /// Swiftide node metadata, when the node carried any.
    pub metadata: Option<serde_json::Value>,
}

/// A stored node with its vector-search distance (smaller is closer).
#[derive(Debug, Clone, PartialEq)]
pub struct ScoredNode {
    /// The stored chunk.
    pub node: StoredNode,
    /// The distance the vector index reported.
    pub distance: f64,
}

/// Vector index algorithm for [`SurrealNodeStore`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VectorIndexKind {
    /// In-memory HNSW graph (fastest for hot/small-to-medium local corpora).
    #[default]
    Hnsw,
    /// Disk-backed DiskANN graph (scales larger-than-memory corpora with bounded RAM).
    DiskAnn,
}

/// Scalar storage precision for the vector index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VectorScalarType {
    /// 32-bit float (full precision).
    #[default]
    F32,
    /// 16-bit float (50% RAM/disk savings on SurrealDB 4.0).
    F16,
}

/// Swiftide's node storage, persisted in Phoenix's shared SurrealDB engine.
///
/// The embedding dimension is fixed at construction so the vector index can be
/// declared once; a different embedding model is a different store.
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

/// The written record shape (the id is the record id, not a field).
#[derive(Debug, Clone, surrealdb::types::SurrealValue)]
struct RagNodeContent {
    path: Option<String>,
    chunk: String,
    embedding: Option<Vec<f32>>,
    metadata: Option<serde_json::Value>,
}

/// The read record shape, with the id read back from the record.
#[derive(Debug, Clone, surrealdb::types::SurrealValue)]
struct RagNodeRow {
    id: RecordId,
    path: Option<String>,
    chunk: String,
    embedding: Option<Vec<f32>>,
    metadata: Option<serde_json::Value>,
}

/// The read record shape for vector search, which adds the KNN distance.
#[derive(Debug, Clone, surrealdb::types::SurrealValue)]
struct RagNodeHitRow {
    id: RecordId,
    path: Option<String>,
    chunk: String,
    embedding: Option<Vec<f32>>,
    metadata: Option<serde_json::Value>,
    distance: f64,
}

/// The `count()` projection.
#[derive(Debug, Clone, surrealdb::types::SurrealValue)]
struct CountRow {
    total: i64,
}

impl SurrealNodeStore {
    /// Create a store without a vector index.
    ///
    /// Chunks can still be stored and fetched, but [`Self::search`] is unavailable.
    pub async fn new(engine: phoenix_storage_surrealdb::engine::SurrealEngine) -> RagResult<Self> {
        Self::with_embedding_dimension_opt(engine, None).await
    }

    /// Create a store that indexes embeddings at `dimension`.
    ///
    /// The `HNSW` index is declared only when the dimension is set. `IF NOT EXISTS`
    /// makes the definition idempotent, which also means a *changed* dimension never
    /// reaches a store that already has the old index: a different embedding model
    /// needs an explicit `REMOVE INDEX rag_node_embedding` first.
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

    /// Create a store using disk-backed `DISKANN` (ideal for larger-than-memory
    /// local codebases and document corpora with bounded RAM).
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

    /// The constructor all public constructors share.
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

    /// The engine this store runs on.
    pub fn engine(&self) -> &phoenix_storage_surrealdb::engine::SurrealEngine {
        &self.engine
    }

    /// The dimension the vector index was declared at, if any.
    pub fn embedding_dimension(&self) -> Option<usize> {
        self.embedding_dimension
    }

    /// Define the table, its fields and — when a dimension is set — the vector index.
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

    /// Store one node directly, keyed by its content-derived id.
    ///
    /// Re-storing a node with the same id overwrites it, so re-ingesting an
    /// unchanged source is a no-op. A changed source produces new node ids; the old
    /// records stay until they are removed explicitly.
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

    /// Remove one stored node by id.
    pub async fn remove_node(&self, id: &str) -> RagResult<()> {
        let _: Option<RagNodeRow> = self
            .engine
            .db()
            .delete(RecordId::new(RAG_NODE_TABLE, id))
            .await
            .map_err(|error| db_error("cannot remove the RAG node", error))?;
        Ok(())
    }

    /// Read every stored node.
    pub async fn fetch_all(&self) -> RagResult<Vec<StoredNode>> {
        let statement =
            format!("SELECT id, path, chunk, embedding, metadata FROM {RAG_NODE_TABLE};");
        let rows: Vec<RagNodeRow> = self.engine.query(&statement).await?;
        Ok(rows.into_iter().map(node_from_row).collect())
    }

    /// How many chunks are stored.
    pub async fn count(&self) -> RagResult<i64> {
        let statement = format!("SELECT count() AS total FROM {RAG_NODE_TABLE} GROUP ALL;");
        let rows: Vec<CountRow> = self.engine.query(&statement).await?;
        Ok(rows.first().map(|row| row.total).unwrap_or(0))
    }

    /// Vector search: the `limit` stored nodes whose embedding is nearest to
    /// `query_embedding` (cosine distance, smaller is closer).
    ///
    /// Requires the store to have been constructed with an embedding dimension, and
    /// the query to have exactly that dimension.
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

        // The candidate count and expansion are the store's own configuration
        // values, never caller data, so interpolating them into the KNN operator is
        // safe; the query vector itself is bound as a parameter.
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

    /// Persist one Swiftide node: the part of [`Persist::store`] that can fail.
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

/// Map a raw SDK error onto the storage backend's error type.
fn db_error(context: &str, error: surrealdb::Error) -> phoenix_storage_surrealdb::SurrealError {
    phoenix_storage_surrealdb::SurrealError::Record(format!("{context}: {error}"))
}

/// Bind a query embedding.
fn value_vec(embedding: &[f32]) -> surrealdb::types::Value {
    phoenix_storage_surrealdb::engine::value(embedding.to_vec())
}

/// The node's path, when the node was loaded from a file.
fn path_of_node(node: &Node<String>) -> Option<String> {
    if node.path.as_os_str().is_empty() {
        None
    } else {
        Some(node.path.display().to_string())
    }
}

/// The node's dense embedding: the combined embeddable is what the default embed
/// mode produces; fall back to the chunk-only vector, then to any vector present.
fn embedding_of_node(node: &Node<String>) -> Option<Vec<f32>> {
    let vectors = node.vectors.as_ref()?;
    vectors
        .get(&EmbeddedField::Combined)
        .or_else(|| vectors.get(&EmbeddedField::Chunk))
        .or_else(|| vectors.values().next())
        .cloned()
}

/// The node's metadata as a JSON object, or `None` when it carries none.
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

/// The record id's key as the node id string it was written from.
fn id_string(record_id: &RecordId) -> String {
    match &record_id.key {
        RecordIdKey::String(key) => key.clone(),
        other => format!("{other:?}"),
    }
}

/// The read record as the public node type.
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

    /// The pipeline runs this once before processing; the schema is idempotent.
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
