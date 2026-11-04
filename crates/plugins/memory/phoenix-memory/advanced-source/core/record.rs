use serde::{Deserialize, Serialize};

use crate::core::{
    CognitiveTier, Confidence, EmbeddingStatus, LifecycleState, MemoryId, MemoryKind, OwnerId,
    Provenance, Revision, ScopeId, Timestamp, TriTemporal,
};

/// The universal memory record.
///
/// A single envelope wraps a typed `value` together with all the metadata the
/// framework needs to store, retrieve, reconcile, decay, and forget it: kind,
/// cognitive tier, owner/scope, provenance, tri-temporal fields, confidence,
/// lifecycle state, and embedding status.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MemoryRecord<T> {
    pub id: MemoryId,
    pub owner: OwnerId,
    pub scope: ScopeId,
    pub kind: MemoryKind,
    pub tier: CognitiveTier,
    pub value: T,
    pub provenance: Provenance,
    pub temporal: TriTemporal,
    pub confidence: Confidence,
    pub state: LifecycleState,
    pub revision: Revision,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub embedding_status: EmbeddingStatus,
}

impl<T> MemoryRecord<T> {
    /// Apply an optimistic-version check: fails if `self.revision != expected`.
    pub fn check_revision(&self, expected: Revision) -> bool {
        self.revision == expected
    }

    /// Advance the revision and bump `updated_at`.
    pub fn bump(&mut self) {
        self.revision += 1;
        self.updated_at = Timestamp::now();
    }
}

/// A record with its embedding attached (used by vector/hybrid retrieval).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EmbeddedRecord<T> {
    #[serde(flatten)]
    pub record: MemoryRecord<T>,
    /// Optional dense vector; `None` when embedding is unavailable.
    pub vector: Option<Vec<f32>>,
}
