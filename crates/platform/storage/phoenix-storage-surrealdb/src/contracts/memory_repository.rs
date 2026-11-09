//! Owner-scoped memory lifecycle, knowledge tiers, retrieval, and review contract.

use crate::*;
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use std::sync::Arc;

// Optional operations fail visibly until an actual backend implements them.
// The macro emits the whole trait before async-trait transforms its methods.
macro_rules! memory_contract {
    ($($name:ident ($($arguments:tt)*) -> $output:ty;)*) => {
        #[async_trait]
        #[allow(unused_variables)]
        pub trait MemoryRepository: Send + Sync {
            fn scoped_to(&self, owner_id: &str) -> Arc<dyn MemoryRepository>;
            async fn insert_memory_record(&self, row: &MemoryRow, index_body: &str) -> Result<()>;
            async fn list_memory_records(&self, filter: &MemoryRecordFilter, limit: usize) -> Result<Vec<MemoryRow>>;
            async fn update_memory_record(&self, id: &str, patch: &MemoryRecordPatch) -> Result<bool>;
            async fn delete_memory_record(&self, id: &str) -> Result<bool>;
            async fn get_memory(&self, id: &str) -> Result<Option<MemoryRow>>;
            $(async fn $name($($arguments)*) -> Result<$output> {
                Err(PhoenixError::Unavailable(format!(
                    "memory repository operation {} is not implemented by this backend", stringify!($name)
                )))
            })*

            /// The canonical agent-memory substrate sharing this repository's
            /// engine, when the backend has one. `None` on backends that do not
            /// own a SurrealDB engine (the SQLite compat store and test doubles),
            /// so callers can degrade visibly instead of opening a second store.
            fn memory_substrate(&self) -> Option<crate::memory_substrate::MemorySubstrate> { None }
            /// The authenticated owner bound to this repository, when the
            /// backend tracks one (`Some("local")` or the caller's principal).
            fn repository_owner_id(&self) -> Option<&str> { None }
            /// Write one typed record through the canonical substrate while
            /// deriving its owner from this repository's authenticated scope.
            async fn remember_substrate_record(
                &self, request: &crate::memory_substrate::RememberRequest,
            ) -> Result<String> {
                Err(PhoenixError::Unavailable(
                    "this memory repository does not provide the canonical substrate writer".into(),
                ))
            }
            async fn insert_canonical_memory_row(&self, row: &MemoryRow) -> Result<()> {
                self.insert_memory_record(row, "").await
            }
            /// Soft-forget one record in the canonical substrate (`state =
            /// 'forgotten'`, `valid_until = time::now()`) under this
            /// repository's bound owner. Returns `Ok(None)` when the backend
            /// does not host a canonical substrate.
            async fn forget_substrate_record(&self, record_id: &str) -> Result<Option<bool>> {
                Ok(None)
            }
            /// Record a recall trace edge (`session -> recalled -> memory_item`)
            /// under this repository's bound owner.
            async fn trace_substrate_recall(
                &self,
                record_id: &str,
                session: Option<&str>,
                query: &str,
                rank: usize,
            ) -> Result<bool> {
                Ok(false)
            }
            /// Replace the current thread's rolling context using the owner
            /// bound to this repository.
            async fn replace_working_context_record(
                &self,
                thread_id: &str,
                request: &crate::memory_substrate::RememberRequest,
            ) -> Result<String> {
                Err(PhoenixError::Unavailable(
                    "this memory repository does not provide the canonical working-memory writer".into(),
                ))
            }
            /// Run native substrate recall through the repository's owner
            /// boundary. Request owner fields are not authorization inputs.
            async fn recall_substrate_records(
                &self, query: &crate::memory_substrate::RecallQuery,
            ) -> Result<Option<Vec<crate::memory_substrate::RecallHit>>> {
                Ok(None)
            }
            async fn get_substrate_record(
                &self, record_id: &str,
            ) -> Result<Option<crate::memory_substrate::MemoryRecord>> { Ok(None) }
            async fn list_substrate_records(
                &self, workspace: Option<&str>, state: Option<&str>, limit: usize,
            ) -> Result<Option<Vec<crate::memory_substrate::MemoryRecord>>> { Ok(None) }
            fn has_native_memory_recall(&self) -> bool { false }
            async fn native_memory_recall(
                &self, query: &str, scope: Option<&str>, embedding: Option<&[f32]>, candidate_limit: usize,
            ) -> Result<Option<Vec<NativeMemoryHit>>> { Ok(None) }
            async fn cognitive_overview(&self, scope: &str) -> Result<Vec<(String, usize)>> {
                Ok(vec![
                    ("episodic".into(), self.list_episodic(scope, 1000).await?.len()),
                    ("semantic".into(), self.list_semantic(scope, 1000).await?.len()),
                    ("procedural".into(), self.list_procedural(scope).await?.len()),
                    ("working".into(), self.list_working(scope).await?.len()),
                    ("prospective".into(), self.list_prospective(scope).await?.len()),
                ])
            }
        }
    };
}

memory_contract! {
    count_memory_records_by_kind(&self, scope: &str) -> Vec<(String, usize)>;
    count_memory_records(&self, kind: &str, scope: &str) -> usize;
    oldest_memory_records(&self, kind: &str, scope: &str, limit: usize) -> Vec<MemoryRow>;
    reinforce_memory_record(&self, id: &str) -> bool;
    record_procedure_outcome(&self, id: &str, success: bool) -> bool;
    supersede_memory_record(&self, id: &str, superseded_by: &str) -> bool;
    touch_memory_record(&self, id: &str) -> ();
    set_memory_record_embedding(&self, id: &str, embedding: &[f32], model: &str) -> ();
    search_memory_fts(&self, expression: &str, scope: Option<&str>, limit: usize) -> Vec<LexicalHit>;
    update_memory_fts(&self, record_id: &str, body: &str) -> ();
    delete_memory_fts(&self, record_id: &str) -> bool;
    rebuild_memory_fts(&self) -> usize;
    reindex_memory_record(&self, record_id: &str) -> bool;
    list_memory_vectors(&self, scope: Option<&str>, kinds: &[String], limit: usize) -> Vec<VectorCandidate>;
    insert_memory_relation(&self, row: &MemoryRelationRow) -> ();
    list_memory_relations(&self, from_id: &str) -> Vec<MemoryRelationRow>;
    list_memory_relations_at(&self, from_id: &str, valid_at: Option<&str>) -> Vec<MemoryRelationRow>;
    upsert_memory_preference(&self, row: &MemoryPreferenceRow) -> ();
    list_memory_preferences(&self, scope: &str, subject: Option<&str>) -> Vec<MemoryPreferenceRow>;
    delete_memory_preference(&self, id: &str) -> bool;
    insert_memory_summary(&self, row: &MemorySummaryRow) -> ();
    list_memory_summaries(&self, scope: &str, thread_id: Option<&str>, limit: usize) -> Vec<MemorySummaryRow>;
    insert_memory_conflict(&self, row: &MemoryConflictRow) -> ();
    list_memory_conflicts(&self, scope: &str, status: Option<&str>, limit: usize) -> Vec<MemoryConflictRow>;
    resolve_memory_conflict(&self, id: &str, status: &str, resolution: &str) -> bool;
    expire_memory_records(&self) -> usize;
    get_memory_record_by_key(&self, scope: &str, key: &str) -> Option<MemoryRow>;
    memory_health(&self, scope: &str) -> MemoryHealthCounters;
    memory_age_profile(&self, scope: &str) -> Vec<MemoryAge>;
    memory_capture_profile(&self, scope: &str, limit: usize) -> Vec<MemoryCapture>;
    insert_consolidation_proposal(&self, row: &ConsolidationProposalRow) -> ();
    get_consolidation_proposal(&self, id: &str) -> Option<ConsolidationProposalRow>;
    list_consolidation_proposals(&self, scope: &str, status: Option<&str>, limit: usize) -> Vec<ConsolidationProposalRow>;
    resolve_consolidation_proposal(&self, id: &str, status: &str, note: Option<&str>) -> bool;
    insert_belief(&self, row: &BeliefRow) -> ();
    get_belief(&self, id: &str) -> Option<BeliefRow>;
    list_beliefs(&self, scope: &str, subject: Option<&str>, limit: usize) -> Vec<BeliefRow>;
    list_all_beliefs(&self, limit: usize) -> Vec<BeliefRow>;
    revise_belief(&self, id: &str, confidence: f64, status: &str, evidence: &[String], contra_evidence: &[String], reason: Option<&str>) -> bool;
    insert_experience(&self, row: &ExperienceRow) -> ();
    list_experiences(&self, scope: &str, limit: usize) -> Vec<ExperienceRow>;
    list_all_experiences(&self, limit: usize) -> Vec<ExperienceRow>;
    record_experience_outcome(&self, id: &str, success: bool, evidence: Option<&str>) -> bool;
    retire_weak_experiences(&self, scope: &str) -> usize;
    list_procedural(&self, scope: &str) -> Vec<ProceduralRow>;
    list_episodic(&self, scope: &str, limit: usize) -> Vec<EpisodicRow>;
    insert_episodic(&self, row: &EpisodicRow) -> ();
    delete_episodic(&self, id: &str) -> bool;
    insert_semantic(&self, row: &SemanticRow) -> ();
    list_semantic(&self, scope: &str, limit: usize) -> Vec<SemanticRow>;
    update_semantic(&self, id: &str, state: &str, confidence: Option<f64>) -> bool;
    update_semantic_states(&self, scope: &str, updates: &[(String, String, String, Option<String>)], conflicts: &[SemanticConflictRow]) -> ();
    list_semantic_conflicts(&self, scope: &str, limit: usize) -> Vec<SemanticConflictRow>;
    delete_semantic(&self, id: &str) -> bool;
    insert_procedural(&self, row: &ProceduralRow) -> ();
    delete_procedural(&self, id: &str) -> bool;
    set_working(&self, id: &str, scope: &str, task_id: &str, key: &str, value: &str, expires_at: Option<&str>) -> ();
    list_working(&self, scope: &str) -> Vec<WorkingRow>;
    clear_working(&self, scope: &str) -> usize;
    delete_working(&self, scope: &str, id: &str) -> bool;
    insert_prospective(&self, row: &ProspectiveRow) -> ();
    list_prospective(&self, scope: &str) -> Vec<ProspectiveRow>;
    resolve_prospective(&self, id: &str, state: &str) -> bool;
    failure_counts(&self) -> Vec<(String, usize)>;
    insert_pending_memory_proposal(&self, row: &PendingMemoryProposalRow) -> ();
    list_pending_memory_proposals(&self) -> Vec<PendingMemoryProposalRow>;
    get_pending_memory_proposal(&self, id: &str) -> Option<PendingMemoryProposalRow>;
    reject_pending_memory_proposal(&self, id: &str) -> bool;
    search_memory(&self, query: &str, scope: Option<&str>, limit: usize) -> Vec<MemoryRow>;
    search_memory_terms(&self, terms: &[String], scope: Option<&str>, limit: usize) -> Vec<MemoryRow>;
    prune_expired_memories(&self) -> usize;
    prune_duplicate_memories(&self) -> usize;
    journal_recall(&self, scope: &str, query: &str, tiers: &[String], hits: &[String]) -> ();
    journal_consolidation(&self, scope: &str, from_tier: &str, to_tier: &str, moved: usize, identifiers: &[String]) -> ();
}
