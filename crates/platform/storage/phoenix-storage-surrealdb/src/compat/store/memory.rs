// Fragment of the compat Store facade (split from store.rs; public API unchanged).
// `super::*` re-exposes the parent's items: Store, parse_key, unavailable,
// and the core_records/memory_types re-exports that the original file relied on.
use super::*;
use crate::*;
use phoenix_core::PhoenixError;

    #[allow(unused_variables)]
    pub async fn record_affective(
        &self,
        scope: &str,
        mood: &str,
        intensity: f64,
        reason: Option<&str>,
        source_kind: Option<&str>,
    ) -> phoenix_core::Result<crate::affective::AffectiveRow> {
        unavailable("record_affective")
    }

    #[allow(unused_variables)]
    pub async fn list_affective(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::affective::AffectiveRow>> {
        unavailable("list_affective")
    }

    #[allow(unused_variables)]
    pub async fn mean_mood(&self, scope: &str) -> phoenix_core::Result<(f64, usize)> {
        unavailable("mean_mood")
    }

    #[allow(unused_variables)]
    pub async fn insert_scenario(
        &self,
        scope: &str,
        situation: &str,
        response: &str,
        outcome: Option<&str>,
    ) -> phoenix_core::Result<crate::affective::ScenarioRow> {
        unavailable("insert_scenario")
    }

    #[allow(unused_variables)]
    pub async fn recall_scenarios(
        &self,
        scope: &str,
        text: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::affective::ScenarioRow>> {
        unavailable("recall_scenarios")
    }

    #[allow(unused_variables)]
    pub async fn list_scenarios(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::affective::ScenarioRow>> {
        unavailable("list_scenarios")
    }

    #[allow(unused_variables)]
    pub async fn replace_memory_chunks(
        &self,
        memory_id: &str,
        content: &str,
        size: usize,
        overlap: usize,
    ) -> phoenix_core::Result<usize> {
        unavailable("replace_memory_chunks")
    }

    #[allow(unused_variables)]
    pub async fn search_memory_chunks(
        &self,
        query: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<(String, f64)>> {
        unavailable("search_memory_chunks")
    }

    #[allow(unused_variables)]
    pub async fn memory_chunk_count(&self) -> phoenix_core::Result<usize> {
        unavailable("memory_chunk_count")
    }

    #[allow(unused_variables)]
    pub async fn append_daily_log(
        &self,
        directory: &std::path::Path,
        day: &str,
        entry: &str,
    ) -> phoenix_core::Result<()> {
        unavailable("append_daily_log")
    }

    #[allow(unused_variables)]
    pub async fn list_daily_logs(&self) -> phoenix_core::Result<Vec<(String, String, i64)>> {
        unavailable("list_daily_logs")
    }

    #[allow(unused_variables)]
    pub async fn insert_episodic(
        &self,
        row: &crate::cognitive::EpisodicRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_episodic(row).await
    }

    #[allow(unused_variables)]
    pub async fn list_episodic(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::cognitive::EpisodicRow>> {
        self.repositories.memory.list_episodic(scope, limit).await
    }

    #[allow(unused_variables)]
    pub async fn delete_episodic(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_episodic(id).await
    }

    #[allow(unused_variables)]
    pub async fn insert_semantic(
        &self,
        row: &crate::cognitive::SemanticRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_semantic(row).await
    }

    #[allow(unused_variables)]
    pub async fn list_semantic(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::cognitive::SemanticRow>> {
        self.repositories.memory.list_semantic(scope, limit).await
    }

    #[allow(unused_variables)]
    pub async fn update_semantic(
        &self,
        id: &str,
        state: &str,
        confidence: Option<f64>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .update_semantic(id, state, confidence)
            .await
    }

    #[allow(unused_variables)]
    pub async fn update_semantic_states(
        &self,
        scope: &str,
        updates: &[(String, String, String, Option<String>)],
        conflicts: &[crate::cognitive::SemanticConflictRow],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .update_semantic_states(scope, updates, conflicts)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_semantic_conflicts(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::cognitive::SemanticConflictRow>> {
        self.repositories
            .memory
            .list_semantic_conflicts(scope, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn delete_semantic(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_semantic(id).await
    }

    #[allow(unused_variables)]
    pub async fn insert_procedural(
        &self,
        row: &crate::cognitive::ProceduralRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_procedural(row).await
    }

    #[allow(unused_variables)]
    pub async fn list_procedural(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Vec<crate::cognitive::ProceduralRow>> {
        self.repositories.memory.list_procedural(scope).await
    }

    #[allow(unused_variables)]
    pub async fn delete_procedural(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_procedural(id).await
    }

    #[allow(unused_variables)]
    pub async fn set_working(
        &self,
        id: &str,
        scope: &str,
        task_id: &str,
        key: &str,
        value: &str,
        expires_at: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .set_working(id, scope, task_id, key, value, expires_at)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_working(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Vec<crate::cognitive::WorkingRow>> {
        self.repositories.memory.list_working(scope).await
    }

    #[allow(unused_variables)]
    pub async fn clear_working(&self, scope: &str) -> phoenix_core::Result<usize> {
        self.repositories.memory.clear_working(scope).await
    }

    #[allow(unused_variables)]
    pub async fn delete_working(&self, scope: &str, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_working(scope, id).await
    }

    #[allow(unused_variables)]
    pub async fn insert_prospective(
        &self,
        row: &crate::cognitive::ProspectiveRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_prospective(row).await
    }

    #[allow(unused_variables)]
    pub async fn list_prospective(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Vec<crate::cognitive::ProspectiveRow>> {
        self.repositories.memory.list_prospective(scope).await
    }

    #[allow(unused_variables)]
    pub async fn resolve_prospective(&self, id: &str, state: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .resolve_prospective(id, state)
            .await
    }

    #[allow(unused_variables)]
    pub async fn consolidate(
        &self,
        scope: &str,
        threshold: f64,
    ) -> phoenix_core::Result<(usize, Vec<String>)> {
        unavailable("consolidate")
    }

    #[allow(unused_variables)]
    pub async fn journal_consolidation(
        &self,
        scope: &str,
        from_tier: &str,
        to_tier: &str,
        moved: usize,
        identifiers: &[String],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .journal_consolidation(scope, from_tier, to_tier, moved, identifiers)
            .await
    }

    #[allow(unused_variables)]
    pub async fn journal_recall(
        &self,
        scope: &str,
        query: &str,
        tiers: &[String],
        hits: &[String],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .journal_recall(scope, query, tiers, hits)
            .await
    }

    #[allow(unused_variables)]
    pub async fn cognitive_overview(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Vec<(String, usize)>> {
        self.repositories.memory.cognitive_overview(scope).await
    }

    #[allow(unused_variables)]
    pub async fn prune_context_windows(
        &self,
        thread_id: &str,
        keep: usize,
    ) -> phoenix_core::Result<usize> {
        self.repositories
            .context_windows
            .prune_context_windows(thread_id, keep)
            .await
    }

    #[allow(unused_variables)]
    pub async fn record_memory_utility(
        &self,
        memory_id: &str,
        helpful: bool,
    ) -> phoenix_core::Result<crate::engines::MemoryUtility> {
        unavailable("record_memory_utility")
    }

    #[allow(unused_variables)]
    pub async fn list_memory_utility(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::engines::MemoryUtility>> {
        unavailable("list_memory_utility")
    }

    #[allow(unused_variables)]
    pub async fn record_procedure_verdict(
        &self,
        id: &str,
        success: bool,
    ) -> phoenix_core::Result<bool> {
        unavailable("record_procedure_verdict")
    }

    #[allow(unused_variables)]
    pub async fn recall_procedures(
        &self,
        scope: &str,
        task: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::cognitive::ProceduralRow>> {
        unavailable("recall_procedures")
    }

    #[allow(unused_variables)]
    pub async fn capture_reminder(
        &self,
        scope: &str,
        intent: &str,
        due_at: Option<&str>,
        source_id: &str,
    ) -> phoenix_core::Result<(crate::cognitive::ProspectiveRow, bool)> {
        unavailable("capture_reminder")
    }

    #[allow(unused_variables)]
    pub async fn record_extraction_health(
        &self,
        scope: &str,
        status: &str,
        source: Option<&str>,
        model: Option<&str>,
        captured: bool,
    ) -> phoenix_core::Result<crate::engines::ExtractionHealth> {
        unavailable("record_extraction_health")
    }

    #[allow(unused_variables)]
    pub async fn get_extraction_health(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Option<crate::engines::ExtractionHealth>> {
        unavailable("get_extraction_health")
    }

    #[allow(unused_variables)]
    pub async fn insert_belief(
        &self,
        row: &crate::epistemic::BeliefRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_belief(row).await
    }

    #[allow(unused_variables)]
    pub async fn get_belief(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::epistemic::BeliefRow>> {
        self.repositories.memory.get_belief(id).await
    }

    #[allow(unused_variables)]
    pub async fn list_beliefs(
        &self,
        scope: &str,
        subject: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::epistemic::BeliefRow>> {
        self.repositories
            .memory
            .list_beliefs(scope, subject, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn revise_belief(
        &self,
        id: &str,
        confidence: f64,
        status: &str,
        evidence: &[String],
        contra_evidence: &[String],
        reason: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .revise_belief(id, confidence, status, evidence, contra_evidence, reason)
            .await
    }

    #[allow(unused_variables)]
    pub async fn insert_experience(
        &self,
        row: &crate::epistemic::ExperienceRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_experience(row).await
    }

    #[allow(unused_variables)]
    pub async fn list_experiences(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::epistemic::ExperienceRow>> {
        self.repositories
            .memory
            .list_experiences(scope, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn record_experience_outcome(
        &self,
        id: &str,
        success: bool,
        evidence: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .record_experience_outcome(id, success, evidence)
            .await
    }

    #[allow(unused_variables)]
    pub async fn retire_weak_experiences(&self, scope: &str) -> phoenix_core::Result<usize> {
        self.repositories
            .memory
            .retire_weak_experiences(scope)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_all_experiences(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::epistemic::ExperienceRow>> {
        self.repositories.memory.list_all_experiences(limit).await
    }

    #[allow(unused_variables)]
    pub async fn list_all_beliefs(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::epistemic::BeliefRow>> {
        self.repositories.memory.list_all_beliefs(limit).await
    }

    #[allow(unused_variables)]
    pub async fn store_belief(
        &self,
        belief: &crate::feedback::StoredBelief,
    ) -> phoenix_core::Result<()> {
        self.repositories.learning.store_belief(belief).await
    }

    #[allow(unused_variables)]
    pub async fn list_stored_beliefs(
        &self,
        confidence: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::feedback::StoredBelief>> {
        self.repositories
            .learning
            .list_stored_beliefs(confidence, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn touch_belief(&self, key: &str) -> phoenix_core::Result<bool> {
        self.repositories.learning.touch_belief(key).await
    }

    #[allow(unused_variables)]
    pub async fn clear_beliefs(&self) -> phoenix_core::Result<usize> {
        unavailable("clear_beliefs")
    }

    #[allow(unused_variables)]
    pub async fn insert_memory_record(
        &self,
        row: &crate::store::MemoryRow,
        index_body: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .insert_memory_record(row, index_body)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_memory_records(
        &self,
        filter: &crate::memory_records::MemoryRecordFilter,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::MemoryRow>> {
        self.repositories
            .memory
            .list_memory_records(filter, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn count_memory_records(
        &self,
        kind: &str,
        scope: &str,
    ) -> phoenix_core::Result<usize> {
        self.repositories
            .memory
            .count_memory_records(kind, scope)
            .await
    }

    #[allow(unused_variables)]
    pub async fn count_memory_records_by_kind(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Vec<(String, usize)>> {
        self.repositories
            .memory
            .count_memory_records_by_kind(scope)
            .await
    }

    #[allow(unused_variables)]
    pub async fn update_memory_record(
        &self,
        id: &str,
        patch: &crate::memory_records::MemoryRecordPatch,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .update_memory_record(id, patch)
            .await
    }

    #[allow(unused_variables)]
    pub async fn reinforce_memory_record(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.reinforce_memory_record(id).await
    }

    #[allow(unused_variables)]
    pub async fn record_procedure_outcome(
        &self,
        id: &str,
        success: bool,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .record_procedure_outcome(id, success)
            .await
    }

    #[allow(unused_variables)]
    pub async fn supersede_memory_record(
        &self,
        id: &str,
        superseded_by: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .supersede_memory_record(id, superseded_by)
            .await
    }

    #[allow(unused_variables)]
    pub async fn touch_memory_record(&self, id: &str) -> phoenix_core::Result<()> {
        self.repositories.memory.touch_memory_record(id).await
    }

    #[allow(unused_variables)]
    pub async fn set_memory_record_embedding(
        &self,
        id: &str,
        embedding: &[f32],
        model: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .set_memory_record_embedding(id, embedding, model)
            .await
    }

    #[allow(unused_variables)]
    pub async fn delete_memory_record(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_memory_record(id).await
    }

    #[allow(unused_variables)]
    pub async fn search_memory_fts(
        &self,
        match_expression: &str,
        scope: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::memory_records::LexicalHit>> {
        self.repositories
            .memory
            .search_memory_fts(match_expression, scope, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn update_memory_fts(&self, record_id: &str, body: &str) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .update_memory_fts(record_id, body)
            .await
    }

    #[allow(unused_variables)]
    pub async fn delete_memory_fts(&self, record_id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_memory_fts(record_id).await
    }

    #[allow(unused_variables)]
    pub async fn reindex_memory_record(&self, record_id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .reindex_memory_record(record_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn rebuild_memory_fts(&self) -> phoenix_core::Result<usize> {
        self.repositories.memory.rebuild_memory_fts().await
    }

    #[allow(unused_variables)]
    pub async fn list_memory_vectors(
        &self,
        scope: Option<&str>,
        kinds: &[String],
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::memory_records::VectorCandidate>> {
        self.repositories
            .memory
            .list_memory_vectors(scope, kinds, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn insert_memory_relation(
        &self,
        row: &crate::memory_records::MemoryRelationRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_memory_relation(row).await
    }

    #[allow(unused_variables)]
    pub async fn list_memory_relations(
        &self,
        from_id: &str,
    ) -> phoenix_core::Result<Vec<crate::memory_records::MemoryRelationRow>> {
        self.repositories
            .memory
            .list_memory_relations(from_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_memory_relations_at(
        &self,
        from_id: &str,
        valid_at: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::memory_records::MemoryRelationRow>> {
        self.repositories
            .memory
            .list_memory_relations_at(from_id, valid_at)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_incoming_memory_relations(
        &self,
        to_id: &str,
    ) -> phoenix_core::Result<Vec<crate::memory_records::MemoryRelationRow>> {
        unavailable("list_incoming_memory_relations")
    }

    #[allow(unused_variables)]
    pub async fn upsert_memory_preference(
        &self,
        row: &crate::memory_records::MemoryPreferenceRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.upsert_memory_preference(row).await
    }

    #[allow(unused_variables)]
    pub async fn list_memory_preferences(
        &self,
        scope: &str,
        subject: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::memory_records::MemoryPreferenceRow>> {
        self.repositories
            .memory
            .list_memory_preferences(scope, subject)
            .await
    }

    #[allow(unused_variables)]
    pub async fn delete_memory_preference(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_memory_preference(id).await
    }

    #[allow(unused_variables)]
    pub async fn insert_memory_summary(
        &self,
        row: &crate::memory_records::MemorySummaryRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_memory_summary(row).await
    }

    #[allow(unused_variables)]
    pub async fn list_memory_summaries(
        &self,
        scope: &str,
        thread_id: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::memory_records::MemorySummaryRow>> {
        self.repositories
            .memory
            .list_memory_summaries(scope, thread_id, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn insert_memory_conflict(
        &self,
        row: &crate::memory_records::MemoryConflictRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_memory_conflict(row).await
    }

    #[allow(unused_variables)]
    pub async fn list_memory_conflicts(
        &self,
        scope: &str,
        status: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::memory_records::MemoryConflictRow>> {
        self.repositories
            .memory
            .list_memory_conflicts(scope, status, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn resolve_memory_conflict(
        &self,
        id: &str,
        status: &str,
        resolution: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .resolve_memory_conflict(id, status, resolution)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_memory_lifecycle(
        &self,
    ) -> phoenix_core::Result<Vec<crate::memory_records::MemoryLifecycleRow>> {
        unavailable("list_memory_lifecycle")
    }

    #[allow(unused_variables)]
    pub async fn upsert_memory_lifecycle(
        &self,
        row: &crate::memory_records::MemoryLifecycleRow,
    ) -> phoenix_core::Result<()> {
        unavailable("upsert_memory_lifecycle")
    }

    #[allow(unused_variables)]
    pub async fn expire_memory_records(&self) -> phoenix_core::Result<usize> {
        self.repositories.memory.expire_memory_records().await
    }

    #[allow(unused_variables)]
    pub async fn oldest_memory_records(
        &self,
        kind: &str,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::MemoryRow>> {
        self.repositories
            .memory
            .oldest_memory_records(kind, scope, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn get_memory_record_by_key(
        &self,
        scope: &str,
        key: &str,
    ) -> phoenix_core::Result<Option<crate::store::MemoryRow>> {
        self.repositories
            .memory
            .get_memory_record_by_key(scope, key)
            .await
    }

    #[allow(unused_variables)]
    pub async fn memory_health(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<crate::memory_records::MemoryHealthCounters> {
        self.repositories.memory.memory_health(scope).await
    }

    #[allow(unused_variables)]
    pub async fn memory_age_profile(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Vec<crate::memory_records::MemoryAge>> {
        self.repositories.memory.memory_age_profile(scope).await
    }

    #[allow(unused_variables)]
    pub async fn memory_capture_profile(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::memory_records::MemoryCapture>> {
        self.repositories
            .memory
            .memory_capture_profile(scope, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn insert_consolidation_proposal(
        &self,
        row: &crate::memory_records::ConsolidationProposalRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .insert_consolidation_proposal(row)
            .await
    }

    #[allow(unused_variables)]
    pub async fn get_consolidation_proposal(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::memory_records::ConsolidationProposalRow>> {
        self.repositories
            .memory
            .get_consolidation_proposal(id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_consolidation_proposals(
        &self,
        scope: &str,
        status: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::memory_records::ConsolidationProposalRow>> {
        self.repositories
            .memory
            .list_consolidation_proposals(scope, status, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn resolve_consolidation_proposal(
        &self,
        id: &str,
        status: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .resolve_consolidation_proposal(id, status, note)
            .await
    }

    #[allow(unused_variables)]
    pub async fn search_memory_fts_ranked(
        &self,
        query: &str,
        scope: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::MemoryRow>> {
        unavailable("search_memory_fts_ranked")
    }

    #[allow(unused_variables)]
    pub async fn upsert_memory_vector(
        &self,
        memory_id: &str,
        dim: usize,
        vector: &[f32],
        model: Option<&str>,
    ) -> phoenix_core::Result<()> {
        unavailable("upsert_memory_vector")
    }

    #[allow(unused_variables)]
    pub async fn memory_vectors(
        &self,
        scope: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<(crate::store::MemoryRow, Vec<f32>, Option<String>)>> {
        unavailable("memory_vectors")
    }

    #[allow(unused_variables)]
    pub async fn delete_memory_vector(&self, memory_id: &str) -> phoenix_core::Result<bool> {
        unavailable("delete_memory_vector")
    }

    #[allow(unused_variables)]
    pub async fn rebuild_memory_search(&self) -> phoenix_core::Result<usize> {
        unavailable("rebuild_memory_search")
    }

    #[allow(unused_variables)]
    pub async fn insert_pending_memory_proposal(
        &self,
        proposal: &crate::store::PendingMemoryProposalRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .insert_pending_memory_proposal(proposal)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_pending_memory_proposals(
        &self,
    ) -> phoenix_core::Result<Vec<crate::store::PendingMemoryProposalRow>> {
        self.repositories
            .memory
            .list_pending_memory_proposals()
            .await
    }

    #[allow(unused_variables)]
    pub async fn get_pending_memory_proposal(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::store::PendingMemoryProposalRow>> {
        self.repositories
            .memory
            .get_pending_memory_proposal(id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn reject_pending_memory_proposal(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .reject_pending_memory_proposal(id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn approve_pending_memory_proposal(
        &self,
        id: &str,
        item: &crate::store::MemoryRow,
    ) -> phoenix_core::Result<bool> {
        unavailable("approve_pending_memory_proposal")
    }

    #[allow(unused_variables)]
    pub async fn insert_memory(&self, item: &crate::store::MemoryRow) -> phoenix_core::Result<()> {
        unavailable("insert_memory")
    }

    #[allow(unused_variables)]
    pub async fn search_memory(
        &self,
        query: &str,
        scope: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::MemoryRow>> {
        self.repositories
            .memory
            .search_memory(query, scope, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn get_memory(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::store::MemoryRow>> {
        self.repositories.memory.get_memory(id).await
    }

    #[allow(unused_variables)]
    pub async fn search_memory_terms(
        &self,
        terms: &[String],
        scope: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::store::MemoryRow>> {
        self.repositories
            .memory
            .search_memory_terms(terms, scope, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn delete_memory(&self, id: &str) -> phoenix_core::Result<()> {
        unavailable("delete_memory")
    }

    #[allow(unused_variables)]
    pub async fn prune_expired_memories(&self) -> phoenix_core::Result<usize> {
        self.repositories.memory.prune_expired_memories().await
    }

    #[allow(unused_variables)]
    pub async fn prune_duplicate_memories(&self) -> phoenix_core::Result<usize> {
        self.repositories.memory.prune_duplicate_memories().await
    }

#[async_trait::async_trait]
impl crate::MemoryRepository for Store {
    fn memory_substrate(&self) -> Option<crate::memory_substrate::MemorySubstrate> {
        self.repositories.memory.memory_substrate()
    }

    fn repository_owner_id(&self) -> Option<&str> {
        self.repositories.memory.repository_owner_id()
    }

    async fn remember_substrate_record(
        &self,
        request: &crate::memory_substrate::RememberRequest,
    ) -> phoenix_core::Result<String> {
        self.repositories
            .memory
            .remember_substrate_record(request)
            .await
    }

    async fn forget_substrate_record(&self, record_id: &str) -> phoenix_core::Result<Option<bool>> {
        self.repositories
            .memory
            .forget_substrate_record(record_id)
            .await
    }

    async fn trace_substrate_recall(
        &self,
        record_id: &str,
        session: Option<&str>,
        query: &str,
        rank: usize,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .trace_substrate_recall(record_id, session, query, rank)
            .await
    }

    async fn replace_working_context_record(
        &self,
        thread_id: &str,
        request: &crate::memory_substrate::RememberRequest,
    ) -> phoenix_core::Result<String> {
        self.repositories
            .memory
            .replace_working_context_record(thread_id, request)
            .await
    }

    async fn recall_substrate_records(
        &self,
        query: &crate::memory_substrate::RecallQuery,
    ) -> phoenix_core::Result<Option<Vec<crate::memory_substrate::RecallHit>>> {
        self.repositories
            .memory
            .recall_substrate_records(query)
            .await
    }

    async fn get_substrate_record(
        &self,
        record_id: &str,
    ) -> phoenix_core::Result<Option<crate::memory_substrate::MemoryRecord>> {
        self.repositories
            .memory
            .get_substrate_record(record_id)
            .await
    }

    async fn list_substrate_records(
        &self,
        workspace: Option<&str>,
        state: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Option<Vec<crate::memory_substrate::MemoryRecord>>> {
        self.repositories
            .memory
            .list_substrate_records(workspace, state, limit)
            .await
    }

    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn MemoryRepository> {
        self.repositories.memory.scoped_to(owner_id)
    }
    async fn insert_memory_record(
        &self,
        row: &crate::MemoryRow,
        index_body: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .insert_memory_record(row, index_body)
            .await
    }
    async fn insert_canonical_memory_row(
        &self,
        row: &crate::MemoryRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .insert_canonical_memory_row(row)
            .await
    }
    async fn list_memory_records(
        &self,
        filter: &crate::MemoryRecordFilter,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MemoryRow>> {
        self.repositories
            .memory
            .list_memory_records(filter, limit)
            .await
    }
    async fn count_memory_records_by_kind(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Vec<(String, usize)>> {
        self.repositories
            .memory
            .count_memory_records_by_kind(scope)
            .await
    }
    async fn count_memory_records(&self, kind: &str, scope: &str) -> phoenix_core::Result<usize> {
        self.repositories
            .memory
            .count_memory_records(kind, scope)
            .await
    }
    async fn oldest_memory_records(
        &self,
        kind: &str,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MemoryRow>> {
        self.repositories
            .memory
            .oldest_memory_records(kind, scope, limit)
            .await
    }
    async fn update_memory_record(
        &self,
        id: &str,
        patch: &crate::MemoryRecordPatch,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .update_memory_record(id, patch)
            .await
    }
    async fn reinforce_memory_record(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.reinforce_memory_record(id).await
    }
    async fn record_procedure_outcome(
        &self,
        id: &str,
        success: bool,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .record_procedure_outcome(id, success)
            .await
    }
    async fn supersede_memory_record(
        &self,
        id: &str,
        superseded_by: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .supersede_memory_record(id, superseded_by)
            .await
    }
    async fn touch_memory_record(&self, id: &str) -> phoenix_core::Result<()> {
        self.repositories.memory.touch_memory_record(id).await
    }
    async fn set_memory_record_embedding(
        &self,
        id: &str,
        embedding: &[f32],
        model: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .set_memory_record_embedding(id, embedding, model)
            .await
    }
    async fn delete_memory_record(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_memory_record(id).await
    }
    async fn search_memory_fts(
        &self,
        match_expression: &str,
        scope: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::LexicalHit>> {
        self.repositories
            .memory
            .search_memory_fts(match_expression, scope, limit)
            .await
    }
    async fn update_memory_fts(&self, record_id: &str, body: &str) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .update_memory_fts(record_id, body)
            .await
    }
    async fn delete_memory_fts(&self, record_id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_memory_fts(record_id).await
    }
    async fn rebuild_memory_fts(&self) -> phoenix_core::Result<usize> {
        self.repositories.memory.rebuild_memory_fts().await
    }
    async fn reindex_memory_record(&self, record_id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .reindex_memory_record(record_id)
            .await
    }
    async fn list_memory_vectors(
        &self,
        scope: Option<&str>,
        kinds: &[String],
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::VectorCandidate>> {
        self.repositories
            .memory
            .list_memory_vectors(scope, kinds, limit)
            .await
    }
    async fn insert_memory_relation(
        &self,
        row: &crate::MemoryRelationRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_memory_relation(row).await
    }
    async fn list_memory_relations(
        &self,
        from_id: &str,
    ) -> phoenix_core::Result<Vec<crate::MemoryRelationRow>> {
        self.repositories
            .memory
            .list_memory_relations(from_id)
            .await
    }
    async fn list_memory_relations_at(
        &self,
        from_id: &str,
        valid_at: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::MemoryRelationRow>> {
        self.repositories
            .memory
            .list_memory_relations_at(from_id, valid_at)
            .await
    }
    async fn upsert_memory_preference(
        &self,
        row: &crate::MemoryPreferenceRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.upsert_memory_preference(row).await
    }
    async fn list_memory_preferences(
        &self,
        scope: &str,
        subject: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::MemoryPreferenceRow>> {
        self.repositories
            .memory
            .list_memory_preferences(scope, subject)
            .await
    }
    async fn delete_memory_preference(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_memory_preference(id).await
    }
    async fn insert_memory_summary(
        &self,
        row: &crate::MemorySummaryRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_memory_summary(row).await
    }
    async fn list_memory_summaries(
        &self,
        scope: &str,
        thread_id: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MemorySummaryRow>> {
        self.repositories
            .memory
            .list_memory_summaries(scope, thread_id, limit)
            .await
    }
    async fn insert_memory_conflict(
        &self,
        row: &crate::MemoryConflictRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_memory_conflict(row).await
    }
    async fn list_memory_conflicts(
        &self,
        scope: &str,
        status: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MemoryConflictRow>> {
        self.repositories
            .memory
            .list_memory_conflicts(scope, status, limit)
            .await
    }
    async fn resolve_memory_conflict(
        &self,
        id: &str,
        status: &str,
        resolution: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .resolve_memory_conflict(id, status, resolution)
            .await
    }
    async fn expire_memory_records(&self) -> phoenix_core::Result<usize> {
        self.repositories.memory.expire_memory_records().await
    }
    async fn get_memory_record_by_key(
        &self,
        scope: &str,
        key: &str,
    ) -> phoenix_core::Result<Option<crate::MemoryRow>> {
        self.repositories
            .memory
            .get_memory_record_by_key(scope, key)
            .await
    }
    async fn memory_health(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<crate::MemoryHealthCounters> {
        self.repositories.memory.memory_health(scope).await
    }
    async fn memory_age_profile(&self, scope: &str) -> phoenix_core::Result<Vec<crate::MemoryAge>> {
        self.repositories.memory.memory_age_profile(scope).await
    }
    async fn memory_capture_profile(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MemoryCapture>> {
        self.repositories
            .memory
            .memory_capture_profile(scope, limit)
            .await
    }
    async fn insert_consolidation_proposal(
        &self,
        row: &crate::ConsolidationProposalRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .insert_consolidation_proposal(row)
            .await
    }
    async fn get_consolidation_proposal(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::ConsolidationProposalRow>> {
        self.repositories
            .memory
            .get_consolidation_proposal(id)
            .await
    }
    async fn list_consolidation_proposals(
        &self,
        scope: &str,
        status: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::ConsolidationProposalRow>> {
        self.repositories
            .memory
            .list_consolidation_proposals(scope, status, limit)
            .await
    }
    async fn resolve_consolidation_proposal(
        &self,
        id: &str,
        status: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .resolve_consolidation_proposal(id, status, note)
            .await
    }
    async fn insert_belief(&self, row: &crate::BeliefRow) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_belief(row).await
    }
    async fn get_belief(&self, id: &str) -> phoenix_core::Result<Option<crate::BeliefRow>> {
        self.repositories.memory.get_belief(id).await
    }
    async fn list_beliefs(
        &self,
        scope: &str,
        subject: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::BeliefRow>> {
        self.repositories
            .memory
            .list_beliefs(scope, subject, limit)
            .await
    }
    async fn list_all_beliefs(&self, limit: usize) -> phoenix_core::Result<Vec<crate::BeliefRow>> {
        self.repositories.memory.list_all_beliefs(limit).await
    }
    async fn revise_belief(
        &self,
        id: &str,
        confidence: f64,
        status: &str,
        evidence: &[String],
        contra_evidence: &[String],
        reason: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .revise_belief(id, confidence, status, evidence, contra_evidence, reason)
            .await
    }
    async fn insert_experience(&self, row: &crate::ExperienceRow) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_experience(row).await
    }
    async fn list_experiences(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::ExperienceRow>> {
        self.repositories
            .memory
            .list_experiences(scope, limit)
            .await
    }
    async fn list_all_experiences(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::ExperienceRow>> {
        self.repositories.memory.list_all_experiences(limit).await
    }
    async fn record_experience_outcome(
        &self,
        id: &str,
        success: bool,
        evidence: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .record_experience_outcome(id, success, evidence)
            .await
    }
    async fn retire_weak_experiences(&self, scope: &str) -> phoenix_core::Result<usize> {
        self.repositories
            .memory
            .retire_weak_experiences(scope)
            .await
    }
    async fn list_procedural(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Vec<crate::ProceduralRow>> {
        self.repositories.memory.list_procedural(scope).await
    }
    async fn list_episodic(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::EpisodicRow>> {
        self.repositories.memory.list_episodic(scope, limit).await
    }
    async fn insert_episodic(&self, row: &crate::EpisodicRow) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_episodic(row).await
    }
    async fn delete_episodic(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_episodic(id).await
    }
    async fn insert_semantic(&self, row: &crate::SemanticRow) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_semantic(row).await
    }
    async fn list_semantic(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::SemanticRow>> {
        self.repositories.memory.list_semantic(scope, limit).await
    }
    async fn update_semantic(
        &self,
        id: &str,
        state: &str,
        confidence: Option<f64>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .update_semantic(id, state, confidence)
            .await
    }
    async fn update_semantic_states(
        &self,
        scope: &str,
        updates: &[(String, String, String, Option<String>)],
        conflicts: &[crate::SemanticConflictRow],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .update_semantic_states(scope, updates, conflicts)
            .await
    }
    async fn list_semantic_conflicts(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::SemanticConflictRow>> {
        self.repositories
            .memory
            .list_semantic_conflicts(scope, limit)
            .await
    }
    async fn delete_semantic(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_semantic(id).await
    }
    async fn insert_procedural(&self, row: &crate::ProceduralRow) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_procedural(row).await
    }
    async fn delete_procedural(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_procedural(id).await
    }
    async fn set_working(
        &self,
        id: &str,
        scope: &str,
        task_id: &str,
        key: &str,
        value: &str,
        expires_at: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .set_working(id, scope, task_id, key, value, expires_at)
            .await
    }
    async fn list_working(&self, scope: &str) -> phoenix_core::Result<Vec<crate::WorkingRow>> {
        self.repositories.memory.list_working(scope).await
    }
    async fn clear_working(&self, scope: &str) -> phoenix_core::Result<usize> {
        self.repositories.memory.clear_working(scope).await
    }
    async fn delete_working(&self, scope: &str, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.memory.delete_working(scope, id).await
    }
    async fn insert_prospective(&self, row: &crate::ProspectiveRow) -> phoenix_core::Result<()> {
        self.repositories.memory.insert_prospective(row).await
    }
    async fn list_prospective(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Vec<crate::ProspectiveRow>> {
        self.repositories.memory.list_prospective(scope).await
    }
    async fn resolve_prospective(&self, id: &str, state: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .resolve_prospective(id, state)
            .await
    }
    async fn cognitive_overview(&self, scope: &str) -> phoenix_core::Result<Vec<(String, usize)>> {
        self.repositories.memory.cognitive_overview(scope).await
    }
    async fn failure_counts(&self) -> phoenix_core::Result<Vec<(String, usize)>> {
        self.repositories.memory.failure_counts().await
    }
    async fn insert_pending_memory_proposal(
        &self,
        row: &crate::PendingMemoryProposalRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .insert_pending_memory_proposal(row)
            .await
    }
    async fn list_pending_memory_proposals(
        &self,
    ) -> phoenix_core::Result<Vec<crate::PendingMemoryProposalRow>> {
        self.repositories
            .memory
            .list_pending_memory_proposals()
            .await
    }
    async fn get_pending_memory_proposal(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::PendingMemoryProposalRow>> {
        self.repositories
            .memory
            .get_pending_memory_proposal(id)
            .await
    }
    async fn reject_pending_memory_proposal(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .memory
            .reject_pending_memory_proposal(id)
            .await
    }
    async fn search_memory(
        &self,
        query: &str,
        scope: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MemoryRow>> {
        self.repositories
            .memory
            .search_memory(query, scope, limit)
            .await
    }
    async fn get_memory(&self, id: &str) -> phoenix_core::Result<Option<crate::MemoryRow>> {
        self.repositories.memory.get_memory(id).await
    }
    async fn search_memory_terms(
        &self,
        terms: &[String],
        scope: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::MemoryRow>> {
        self.repositories
            .memory
            .search_memory_terms(terms, scope, limit)
            .await
    }
    async fn native_memory_recall(
        &self,
        query: &str,
        scope: Option<&str>,
        embedding: Option<&[f32]>,
        candidate_limit: usize,
    ) -> phoenix_core::Result<Option<Vec<crate::NativeMemoryHit>>> {
        self.repositories
            .memory
            .native_memory_recall(query, scope, embedding, candidate_limit)
            .await
    }
    fn has_native_memory_recall(&self) -> bool {
        self.repositories.memory.has_native_memory_recall()
    }
    async fn prune_expired_memories(&self) -> phoenix_core::Result<usize> {
        self.repositories.memory.prune_expired_memories().await
    }
    async fn prune_duplicate_memories(&self) -> phoenix_core::Result<usize> {
        self.repositories.memory.prune_duplicate_memories().await
    }
    async fn journal_recall(
        &self,
        scope: &str,
        query: &str,
        tiers: &[String],
        hits: &[String],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .journal_recall(scope, query, tiers, hits)
            .await
    }
    async fn journal_consolidation(
        &self,
        scope: &str,
        from_tier: &str,
        to_tier: &str,
        moved: usize,
        identifiers: &[String],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .memory
            .journal_consolidation(scope, from_tier, to_tier, moved, identifiers)
            .await
    }
}
