//! Owner-scoped artifact lineage and content-digest repository contract.

use crate::artifacts::ArtifactLineage;
use async_trait::async_trait;
use phoenix_core::{Result, RunId, ThreadId};
use std::sync::Arc;

#[async_trait]
pub trait ArtifactRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ArtifactRepository>;
    async fn record_artifact_lineage(
        &self,
        thread_id: Option<ThreadId>,
        run_id: Option<RunId>,
        path: &str,
        kind: &str,
        content: &[u8],
        tool: Option<&str>,
    ) -> Result<ArtifactLineage>;
    async fn latest_artifact_digest(&self, path: &str) -> Result<Option<String>>;
    async fn contains_artifact_digest(&self, path: &str, digest: &str) -> Result<bool>;
    async fn list_artifact_lineage(&self, path: &str, limit: usize)
        -> Result<Vec<ArtifactLineage>>;
    async fn list_run_artifacts(&self, run_id: RunId, limit: usize)
        -> Result<Vec<ArtifactLineage>>;
}
