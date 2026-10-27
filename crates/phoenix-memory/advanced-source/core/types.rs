use serde::{Deserialize, Serialize};

/// Stable identifier for a single memory record (hex digest or SurrealDB `Thing`).
pub type MemoryId = String;
/// Identifier of the principal that owns a memory (user, agent, system).
pub type OwnerId = String;
/// Isolation boundary: workspace, project, session, or global.
pub type ScopeId = String;
/// Monotonic revision counter for optimistic-concurrency writes.
pub type Revision = u64;
/// Confidence in `[0.0, 1.0]`; `1.0` = confirmed, `<1.0` = inferred/uncertain.
pub type Confidence = f32;

/// A point in time, stored as Unix milliseconds (UTC).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Timestamp(pub i64);

impl Timestamp {
    /// Current UTC time in milliseconds.
    pub fn now() -> Self {
        use std::time::{SystemTime, UNIX_EPOCH};
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        Timestamp(ms)
    }

    pub fn as_millis(&self) -> i64 {
        self.0
    }
}

/// Status of the derived embedding for a record (vectors are rebuildable).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EmbeddingStatus {
    Pending,
    Ready,
    Unavailable,
}

impl Default for EmbeddingStatus {
    fn default() -> Self {
        EmbeddingStatus::Pending
    }
}
