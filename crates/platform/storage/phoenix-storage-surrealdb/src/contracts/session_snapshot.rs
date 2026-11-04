//! Owner-scoped session snapshots and validated import adapter contracts.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSnapshot {
    pub record_id: String,
    pub session_id: String,
    pub goal_id: Option<String>,
    pub version: i64,
    pub state: String,
    pub checksum: String,
    pub current: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportRecord {
    pub record_id: String,
    pub adapter: String,
    pub external_id: Option<String>,
    pub normalized_state: String,
    pub findings: Vec<String>,
    pub review: String,
    pub created_at: String,
}

#[async_trait]
pub trait SessionSnapshotRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn SessionSnapshotRepository>;
    async fn save_snapshot(
        &self,
        session_id: &str,
        goal_id: Option<&str>,
        version: i64,
        state: &str,
    ) -> Result<SessionSnapshot>;
    async fn current_snapshot(&self, session_id: &str) -> Result<Option<SessionSnapshot>>;
    async fn list_snapshots(&self, session_id: &str, limit: usize) -> Result<Vec<SessionSnapshot>>;
    async fn record_import(
        &self,
        adapter: &str,
        external_id: Option<&str>,
        normalized_state: &str,
        findings: &[String],
    ) -> Result<ImportRecord>;
    async fn resolve_import(&self, import_id: &str, decision: &str) -> Result<ImportRecord>;
}

pub fn snapshot_checksum(state: &str) -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    state.hash(&mut hasher);
    format!("{:x}", hasher.finish())
}

pub const SNAPSHOT_FORMAT_VERSION: i64 = 1;

pub fn validate_snapshot_state(state: &str) -> Result<()> {
    if state.trim().is_empty() {
        return Err(PhoenixError::Invalid("snapshot state is empty".into()));
    }
    serde_json::from_str::<serde_json::Value>(state)
        .map_err(|error| PhoenixError::Invalid(format!("snapshot state is not JSON: {error}")))?;
    Ok(())
}

#[async_trait]
pub trait ImportAdapter: Send + Sync {
    fn name(&self) -> &'static str;
    async fn normalize(&self, external: &str) -> Result<ImportNormalization>;
}

#[derive(Debug, Clone)]
pub struct ImportNormalization {
    pub normalized_state: String,
    pub findings: Vec<String>,
    pub safe: bool,
}
