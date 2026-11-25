use crate::artifacts::ArtifactLineage;
use crate::brain::{BrainFileRow, BrainProposalRow, NewBrainProposal};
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

    // Brain file registry and proposal workflow. These live on the artifact
    // repository because they are the same owner-scoped SurrealDB store and
    // the compat facade reaches them through `repositories.artifacts`.
    async fn upsert_brain_file(
        &self,
        name: &str,
        role: &str,
        owns: Option<&str>,
        digest: &str,
        bytes: usize,
        last_backup_path: Option<&str>,
    ) -> Result<BrainFileRow>;
    async fn list_brain_files(&self) -> Result<Vec<BrainFileRow>>;
    async fn delete_brain_file(&self, name: &str) -> Result<bool>;
    async fn create_brain_proposal(&self, proposal: NewBrainProposal)
        -> Result<BrainProposalRow>;
    async fn list_brain_proposals(
        &self,
        status: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BrainProposalRow>>;
    async fn decide_brain_proposal(
        &self,
        id: &str,
        decision: &str,
        decided_by: Option<&str>,
    ) -> Result<BrainProposalRow>;
}
