//! Durable session snapshots and safe, reviewable import adapters.
//!
//! A *session snapshot* is a resumable, serialized view of an agent session
//! (goal, plan revision, open tasks, last assistant message, tool state). An
//! *import adapter* validates and normalises an externally produced snapshot
//! before it is accepted, so imports are reviewable and fail closed on anything
//! unexpected.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// A resumable session snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSnapshot {
    /// Phoenix record id (`session_snapshot:<uuid>`).
    pub record_id: String,
    /// Owning session/thread id.
    pub session_id: String,
    /// Owning goal id, if any.
    pub goal_id: Option<String>,
    /// Snapshot format version.
    pub version: i64,
    /// Serialised session state (JSON).
    pub state: String,
    /// Opaque checksum over `state` for integrity.
    pub checksum: String,
    /// Whether this snapshot is the current resume point.
    pub current: bool,
    /// ISO timestamp.
    pub created_at: String,
}

/// A reviewable import record produced by an import adapter.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportRecord {
    /// Phoenix record id (`snapshot_import:<uuid>`).
    pub record_id: String,
    /// Source adapter that produced the import (`jcode`, `openai`, `generic`).
    pub adapter: String,
    /// Original external snapshot id, if known.
    pub external_id: Option<String>,
    /// Normalised [`SessionSnapshot::state`] (JSON).
    pub normalized_state: String,
    /// Validation findings, for operator review.
    pub findings: Vec<String>,
    /// `pending` | `accepted` | `rejected`.
    pub review: String,
    /// ISO timestamp.
    pub created_at: String,
}

/// Owner-bound session snapshots and import adapters.
#[async_trait]
pub trait SessionSnapshotRepository: Send + Sync {
    /// Return an owner-scoped view of this repository.
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn SessionSnapshotRepository>;

    /// Persist a snapshot and mark it current (demoting any prior current one).
    async fn save_snapshot(
        &self,
        session_id: &str,
        goal_id: Option<&str>,
        version: i64,
        state: &str,
    ) -> Result<SessionSnapshot>;

    /// Load the current snapshot for a session, if any.
    async fn current_snapshot(&self, session_id: &str) -> Result<Option<SessionSnapshot>>;

    /// List snapshots for a session, newest first.
    async fn list_snapshots(&self, session_id: &str, limit: usize) -> Result<Vec<SessionSnapshot>>;

    /// Record an import produced by an adapter for review.
    async fn record_import(
        &self,
        adapter: &str,
        external_id: Option<&str>,
        normalized_state: &str,
        findings: &[String],
    ) -> Result<ImportRecord>;

    /// Accept or reject a pending import.
    async fn resolve_import(
        &self,
        import_id: &str,
        decision: &str,
    ) -> Result<ImportRecord>;
}

/// Compute an integrity checksum over snapshot state.
pub fn snapshot_checksum(state: &str) -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    state.hash(&mut hasher);
    format!("{:x}", hasher.finish())
}

/// Current snapshot format version understood by this build.
pub const SNAPSHOT_FORMAT_VERSION: i64 = 1;

/// Validate that a normalized state is non-empty JSON.
pub fn validate_snapshot_state(state: &str) -> Result<()> {
    if state.trim().is_empty() {
        return Err(PhoenixError::Invalid("snapshot state is empty".into()));
    }
    serde_json::from_str::<serde_json::Value>(state)
        .map_err(|error| PhoenixError::Invalid(format!("snapshot state is not JSON: {error}")))?;
    Ok(())
}

/// An import adapter normalises an external payload into Phoenix state and
/// returns reviewable findings. Implementations are fail-closed: any unknown
/// field or structural surprise is reported in `findings` rather than silently
/// dropped.
#[async_trait]
pub trait ImportAdapter: Send + Sync {
    /// Adapter name, e.g. `jcode`.
    fn name(&self) -> &'static str;

    /// Normalise external JSON into Phoenix snapshot state, collecting findings.
    async fn normalize(&self, external: &str) -> Result<ImportNormalization>;
}

/// Result of running an [`ImportAdapter`].
#[derive(Debug, Clone)]
pub struct ImportNormalization {
    /// Normalised Phoenix snapshot state (JSON).
    pub normalized_state: String,
    /// Non-fatal findings for operator review.
    pub findings: Vec<String>,
    /// True when the adapter considers the import safe to accept.
    pub safe: bool,
}
