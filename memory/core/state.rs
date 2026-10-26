use serde::{Deserialize, Serialize};

/// Lifecycle state of a memory record.
///
/// Borrowed from the SurrealDB Agent Memory mental model: supersession keeps
/// history; dormancy excludes by default; forgetting/purging deletes derived
/// vectors, caches, edges and traces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LifecycleState {
    /// Normal, retrievable, in force.
    Active,
    /// Excluded from default recall but retained (relevance decayed).
    Dormant,
    /// Superseded by a newer record; history retained.
    Superseded,
    /// Time/expiry elapsed; excluded by default.
    Expired,
    /// Model-inferred, awaiting human/agent approval before becoming active.
    Proposed,
    /// Explicitly erased; every derived artifact removed.
    Forgotten,
}

impl LifecycleState {
    /// Whether this state is returned by a default ("active only") recall.
    pub fn is_default_recallable(&self) -> bool {
        matches!(self, LifecycleState::Active)
    }
}
