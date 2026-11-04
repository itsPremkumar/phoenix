use std::sync::Arc;

use async_trait::async_trait;
use uuid::Uuid;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::{
    EmbeddingStatus, LifecycleState, MemoryContext, MemoryError, MemoryId, MemoryKindMarker,
    MemoryRecord, Provenance, Result, Store, Timestamp, TriTemporal,
};
use super::model::{ Goal, GoalKind };

/// Typed store for `Goal` memory, backed by SurrealDB.
pub struct GoalStore {
    backend: Arc<SurrealDbBackend>,
}

impl GoalStore {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }

    /// Build a canonical record from a domain value.
    pub fn to_record(&self, id: MemoryId, ctx: &MemoryContext, value: Goal) -> MemoryRecord<Goal> {
        let now = Timestamp::now();
        MemoryRecord {
            id,
            owner: ctx.owner.clone(),
            scope: ctx.scope.clone(),
            kind: GoalKind::kind(),
            tier: GoalKind::tier(),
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
impl Store<GoalKind> for GoalStore {
    type Value = Goal;

    async fn put(&self, ctx: &MemoryContext, value: Goal) -> Result<MemoryRecord<Goal>> {
        let id = format!("{}-{}", GoalKind::kind().as_str(), Uuid::new_v4());
        let rec = self.to_record(id, ctx, value);
        self.backend.put(ctx, &rec).await?;
        Ok(rec)
    }

    async fn get(&self, ctx: &MemoryContext, id: &MemoryId) -> Result<Option<MemoryRecord<Goal>>> {
        self.backend.get::<Goal>(ctx, id).await
    }

    async fn forget(&self, ctx: &MemoryContext, id: &MemoryId) -> Result<()> {
        self.backend.forget(ctx, id).await
    }
}
