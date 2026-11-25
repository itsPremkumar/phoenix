// Fragment of the compat Store facade (split from store.rs; public API unchanged).
// `super::*` re-exposes the parent's items: Store, parse_key, unavailable,
// and the core_records/memory_types re-exports that the original file relied on.
use super::*;
use crate::*;
use phoenix_core::PhoenixError;

impl Store {

    #[allow(unused_variables)]
    pub async fn record_artifact_lineage(
        &self,
        thread_id: Option<phoenix_core::ThreadId>,
        run_id: Option<phoenix_core::RunId>,
        path: &str,
        kind: &str,
        content: &[u8],
        tool: Option<&str>,
    ) -> phoenix_core::Result<crate::artifacts::ArtifactLineage> {
        self.repositories
            .artifacts
            .record_artifact_lineage(thread_id, run_id, path, kind, content, tool)
            .await
    }

    #[allow(unused_variables)]
    pub async fn latest_artifact_digest(&self, path: &str) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .artifacts
            .latest_artifact_digest(path)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_artifact_lineage(
        &self,
        path: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::artifacts::ArtifactLineage>> {
        self.repositories
            .artifacts
            .list_artifact_lineage(path, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_run_artifacts(
        &self,
        run_id: phoenix_core::RunId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::artifacts::ArtifactLineage>> {
        self.repositories
            .artifacts
            .list_run_artifacts(run_id, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn upsert_brain_file(
        &self,
        name: &str,
        role: &str,
        owns: Option<&str>,
        digest: &str,
        bytes: usize,
        last_backup_path: Option<&str>,
    ) -> phoenix_core::Result<crate::brain::BrainFileRow> {
        self.repositories
            .artifacts
            .upsert_brain_file(name, role, owns, digest, bytes, last_backup_path)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_brain_files(&self) -> phoenix_core::Result<Vec<crate::brain::BrainFileRow>> {
        self.repositories.artifacts.list_brain_files().await
    }

    #[allow(unused_variables)]
    pub async fn delete_brain_file(&self, name: &str) -> phoenix_core::Result<bool> {
        self.repositories.artifacts.delete_brain_file(name).await
    }

    #[allow(unused_variables)]
    pub async fn create_brain_proposal(
        &self,
        proposal: crate::brain::NewBrainProposal,
    ) -> phoenix_core::Result<crate::brain::BrainProposalRow> {
        self.repositories
            .artifacts
            .create_brain_proposal(proposal)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_brain_proposals(
        &self,
        status: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::brain::BrainProposalRow>> {
        self.repositories
            .artifacts
            .list_brain_proposals(status, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn decide_brain_proposal(
        &self,
        id: &str,
        decision: &str,
        decided_by: Option<&str>,
    ) -> phoenix_core::Result<crate::brain::BrainProposalRow> {
        self.repositories
            .artifacts
            .decide_brain_proposal(id, decision, decided_by)
            .await
    }

}

#[async_trait::async_trait]
impl crate::ArtifactRepository for Store {
    forward_scoped_to!(artifacts, ArtifactRepository);
    async fn record_artifact_lineage(
        &self,
        thread_id: Option<phoenix_core::ThreadId>,
        run_id: Option<phoenix_core::RunId>,
        path: &str,
        kind: &str,
        content: &[u8],
        tool: Option<&str>,
    ) -> phoenix_core::Result<crate::artifacts::ArtifactLineage> {
        self.repositories
            .artifacts
            .record_artifact_lineage(thread_id, run_id, path, kind, content, tool)
            .await
    }
    async fn latest_artifact_digest(&self, path: &str) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .artifacts
            .latest_artifact_digest(path)
            .await
    }
    async fn contains_artifact_digest(
        &self,
        path: &str,
        digest: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .artifacts
            .contains_artifact_digest(path, digest)
            .await
    }
    async fn list_artifact_lineage(
        &self,
        path: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::artifacts::ArtifactLineage>> {
        self.repositories
            .artifacts
            .list_artifact_lineage(path, limit)
            .await
    }
    async fn list_run_artifacts(
        &self,
        run_id: phoenix_core::RunId,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::artifacts::ArtifactLineage>> {
        self.repositories
            .artifacts
            .list_run_artifacts(run_id, limit)
            .await
    }
    async fn upsert_brain_file(
        &self,
        name: &str,
        role: &str,
        owns: Option<&str>,
        digest: &str,
        bytes: usize,
        last_backup_path: Option<&str>,
    ) -> phoenix_core::Result<crate::brain::BrainFileRow> {
        self.repositories
            .artifacts
            .upsert_brain_file(name, role, owns, digest, bytes, last_backup_path)
            .await
    }
    async fn list_brain_files(&self) -> phoenix_core::Result<Vec<crate::brain::BrainFileRow>> {
        self.repositories.artifacts.list_brain_files().await
    }
    async fn delete_brain_file(&self, name: &str) -> phoenix_core::Result<bool> {
        self.repositories.artifacts.delete_brain_file(name).await
    }
    async fn create_brain_proposal(
        &self,
        proposal: crate::brain::NewBrainProposal,
    ) -> phoenix_core::Result<crate::brain::BrainProposalRow> {
        self.repositories
            .artifacts
            .create_brain_proposal(proposal)
            .await
    }
    async fn list_brain_proposals(
        &self,
        status: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::brain::BrainProposalRow>> {
        self.repositories
            .artifacts
            .list_brain_proposals(status, limit)
            .await
    }
    async fn decide_brain_proposal(
        &self,
        id: &str,
        decision: &str,
        decided_by: Option<&str>,
    ) -> phoenix_core::Result<crate::brain::BrainProposalRow> {
        self.repositories
            .artifacts
            .decide_brain_proposal(id, decision, decided_by)
            .await
    }
}

#[async_trait::async_trait]
impl crate::FileIntentRepository for Store {
    forward_scoped_to!(file_intents, FileIntentRepository);
    async fn begin_file_write(
        &self,
        thread_id: Option<phoenix_core::ThreadId>,
        run_id: Option<phoenix_core::RunId>,
        path: &str,
        operation: &str,
        tool: &str,
    ) -> phoenix_core::Result<String> {
        self.repositories
            .file_intents
            .begin_file_write(thread_id, run_id, path, operation, tool)
            .await
    }
    async fn finish_file_write(
        &self,
        intent_id: &str,
        succeeded: bool,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .file_intents
            .finish_file_write(intent_id, succeeded)
            .await
    }
    async fn renew_file_write(&self, intent_id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .file_intents
            .renew_file_write(intent_id)
            .await
    }
    async fn list_file_write_intents(
        &self,
        active_only: bool,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::file_intent_repository::FileWriteIntentRow>> {
        self.repositories
            .file_intents
            .list_file_write_intents(active_only, limit)
            .await
    }
    async fn reconcile_file_write_intent(
        &self,
        intent_id: &str,
        succeeded: bool,
        actor: &str,
        reason: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .file_intents
            .reconcile_file_write_intent(intent_id, succeeded, actor, reason)
            .await
    }
}

#[async_trait::async_trait]
impl crate::WorktreeRepository for Store {
    forward_scoped_to!(worktrees, WorktreeRepository);
    async fn provision(
        &self,
        scope_id: &str,
        base_branch: &str,
        branch: &str,
        path: &str,
        assignee: Option<&str>,
    ) -> phoenix_core::Result<crate::worktree::Worktree> {
        self.repositories
            .worktrees
            .provision(scope_id, base_branch, branch, path, assignee)
            .await
    }
    async fn assign(
        &self,
        worktree_id: &str,
        assignee: &str,
    ) -> phoenix_core::Result<crate::worktree::Worktree> {
        self.repositories
            .worktrees
            .assign(worktree_id, assignee)
            .await
    }
    async fn set_status(
        &self,
        worktree_id: &str,
        status: crate::worktree::WorktreeStatus,
    ) -> phoenix_core::Result<crate::worktree::Worktree> {
        self.repositories
            .worktrees
            .set_status(worktree_id, status)
            .await
    }
    async fn record_changes(
        &self,
        worktree_id: &str,
        changes: &[crate::worktree::ChangedFileInput],
    ) -> phoenix_core::Result<Vec<crate::worktree::ChangedFile>> {
        self.repositories
            .worktrees
            .record_changes(worktree_id, changes)
            .await
    }
    async fn set_conflict(
        &self,
        worktree_id: &str,
        path: &str,
        conflicted: bool,
    ) -> phoenix_core::Result<Option<crate::worktree::ChangedFile>> {
        self.repositories
            .worktrees
            .set_conflict(worktree_id, path, conflicted)
            .await
    }
    async fn integrate(
        &self,
        worktree_id: &str,
        outcome: &str,
        summary: &str,
    ) -> phoenix_core::Result<crate::worktree::IntegrationReport> {
        self.repositories
            .worktrees
            .integrate(worktree_id, outcome, summary)
            .await
    }
    async fn get_worktree(
        &self,
        worktree_id: &str,
    ) -> phoenix_core::Result<Option<crate::worktree::Worktree>> {
        self.repositories.worktrees.get_worktree(worktree_id).await
    }
    async fn list_worktrees(
        &self,
        scope_id: &str,
    ) -> phoenix_core::Result<Vec<crate::worktree::Worktree>> {
        self.repositories.worktrees.list_worktrees(scope_id).await
    }
    async fn list_changes(
        &self,
        worktree_id: &str,
    ) -> phoenix_core::Result<Vec<crate::worktree::ChangedFile>> {
        self.repositories.worktrees.list_changes(worktree_id).await
    }
}
