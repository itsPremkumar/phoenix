use std::sync::Arc;

use async_trait::async_trait;
use uuid::Uuid;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::{
    EmbeddingStatus, LifecycleState, MemoryContext, MemoryError, MemoryId, MemoryKindMarker,
    MemoryRecord, Provenance, Result, Store, Timestamp, TriTemporal,
};
use super::model::{ LongTerm, LongTermKind };

/// Typed store for `LongTerm` memory, backed by SurrealDB.
pub struct LongTermStore {
    backend: Arc<SurrealDbBackend>,
}

impl LongTermStore {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }

    /// Build a canonical record from a domain value.
    pub fn to_record(&self, id: MemoryId, ctx: &MemoryContext, value: LongTerm) -> MemoryRecord<LongTerm> {
        let now = Timestamp::now();
        MemoryRecord {
            id,
            owner: ctx.owner.clone(),
            scope: ctx.scope.clone(),
            kind: LongTermKind::kind(),
            tier: LongTermKind::tier(),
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
impl Store<LongTermKind> for LongTermStore {
    type Value = LongTerm;

    async fn put(&self, ctx: &MemoryContext, value: LongTerm) -> Result<MemoryRecord<LongTerm>> {
        let id = format!("{}-{}", LongTermKind::kind().as_str(), Uuid::new_v4());
        let rec = self.to_record(id, ctx, value);
        self.backend.put(ctx, &rec).await?;
        Ok(rec)
    }

    async fn get(&self, ctx: &MemoryContext, id: &MemoryId) -> Result<Option<MemoryRecord<LongTerm>>> {
        self.backend.get::<LongTerm>(ctx, id).await
    }

    async fn forget(&self, ctx: &MemoryContext, id: &MemoryId) -> Result<()> {
        self.backend.forget(ctx, id).await
    }
}
