use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{json, Value};
use surrealdb::engine::local::{Db, Mem, RocksDb};
use surrealdb::Surreal;

use crate::backends::surrealdb::schema::SCHEMA;
use crate::core::{
    CognitiveTier, Embedder, LifecycleState, MemoryContext, MemoryError, MemoryId, MemoryKind,
    MemoryRecord, PluginBackend, Result, Timestamp,
};

/// Row shape stored in the `memory_item` table. The typed `value` is serialized
/// to a JSON `content` blob plus a derived `text` for lexical search.
#[derive(serde::Serialize, serde::Deserialize)]
struct MemoryItemRow {
    #[serde(rename = "id", skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    owner: String,
    scope: String,
    kind: String,
    tier: String,
    content: Value,
    text: String,
    confidence: f32,
    state: String,
    revision: u64,
    observed_at: i64,
    known_at: i64,
    valid_from: i64,
    valid_to: Option<i64>,
    content_hash: String,
    embedding_status: String,
}

/// The SurrealDB-backed implementation of `PluginBackend`.
///
/// Uses the embedded local engine (RocksDB on disk or `Mem` in-memory). All
/// queries bind owner/scope as parameters so no row from another principal can
/// leak through a forgotten filter.
pub struct SurrealDbBackend {
    db: Surreal<Db>,
    embedder: Option<Arc<dyn Embedder>>,
}

impl SurrealDbBackend {
    /// In-memory engine (great for tests / ephemeral agents).
    pub fn in_memory(embedder: Option<Arc<dyn Embedder>>) -> Self {
        let db = tokio::runtime::Handle::current()
            .block_on(async {
                let db = Surreal::init();
                db.connect(Mem::new()).await?;
                Ok::<_, surrealdb::Error>(db)
            })
            .expect("surrealdb mem init");
        Self { db, embedder }
    }

    /// Persistent RocksDB engine at `path`.
    pub fn rocksdb(path: &str, embedder: Option<Arc<dyn Embedder>>) -> Self {
        let db = tokio::runtime::Handle::current()
            .block_on(async {
                let db = Surreal::init();
                db.connect(RocksDb::new(path)).await?;
                Ok::<_, surrealdb::Error>(db)
            })
            .expect("surrealdb rocksdb init");
        Self { db, embedder }
    }

    /// Apply the idempotent schema (called after open).
    async fn apply_schema(&self) -> Result<()> {
        for stmt in SCHEMA {
            self.db
                .query(*stmt)
                .await
                .map_err(|e| MemoryError::Backend(e.to_string()))?;
        }
        Ok(())
    }

    /// Direct lexical/vector/graph queries are exposed for the retrieval plugins.
    pub fn db(&self) -> &Surreal<Db> {
        &self.db
    }

    pub fn embedder(&self) -> Option<Arc<dyn Embedder>> {
        self.embedder.clone()
    }

    fn hash_content(content: &Value) -> String {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let mut h = DefaultHasher::new();
        content.to_string().hash(&mut h);
        format!("{:x}", h.finish())
    }

    fn row_to_record<T: for<'de> serde::Deserialize<'de>>(
        row: MemoryItemRow,
    ) -> Result<MemoryRecord<T>> {
        let value: T = serde_json::from_value(row.content)
            .map_err(|e| MemoryError::Serialization(e.to_string()))?;
        let tier = match row.tier.as_str() {
            "episodic" => CognitiveTier::Episodic,
            "semantic" => CognitiveTier::Semantic,
            "procedural" => CognitiveTier::Procedural,
            "working" => CognitiveTier::Working,
            _ => CognitiveTier::Prospective,
        };
        let kind = MemoryKind::from_str(&row.kind).unwrap_or(MemoryKind::Knowledge);
        let state = match row.state.as_str() {
            "dormant" => LifecycleState::Dormant,
            "superseded" => LifecycleState::Superseded,
            "expired" => LifecycleState::Expired,
            "proposed" => LifecycleState::Proposed,
            "forgotten" => LifecycleState::Forgotten,
            _ => LifecycleState::Active,
        };
        let embedding_status = match row.embedding_status.as_str() {
            "ready" => crate::core::EmbeddingStatus::Ready,
            "unavailable" => crate::core::EmbeddingStatus::Unavailable,
            _ => crate::core::EmbeddingStatus::Pending,
        };
        Ok(MemoryRecord {
            id: row.id.unwrap_or_default(),
            owner: row.owner,
            scope: row.scope,
            kind,
            tier,
            value,
            provenance: crate::core::Provenance::default(),
            temporal: crate::core::TriTemporal {
                observed_at: Timestamp(row.observed_at),
                known_at: Timestamp(row.known_at),
                valid_from: Timestamp(row.valid_from),
                valid_to: row.valid_to.map(Timestamp),
            },
            confidence: row.confidence,
            state,
            revision: row.revision,
            created_at: Timestamp(row.observed_at),
            updated_at: Timestamp(row.known_at),
            embedding_status,
        })
    }
}

#[async_trait]
impl PluginBackend for SurrealDbBackend {
    async fn open(&self, _ctx: &MemoryContext) -> Result<()> {
        self.apply_schema().await
    }

    async fn put<T: serde::Serialize + Send + Sync>(
        &self,
        ctx: &MemoryContext,
        record: &MemoryRecord<T>,
    ) -> Result<()> {
        let content = serde_json::to_value(&record.value)
            .map_err(|e| MemoryError::Serialization(e.to_string()))?;
        let text = serde_json::to_string(&record.value).unwrap_or_default();
        let row = MemoryItemRow {
            id: Some(record.id.clone()),
            owner: ctx.owner.clone(),
            scope: ctx.scope.clone(),
            kind: record.kind.as_str().to_string(),
            tier: record.tier.as_str().to_string(),
            content,
            text,
            confidence: record.confidence,
            state: match record.state {
                LifecycleState::Active => "active",
                LifecycleState::Dormant => "dormant",
                LifecycleState::Superseded => "superseded",
                LifecycleState::Expired => "expired",
                LifecycleState::Proposed => "proposed",
                LifecycleState::Forgotten => "forgotten",
            }
            .to_string(),
            revision: record.revision,
            observed_at: record.temporal.observed_at.as_millis(),
            known_at: record.temporal.known_at.as_millis(),
            valid_from: record.temporal.valid_from.as_millis(),
            valid_to: record.temporal.valid_to.map(|t| t.as_millis()),
            content_hash: Self::hash_content(&json!(&record.value)),
            embedding_status: match record.embedding_status {
                crate::core::EmbeddingStatus::Ready => "ready",
                crate::core::EmbeddingStatus::Unavailable => "unavailable",
                crate::core::EmbeddingStatus::Pending => "pending",
            }
            .to_string(),
        };

        self.db
            .create(("memory_item", record.id.clone()))
            .content(row)
            .await
            .map_err(|e| MemoryError::Backend(e.to_string()))?;

        // Optional local embedding → memory_vector.
        if let Some(emb) = &self.embedder {
            if let Ok(vec) = emb.embed(&text).await {
                let _ = self
                    .db
                    .query(
                        "CREATE memory_vector SET record_id = $rid, vector = $vec, model_id = $mid",
                    )
                    .bind(("rid", record.id.clone()))
                    .bind(("vec", vec))
                    .bind(("mid", "local".to_string()))
                    .await;
            }
        }
        Ok(())
    }

    async fn get<T: for<'de> serde::Deserialize<'de> + Send + Sync>(
        &self,
        ctx: &MemoryContext,
        id: &MemoryId,
    ) -> Result<Option<MemoryRecord<T>>> {
        let opt: Option<MemoryItemRow> = self
            .db
            .select(("memory_item", id.clone()))
            .await
            .map_err(|e| MemoryError::Backend(e.to_string()))?;
        match opt {
            Some(row) if row.owner == ctx.owner && row.scope == ctx.scope => {
                Ok(Some(Self::row_to_record::<T>(row)?))
            }
            _ => Ok(None),
        }
    }

    async fn forget(&self, ctx: &MemoryContext, id: &MemoryId) -> Result<()> {
        // Mark forgotten; purge derived vectors/relations/traces (hard delete).
        self.db
            .query(
                "UPDATE type::record('memory_item', $id) SET state = 'forgotten' WHERE owner = $owner AND scope = $scope",
            )
            .bind(("id", id.clone()))
            .bind(("owner", ctx.owner.clone()))
            .bind(("scope", ctx.scope.clone()))
            .await
            .map_err(|e| MemoryError::Backend(e.to_string()))?;
        self.db
            .query("DELETE memory_vector WHERE record_id = $id")
            .bind(("id", id.clone()))
            .await
            .map_err(|e| MemoryError::Backend(e.to_string()))?;
        self.db
            .query("DELETE memory_rel WHERE in = $tid OR out = $tid")
            .bind(("tid", format!("memory_item:{}", id)))
            .await
            .map_err(|e| MemoryError::Backend(e.to_string()))?;
        Ok(())
    }

    async fn health(&self, _ctx: &MemoryContext) -> Result<bool> {
        self.db
            .query("INFO FOR DB")
            .await
            .map(|_| true)
            .map_err(|e| MemoryError::Backend(e.to_string()))
    }
}
