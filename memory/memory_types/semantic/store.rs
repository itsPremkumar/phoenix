use std::sync::Arc;

use async_trait::async_trait;
use uuid::Uuid;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::{
    EmbeddingStatus, LifecycleState, MemoryContext, MemoryError, MemoryId, MemoryKindMarker,
    MemoryRecord, Provenance, Result, Store, Timestamp, TriTemporal,
};
use super::model::{ Semantic, SemanticKind };

/// Typed store for `Semantic` memory, backed by SurrealDB.
pub struct SemanticStore {
    backend: Arc<SurrealDbBackend>,
}

impl SemanticStore {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }

    /// Build a canonical record from a domain value.
    pub fn to_record(&self, id: MemoryId, ctx: &MemoryContext, value: Semantic) -> MemoryRecord<Semantic> {
        let now = Timestamp::now();
        MemoryRecord {
            id,
            owner: ctx.owner.clone(),
            scope: ctx.scope.clone(),
            kind: SemanticKind::kind(),
            tier: SemanticKind::tier(),
            value,
            provenance: Provenance::default(),
            temporal: TriTemporal { observed_at: now, known_at: now, valid_from: now, valid_to: None },
            confidence: 1.0,
            state: LifecycleState::Active,
            revision: 0,
            created_at: now,
            updated_at: now,
            embedding_status: EmbeddingStatus::Pending,
        }
    }
}

#[async_trait]
impl Store<SemanticKind> for SemanticStore {
    type Value = Semantic;

    async fn put(&self, ctx: &MemoryContext, value: Semantic) -> Result<MemoryRecord<Semantic>> {
        let id = format!("{}-{}", SemanticKind::kind().as_str(), Uuid::new_v4());
        let rec = self.to_record(id, ctx, value);
        self.backend.put(ctx, &rec).await?;
        Ok(rec)
    }

    async fn get(&self, ctx: &MemoryContext, id: &MemoryId) -> Result<Option<MemoryRecord<Semantic>>> {
        self.backend.get::<Semantic>(ctx, id).await
    }

    async fn forget(&self, ctx: &MemoryContext, id: &MemoryId) -> Result<()> {
        self.backend.forget(ctx, id).await
    }
}
