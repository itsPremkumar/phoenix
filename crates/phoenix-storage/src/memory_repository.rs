//! Backend-neutral persistence contract for Phoenix's agent-memory workflows.
//!
//! The row types are Phoenix domain values. Implementations may store them in SQLite,
//! SurrealDB, or another backend; callers must not depend on a concrete database handle.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use std::sync::Arc;

use crate::{
    BeliefRow, EpisodicRow, ExperienceRow, MemoryAge, MemoryCapture, MemoryConflictRow,
    MemoryHealthCounters, MemoryPreferenceRow, MemoryRecordFilter, MemoryRecordPatch,
    MemoryRelationRow, MemoryRow, MemorySummaryRow, NativeMemoryHit, PendingMemoryProposalRow,
    ProceduralRow, ProspectiveRow, SemanticConflictRow, SemanticRow, Store, VectorCandidate, WorkingRow,
};

#[async_trait]
#[allow(unused_variables)]
pub trait MemoryRepository: Send + Sync {
    /// Return an owner-bound view. Backends that support native row ownership must apply
    /// this owner filter to every read, search, graph traversal, trace and mutation.
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn MemoryRepository>;

    async fn insert_memory_record(&self, row: &MemoryRow, index_body: &str) -> Result<()> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(insert_memory_record)
        )))
    }
    async fn list_memory_records(
        &self,
        filter: &MemoryRecordFilter,
        limit: usize,
    ) -> Result<Vec<MemoryRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(list_memory_records)
        )))
    }
    async fn count_memory_records_by_kind(&self, scope: &str) -> Result<Vec<(String, usize)>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(count_memory_records_by_kind)
        )))
    }
    async fn count_memory_records(&self, kind: &str, scope: &str) -> Result<usize> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(count_memory_records)
        )))
    }
    async fn oldest_memory_records(
        &self,
        kind: &str,
        scope: &str,
        limit: usize,
    ) -> Result<Vec<MemoryRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(oldest_memory_records)
        )))
    }
    async fn update_memory_record(&self, id: &str, patch: &MemoryRecordPatch) -> Result<bool> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(update_memory_record)
        )))
    }
    async fn reinforce_memory_record(&self, id: &str) -> Result<bool> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(reinforce_memory_record)
        )))
    }
    async fn record_procedure_outcome(&self, id: &str, success: bool) -> Result<bool> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(record_procedure_outcome)
        )))
    }
    async fn supersede_memory_record(&self, id: &str, superseded_by: &str) -> Result<bool> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(supersede_memory_record)
        )))
    }
    async fn touch_memory_record(&self, id: &str) -> Result<()> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(touch_memory_record)
        )))
    }
    async fn set_memory_record_embedding(
        &self,
        id: &str,
        embedding: &[f32],
        model: &str,
    ) -> Result<()> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(set_memory_record_embedding)
        )))
    }
    async fn delete_memory_record(&self, id: &str) -> Result<bool> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(delete_memory_record)
        )))
    }
    async fn search_memory_fts(
        &self,
        match_expression: &str,
        scope: Option<&str>,
        limit: usize,
    ) -> Result<Vec<crate::LexicalHit>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(search_memory_fts)
        )))
    }
    async fn update_memory_fts(&self, record_id: &str, body: &str) -> Result<()> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(update_memory_fts)
        )))
    }
    async fn delete_memory_fts(&self, record_id: &str) -> Result<bool> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(delete_memory_fts)
        )))
    }
    async fn rebuild_memory_fts(&self) -> Result<usize> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(rebuild_memory_fts)
        )))
    }
    async fn reindex_memory_record(&self, record_id: &str) -> Result<bool> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(reindex_memory_record)
        )))
    }
    async fn list_memory_vectors(
        &self,
        scope: Option<&str>,
        kinds: &[String],
        limit: usize,
    ) -> Result<Vec<VectorCandidate>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(list_memory_vectors)
        )))
    }
    async fn insert_memory_relation(&self, row: &MemoryRelationRow) -> Result<()> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(insert_memory_relation)
        )))
    }
    async fn list_memory_relations(&self, from_id: &str) -> Result<Vec<MemoryRelationRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(list_memory_relations)
        )))
    }
    async fn list_memory_relations_at(
        &self,
        from_id: &str,
        valid_at: Option<&str>,
    ) -> Result<Vec<MemoryRelationRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(list_memory_relations_at)
        )))
    }
    async fn upsert_memory_preference(&self, row: &MemoryPreferenceRow) -> Result<()> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(upsert_memory_preference)
        )))
    }
    async fn list_memory_preferences(
        &self,
        scope: &str,
        subject: Option<&str>,
    ) -> Result<Vec<MemoryPreferenceRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(list_memory_preferences)
        )))
    }
    async fn delete_memory_preference(&self, id: &str) -> Result<bool> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(delete_memory_preference)
        )))
    }
    async fn insert_memory_summary(&self, row: &MemorySummaryRow) -> Result<()> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(insert_memory_summary)
        )))
    }
    async fn list_memory_summaries(
        &self,
        scope: &str,
        thread_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemorySummaryRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(list_memory_summaries)
        )))
    }
    async fn insert_memory_conflict(&self, row: &MemoryConflictRow) -> Result<()> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(insert_memory_conflict)
        )))
    }
    async fn list_memory_conflicts(
        &self,
        scope: &str,
        status: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemoryConflictRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(list_memory_conflicts)
        )))
    }
    async fn resolve_memory_conflict(
        &self,
        id: &str,
        status: &str,
        resolution: &str,
    ) -> Result<bool> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(resolve_memory_conflict)
        )))
    }
    async fn expire_memory_records(&self) -> Result<usize> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(expire_memory_records)
        )))
    }
    async fn get_memory_record_by_key(&self, scope: &str, key: &str) -> Result<Option<MemoryRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(get_memory_record_by_key)
        )))
    }
    async fn memory_health(&self, scope: &str) -> Result<MemoryHealthCounters> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(memory_health)
        )))
    }
    async fn memory_age_profile(&self, scope: &str) -> Result<Vec<MemoryAge>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(memory_age_profile)
        )))
    }
    async fn memory_capture_profile(
        &self,
        scope: &str,
        limit: usize,
    ) -> Result<Vec<MemoryCapture>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(memory_capture_profile)
        )))
    }
    async fn insert_consolidation_proposal(
        &self,
        row: &crate::ConsolidationProposalRow,
    ) -> Result<()> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(insert_consolidation_proposal)
        )))
    }
    async fn get_consolidation_proposal(
        &self,
        id: &str,
    ) -> Result<Option<crate::ConsolidationProposalRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(get_consolidation_proposal)
        )))
    }
    async fn list_consolidation_proposals(
        &self,
        scope: &str,
        status: Option<&str>,
        limit: usize,
    ) -> Result<Vec<crate::ConsolidationProposalRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(list_consolidation_proposals)
        )))
    }
    async fn resolve_consolidation_proposal(
        &self,
        id: &str,
        status: &str,
        note: Option<&str>,
    ) -> Result<bool> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(resolve_consolidation_proposal)
        )))
    }
    async fn insert_belief(&self, row: &BeliefRow) -> Result<()> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(insert_belief)
        )))
    }
    async fn get_belief(&self, id: &str) -> Result<Option<BeliefRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(get_belief)
        )))
    }
    async fn list_beliefs(
        &self,
        scope: &str,
        subject: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BeliefRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(list_beliefs)
        )))
    }
    async fn list_all_beliefs(&self, limit: usize) -> Result<Vec<BeliefRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(list_all_beliefs)
        )))
    }
    async fn revise_belief(
        &self,
        id: &str,
        confidence: f64,
        status: &str,
        evidence: &[String],
        contra_evidence: &[String],
        reason: Option<&str>,
    ) -> Result<bool> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(revise_belief)
        )))
    }
    async fn insert_experience(&self, row: &ExperienceRow) -> Result<()> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(insert_experience)
        )))
    }
    async fn list_experiences(&self, scope: &str, limit: usize) -> Result<Vec<ExperienceRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(list_experiences)
        )))
    }
    async fn list_all_experiences(&self, limit: usize) -> Result<Vec<ExperienceRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(list_all_experiences)
        )))
    }
    async fn record_experience_outcome(
        &self,
        id: &str,
        success: bool,
        evidence: Option<&str>,
    ) -> Result<bool> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(record_experience_outcome)
        )))
    }
    async fn retire_weak_experiences(&self, scope: &str) -> Result<usize> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(retire_weak_experiences)
        )))
    }
    async fn list_procedural(&self, scope: &str) -> Result<Vec<ProceduralRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(list_procedural)
        )))
    }
    async fn list_episodic(&self, scope: &str, limit: usize) -> Result<Vec<EpisodicRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(list_episodic)
        )))
    }
    async fn insert_episodic(&self, row: &EpisodicRow) -> Result<()> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(insert_episodic)
        )))
    }
    async fn delete_episodic(&self, id: &str) -> Result<bool> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(delete_episodic)
        )))
    }
    async fn insert_semantic(&self, row: &SemanticRow) -> Result<()> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(insert_semantic)
        )))
    }
    async fn list_semantic(&self, scope: &str, limit: usize) -> Result<Vec<SemanticRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(list_semantic)
        )))
    }
    async fn update_semantic(
        &self,
        id: &str,
        state: &str,
        confidence: Option<f64>,
    ) -> Result<bool> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(update_semantic)
        )))
    }
    /// Apply a set of semantic-state changes atomically within one scope.
    async fn update_semantic_states(
        &self,
        scope: &str,
        updates: &[(String, String, String, Option<String>)],
        conflicts: &[SemanticConflictRow],
    ) -> Result<()> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(update_semantic_states)
        )))
    }
    async fn list_semantic_conflicts(&self, scope: &str, limit: usize) -> Result<Vec<SemanticConflictRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(list_semantic_conflicts)
        )))
    }
    async fn delete_semantic(&self, id: &str) -> Result<bool> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(delete_semantic)
        )))
    }
    async fn insert_procedural(&self, row: &ProceduralRow) -> Result<()> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(insert_procedural)
        )))
    }
    async fn delete_procedural(&self, id: &str) -> Result<bool> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(delete_procedural)
        )))
    }
    async fn set_working(
        &self,
        id: &str,
        scope: &str,
        task_id: &str,
        key: &str,
        value: &str,
        expires_at: Option<&str>,
    ) -> Result<()> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(set_working)
        )))
    }
    async fn list_working(&self, scope: &str) -> Result<Vec<WorkingRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(list_working)
        )))
    }
    async fn clear_working(&self, scope: &str) -> Result<usize> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(clear_working)
        )))
    }
    async fn delete_working(&self, scope: &str, id: &str) -> Result<bool> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(delete_working)
        )))
    }
    async fn insert_prospective(&self, row: &ProspectiveRow) -> Result<()> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(insert_prospective)
        )))
    }
    async fn list_prospective(&self, scope: &str) -> Result<Vec<ProspectiveRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(list_prospective)
        )))
    }
    async fn resolve_prospective(&self, id: &str, state: &str) -> Result<bool> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(resolve_prospective)
        )))
    }
    async fn cognitive_overview(&self, scope: &str) -> Result<Vec<(String, usize)>> {
        let episodic = self.list_episodic(scope, 1000).await?.len();
        let semantic = self.list_semantic(scope, 1000).await?.len();
        let procedural = self.list_procedural(scope).await?.len();
        let working = self.list_working(scope).await?.len();
        let prospective = self.list_prospective(scope).await?.len();
        Ok(vec![
            ("episodic".into(), episodic),
            ("semantic".into(), semantic),
            ("procedural".into(), procedural),
            ("working".into(), working),
            ("prospective".into(), prospective),
        ])
    }
    async fn failure_counts(&self) -> Result<Vec<(String, usize)>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(failure_counts)
        )))
    }
    async fn insert_pending_memory_proposal(&self, row: &PendingMemoryProposalRow) -> Result<()> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(insert_pending_memory_proposal)
        )))
    }
    async fn list_pending_memory_proposals(&self) -> Result<Vec<PendingMemoryProposalRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(list_pending_memory_proposals)
        )))
    }
    async fn get_pending_memory_proposal(
        &self,
        id: &str,
    ) -> Result<Option<PendingMemoryProposalRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(get_pending_memory_proposal)
        )))
    }
    async fn reject_pending_memory_proposal(&self, id: &str) -> Result<bool> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(reject_pending_memory_proposal)
        )))
    }
    async fn search_memory(
        &self,
        query: &str,
        scope: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemoryRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(search_memory)
        )))
    }
    async fn get_memory(&self, id: &str) -> Result<Option<MemoryRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(get_memory)
        )))
    }
    async fn search_memory_terms(
        &self,
        terms: &[String],
        scope: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemoryRow>> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(search_memory_terms)
        )))
    }
    /// Use native database fusion when available. `None` selects Phoenix's existing
    /// lexical/vector fallback for backends without that capability.
    async fn native_memory_recall(
        &self,
        query: &str,
        scope: Option<&str>,
        embedding: Option<&[f32]>,
        candidate_limit: usize,
    ) -> Result<Option<Vec<NativeMemoryHit>>> {
        let _ = (query, scope, embedding, candidate_limit);
        Ok(None)
    }
    /// Whether this backend supplies a native search engine whose result semantics
    /// must be preserved instead of silently falling back to another ranker.
    fn has_native_memory_recall(&self) -> bool {
        false
    }
    async fn prune_expired_memories(&self) -> Result<usize> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(prune_expired_memories)
        )))
    }
    async fn prune_duplicate_memories(&self) -> Result<usize> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(prune_duplicate_memories)
        )))
    }
    async fn journal_recall(
        &self,
        scope: &str,
        query: &str,
        tiers: &[String],
        hits: &[String],
    ) -> Result<()> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(journal_recall)
        )))
    }
    async fn journal_consolidation(
        &self,
        scope: &str,
        from_tier: &str,
        to_tier: &str,
        moved: usize,
        identifiers: &[String],
    ) -> Result<()> {
        Err(PhoenixError::Unavailable(format!(
            "memory repository operation {} is not implemented by this backend",
            stringify!(journal_consolidation)
        )))
    }
}

#[async_trait]
impl MemoryRepository for Store {
    fn scoped_to(&self, _owner_id: &str) -> Arc<dyn MemoryRepository> {
        Arc::new(self.clone())
    }

    async fn insert_memory_record(&self, row: &MemoryRow, index_body: &str) -> Result<()> {
        Store::insert_memory_record(self, row, index_body).await
    }
    async fn list_memory_records(
        &self,
        filter: &MemoryRecordFilter,
        limit: usize,
    ) -> Result<Vec<MemoryRow>> {
        Store::list_memory_records(self, filter, limit).await
    }
    async fn count_memory_records_by_kind(&self, scope: &str) -> Result<Vec<(String, usize)>> {
        Store::count_memory_records_by_kind(self, scope).await
    }
    async fn count_memory_records(&self, kind: &str, scope: &str) -> Result<usize> {
        Store::count_memory_records(self, kind, scope).await
    }
    async fn oldest_memory_records(
        &self,
        kind: &str,
        scope: &str,
        limit: usize,
    ) -> Result<Vec<MemoryRow>> {
        Store::oldest_memory_records(self, kind, scope, limit).await
    }
    async fn update_memory_record(&self, id: &str, patch: &MemoryRecordPatch) -> Result<bool> {
        Store::update_memory_record(self, id, patch).await
    }
    async fn reinforce_memory_record(&self, id: &str) -> Result<bool> {
        Store::reinforce_memory_record(self, id).await
    }
    async fn record_procedure_outcome(&self, id: &str, success: bool) -> Result<bool> {
        Store::record_procedure_outcome(self, id, success).await
    }
    async fn supersede_memory_record(&self, id: &str, by: &str) -> Result<bool> {
        Store::supersede_memory_record(self, id, by).await
    }
    async fn touch_memory_record(&self, id: &str) -> Result<()> {
        Store::touch_memory_record(self, id).await
    }
    async fn set_memory_record_embedding(
        &self,
        id: &str,
        embedding: &[f32],
        model: &str,
    ) -> Result<()> {
        Store::set_memory_record_embedding(self, id, embedding, model).await
    }
    async fn delete_memory_record(&self, id: &str) -> Result<bool> {
        Store::delete_memory_record(self, id).await
    }
    async fn search_memory_fts(
        &self,
        query: &str,
        scope: Option<&str>,
        limit: usize,
    ) -> Result<Vec<crate::LexicalHit>> {
        Store::search_memory_fts(self, query, scope, limit).await
    }
    async fn update_memory_fts(&self, id: &str, body: &str) -> Result<()> {
        Store::update_memory_fts(self, id, body).await
    }
    async fn delete_memory_fts(&self, id: &str) -> Result<bool> {
        Store::delete_memory_fts(self, id).await
    }
    async fn rebuild_memory_fts(&self) -> Result<usize> {
        Store::rebuild_memory_fts(self).await
    }
    async fn reindex_memory_record(&self, id: &str) -> Result<bool> {
        Store::reindex_memory_record(self, id).await
    }
    async fn list_memory_vectors(
        &self,
        scope: Option<&str>,
        kinds: &[String],
        limit: usize,
    ) -> Result<Vec<VectorCandidate>> {
        Store::list_memory_vectors(self, scope, kinds, limit).await
    }
    async fn insert_memory_relation(&self, row: &MemoryRelationRow) -> Result<()> {
        Store::insert_memory_relation(self, row).await
    }
    async fn list_memory_relations(&self, id: &str) -> Result<Vec<MemoryRelationRow>> {
        Store::list_memory_relations(self, id).await
    }
    async fn list_memory_relations_at(
        &self,
        id: &str,
        at: Option<&str>,
    ) -> Result<Vec<MemoryRelationRow>> {
        Store::list_memory_relations_at(self, id, at).await
    }
    async fn upsert_memory_preference(&self, row: &MemoryPreferenceRow) -> Result<()> {
        Store::upsert_memory_preference(self, row).await
    }
    async fn list_memory_preferences(
        &self,
        scope: &str,
        subject: Option<&str>,
    ) -> Result<Vec<MemoryPreferenceRow>> {
        Store::list_memory_preferences(self, scope, subject).await
    }
    async fn delete_memory_preference(&self, id: &str) -> Result<bool> {
        Store::delete_memory_preference(self, id).await
    }
    async fn insert_memory_summary(&self, row: &MemorySummaryRow) -> Result<()> {
        Store::insert_memory_summary(self, row).await
    }
    async fn list_memory_summaries(
        &self,
        scope: &str,
        thread: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemorySummaryRow>> {
        Store::list_memory_summaries(self, scope, thread, limit).await
    }
    async fn insert_memory_conflict(&self, row: &MemoryConflictRow) -> Result<()> {
        Store::insert_memory_conflict(self, row).await
    }
    async fn list_memory_conflicts(
        &self,
        scope: &str,
        status: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemoryConflictRow>> {
        Store::list_memory_conflicts(self, scope, status, limit).await
    }
    async fn resolve_memory_conflict(
        &self,
        id: &str,
        status: &str,
        resolution: &str,
    ) -> Result<bool> {
        Store::resolve_memory_conflict(self, id, status, resolution).await
    }
    async fn expire_memory_records(&self) -> Result<usize> {
        Store::expire_memory_records(self).await
    }
    async fn get_memory_record_by_key(&self, scope: &str, key: &str) -> Result<Option<MemoryRow>> {
        Store::get_memory_record_by_key(self, scope, key).await
    }
    async fn memory_health(&self, scope: &str) -> Result<MemoryHealthCounters> {
        Store::memory_health(self, scope).await
    }
    async fn memory_age_profile(&self, scope: &str) -> Result<Vec<MemoryAge>> {
        Store::memory_age_profile(self, scope).await
    }
    async fn memory_capture_profile(
        &self,
        scope: &str,
        limit: usize,
    ) -> Result<Vec<MemoryCapture>> {
        Store::memory_capture_profile(self, scope, limit).await
    }
    async fn insert_consolidation_proposal(
        &self,
        row: &crate::ConsolidationProposalRow,
    ) -> Result<()> {
        Store::insert_consolidation_proposal(self, row).await
    }
    async fn get_consolidation_proposal(
        &self,
        id: &str,
    ) -> Result<Option<crate::ConsolidationProposalRow>> {
        Store::get_consolidation_proposal(self, id).await
    }
    async fn list_consolidation_proposals(
        &self,
        scope: &str,
        status: Option<&str>,
        limit: usize,
    ) -> Result<Vec<crate::ConsolidationProposalRow>> {
        Store::list_consolidation_proposals(self, scope, status, limit).await
    }
    async fn resolve_consolidation_proposal(
        &self,
        id: &str,
        status: &str,
        note: Option<&str>,
    ) -> Result<bool> {
        Store::resolve_consolidation_proposal(self, id, status, note).await
    }
    async fn insert_belief(&self, row: &BeliefRow) -> Result<()> {
        Store::insert_belief(self, row).await
    }
    async fn get_belief(&self, id: &str) -> Result<Option<BeliefRow>> {
        Store::get_belief(self, id).await
    }
    async fn list_beliefs(
        &self,
        scope: &str,
        subject: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BeliefRow>> {
        Store::list_beliefs(self, scope, subject, limit).await
    }
    async fn list_all_beliefs(&self, limit: usize) -> Result<Vec<BeliefRow>> {
        Store::list_all_beliefs(self, limit).await
    }
    async fn revise_belief(
        &self,
        id: &str,
        confidence: f64,
        status: &str,
        evidence: &[String],
        contra_evidence: &[String],
        reason: Option<&str>,
    ) -> Result<bool> {
        Store::revise_belief(
            self,
            id,
            confidence,
            status,
            evidence,
            contra_evidence,
            reason,
        )
        .await
    }
    async fn insert_experience(&self, row: &ExperienceRow) -> Result<()> {
        Store::insert_experience(self, row).await
    }
    async fn list_experiences(&self, scope: &str, limit: usize) -> Result<Vec<ExperienceRow>> {
        Store::list_experiences(self, scope, limit).await
    }
    async fn list_all_experiences(&self, limit: usize) -> Result<Vec<ExperienceRow>> {
        Store::list_all_experiences(self, limit).await
    }
    async fn record_experience_outcome(
        &self,
        id: &str,
        success: bool,
        evidence: Option<&str>,
    ) -> Result<bool> {
        Store::record_experience_outcome(self, id, success, evidence).await
    }
    async fn retire_weak_experiences(&self, scope: &str) -> Result<usize> {
        Store::retire_weak_experiences(self, scope).await
    }
    async fn list_procedural(&self, scope: &str) -> Result<Vec<ProceduralRow>> {
        Store::list_procedural(self, scope).await
    }
    async fn list_episodic(&self, scope: &str, limit: usize) -> Result<Vec<EpisodicRow>> {
        Store::list_episodic(self, scope, limit).await
    }
    async fn insert_episodic(&self, row: &EpisodicRow) -> Result<()> {
        Store::insert_episodic(self, row).await
    }
    async fn delete_episodic(&self, id: &str) -> Result<bool> {
        Store::delete_episodic(self, id).await
    }
    async fn insert_semantic(&self, row: &SemanticRow) -> Result<()> {
        Store::insert_semantic(self, row).await
    }
    async fn list_semantic(&self, scope: &str, limit: usize) -> Result<Vec<SemanticRow>> {
        Store::list_semantic(self, scope, limit).await
    }
    async fn update_semantic(
        &self,
        id: &str,
        state: &str,
        confidence: Option<f64>,
    ) -> Result<bool> {
        Store::update_semantic(self, id, state, confidence).await
    }
    async fn update_semantic_states(
        &self,
        scope: &str,
        updates: &[(String, String, String, Option<String>)],
        conflicts: &[SemanticConflictRow],
    ) -> Result<()> {
        Store::update_semantic_states(self, scope, updates, conflicts).await
    }
    async fn list_semantic_conflicts(&self, scope: &str, limit: usize) -> Result<Vec<SemanticConflictRow>> {
        Store::list_semantic_conflicts(self, scope, limit).await
    }
    async fn delete_semantic(&self, id: &str) -> Result<bool> {
        Store::delete_semantic(self, id).await
    }
    async fn insert_procedural(&self, row: &ProceduralRow) -> Result<()> {
        Store::insert_procedural(self, row).await
    }
    async fn delete_procedural(&self, id: &str) -> Result<bool> {
        Store::delete_procedural(self, id).await
    }
    async fn set_working(
        &self,
        id: &str,
        scope: &str,
        task_id: &str,
        key: &str,
        value: &str,
        expires_at: Option<&str>,
    ) -> Result<()> {
        Store::set_working(self, id, scope, task_id, key, value, expires_at).await
    }
    async fn list_working(&self, scope: &str) -> Result<Vec<WorkingRow>> {
        Store::list_working(self, scope).await
    }
    async fn clear_working(&self, scope: &str) -> Result<usize> {
        Store::clear_working(self, scope).await
    }
    async fn delete_working(&self, scope: &str, id: &str) -> Result<bool> {
        Store::delete_working(self, scope, id).await
    }
    async fn insert_prospective(&self, row: &ProspectiveRow) -> Result<()> {
        Store::insert_prospective(self, row).await
    }
    async fn list_prospective(&self, scope: &str) -> Result<Vec<ProspectiveRow>> {
        Store::list_prospective(self, scope).await
    }
    async fn resolve_prospective(&self, id: &str, state: &str) -> Result<bool> {
        Store::resolve_prospective(self, id, state).await
    }
    async fn cognitive_overview(&self, scope: &str) -> Result<Vec<(String, usize)>> {
        Store::cognitive_overview(self, scope).await
    }
    async fn failure_counts(&self) -> Result<Vec<(String, usize)>> {
        Store::failure_counts(self).await
    }
    async fn insert_pending_memory_proposal(&self, row: &PendingMemoryProposalRow) -> Result<()> {
        Store::insert_pending_memory_proposal(self, row).await
    }
    async fn list_pending_memory_proposals(&self) -> Result<Vec<PendingMemoryProposalRow>> {
        Store::list_pending_memory_proposals(self).await
    }
    async fn get_pending_memory_proposal(
        &self,
        id: &str,
    ) -> Result<Option<PendingMemoryProposalRow>> {
        Store::get_pending_memory_proposal(self, id).await
    }
    async fn reject_pending_memory_proposal(&self, id: &str) -> Result<bool> {
        Store::reject_pending_memory_proposal(self, id).await
    }
    async fn search_memory(
        &self,
        query: &str,
        scope: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemoryRow>> {
        Store::search_memory(self, query, scope, limit).await
    }
    async fn get_memory(&self, id: &str) -> Result<Option<MemoryRow>> {
        Store::get_memory(self, id).await
    }
    async fn search_memory_terms(
        &self,
        terms: &[String],
        scope: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemoryRow>> {
        Store::search_memory_terms(self, terms, scope, limit).await
    }
    async fn prune_expired_memories(&self) -> Result<usize> {
        Store::prune_expired_memories(self).await
    }
    async fn prune_duplicate_memories(&self) -> Result<usize> {
        Store::prune_duplicate_memories(self).await
    }
    async fn journal_recall(
        &self,
        scope: &str,
        query: &str,
        tiers: &[String],
        hits: &[String],
    ) -> Result<()> {
        Store::journal_recall(self, scope, query, tiers, hits).await
    }
    async fn journal_consolidation(
        &self,
        scope: &str,
        from_tier: &str,
        to_tier: &str,
        moved: usize,
        identifiers: &[String],
    ) -> Result<()> {
        Store::journal_consolidation(self, scope, from_tier, to_tier, moved, identifiers).await
    }
}
