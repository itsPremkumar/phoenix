// Fragment of the compat Store facade (split from store.rs; public API unchanged).
// `super::*` re-exposes the parent's items: Store, parse_key, unavailable,
// and the core_records/memory_types re-exports that the original file relied on.
use super::*;
use crate::*;
use phoenix_core::PhoenixError;

    #[allow(unused_variables)]
    pub async fn create_evolution_experiment(
        &self,
        id: &str,
        target_kind: &str,
        target_name: &str,
        config_json: &str,
        dataset_source: Option<&str>,
        owner_id: Option<&str>,
    ) -> phoenix_core::Result<crate::evolution::EvolutionExperimentRow> {
        self.repositories
            .evolution
            .create_evolution_experiment(
                id,
                target_kind,
                target_name,
                config_json,
                dataset_source,
                owner_id,
            )
            .await
    }

    #[allow(unused_variables)]
    pub async fn get_evolution_experiment(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::evolution::EvolutionExperimentRow>> {
        self.repositories
            .evolution
            .get_evolution_experiment(id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn set_evolution_experiment_stage(
        &self,
        id: &str,
        stage: &str,
        iteration: i64,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .evolution
            .set_evolution_experiment_stage(id, stage, iteration)
            .await
    }

    #[allow(unused_variables)]
    pub async fn finish_evolution_experiment(
        &self,
        id: &str,
        status: &str,
        stage: &str,
        baseline_score: Option<f64>,
        best_score: Option<f64>,
        error: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .evolution
            .finish_evolution_experiment(id, status, stage, baseline_score, best_score, error)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_evolution_experiments(
        &self,
        target_kind: Option<&str>,
        target_name: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::evolution::EvolutionExperimentRow>> {
        self.repositories
            .evolution
            .list_evolution_experiments(target_kind, target_name, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn insert_evolution_candidate(
        &self,
        id: &str,
        experiment_id: &str,
        iteration: i64,
        target_kind: &str,
        target_name: &str,
        body: &str,
        parent_id: Option<&str>,
        state: &str,
        score_json: Option<&str>,
        composite: Option<f64>,
        constraints_json: &str,
        rejection_reason: Option<&str>,
        rationale: Option<&str>,
    ) -> phoenix_core::Result<crate::evolution::EvolutionCandidateRow> {
        self.repositories
            .evolution
            .insert_evolution_candidate(
                id,
                experiment_id,
                iteration,
                target_kind,
                target_name,
                body,
                parent_id,
                state,
                score_json,
                composite,
                constraints_json,
                rejection_reason,
                rationale,
            )
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_evolution_candidates(
        &self,
        experiment_id: &str,
    ) -> phoenix_core::Result<Vec<crate::evolution::EvolutionCandidateRow>> {
        self.repositories
            .evolution
            .list_evolution_candidates(experiment_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn set_evolution_candidate_state(
        &self,
        id: &str,
        state: &str,
        composite: Option<f64>,
        score_json: Option<&str>,
        rejection_reason: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .evolution
            .set_evolution_candidate_state(id, state, composite, score_json, rejection_reason)
            .await
    }

    #[allow(unused_variables)]
    pub async fn insert_evolution_evaluation(
        &self,
        id: &str,
        experiment_id: &str,
        candidate_id: Option<&str>,
        dataset_name: &str,
        split: &str,
        examples: i64,
        score: f64,
        metrics_json: &str,
        report_json: Option<&str>,
    ) -> phoenix_core::Result<crate::evolution::EvolutionEvaluationRow> {
        self.repositories
            .evolution
            .insert_evolution_evaluation(
                id,
                experiment_id,
                candidate_id,
                dataset_name,
                split,
                examples,
                score,
                metrics_json,
                report_json,
            )
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_evolution_evaluations(
        &self,
        experiment_id: &str,
    ) -> phoenix_core::Result<Vec<crate::evolution::EvolutionEvaluationRow>> {
        self.repositories
            .evolution
            .list_evolution_evaluations(experiment_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn insert_evolution_examples(
        &self,
        experiment_id: &str,
        dataset_name: &str,
        examples: &[(String, String, String, String, String)],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .evolution
            .insert_evolution_examples(experiment_id, dataset_name, examples)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_evolution_examples(
        &self,
        experiment_id: &str,
    ) -> phoenix_core::Result<Vec<crate::evolution::EvolutionExampleRow>> {
        self.repositories
            .evolution
            .list_evolution_examples(experiment_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn insert_evolution_traces(
        &self,
        experiment_id: &str,
        candidate_id: Option<&str>,
        traces: &[(String, Option<String>, bool, f64, u64, String)],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .evolution
            .insert_evolution_traces(experiment_id, candidate_id, traces)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_evolution_traces(
        &self,
        experiment_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<(String, Option<String>, bool, f64, u64, String)>> {
        self.repositories
            .evolution
            .list_evolution_traces(experiment_id, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn push_evolution_version(
        &self,
        id: &str,
        target_kind: &str,
        target_name: &str,
        body: &str,
        source_candidate_id: Option<&str>,
        note: Option<&str>,
    ) -> phoenix_core::Result<crate::evolution::EvolutionVersionRow> {
        self.repositories
            .evolution
            .push_evolution_version(
                id,
                target_kind,
                target_name,
                body,
                source_candidate_id,
                note,
            )
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_evolution_versions(
        &self,
        target_kind: &str,
        target_name: &str,
    ) -> phoenix_core::Result<Vec<crate::evolution::EvolutionVersionRow>> {
        self.repositories
            .evolution
            .list_evolution_versions(target_kind, target_name)
            .await
    }

    #[allow(unused_variables)]
    pub async fn set_evolution_live_version(
        &self,
        target_kind: &str,
        target_name: &str,
        version: i64,
    ) -> phoenix_core::Result<Option<crate::evolution::EvolutionVersionRow>> {
        self.repositories
            .evolution
            .set_evolution_live_version(target_kind, target_name, version)
            .await
    }

    #[allow(unused_variables)]
    pub async fn insert_evolution_decision(
        &self,
        id: &str,
        experiment_id: &str,
        candidate_id: Option<&str>,
        decision: &str,
        reason: Option<&str>,
        decided_by: Option<&str>,
    ) -> phoenix_core::Result<crate::evolution::EvolutionDecisionRow> {
        self.repositories
            .evolution
            .insert_evolution_decision(
                id,
                experiment_id,
                candidate_id,
                decision,
                reason,
                decided_by,
            )
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_evolution_decisions(
        &self,
        experiment_id: &str,
    ) -> phoenix_core::Result<Vec<crate::evolution::EvolutionDecisionRow>> {
        self.repositories
            .evolution
            .list_evolution_decisions(experiment_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn record_feedback(
        &self,
        kind: crate::feedback::FeedbackKind,
        tool: Option<&str>,
        success: Option<bool>,
        error_kind: Option<&str>,
        message: Option<&str>,
        run_id: Option<&str>,
        thread_id: Option<&str>,
        digest: Option<&str>,
    ) -> phoenix_core::Result<crate::feedback::FeedbackEvent> {
        self.repositories
            .learning
            .record_feedback(
                kind, tool, success, error_kind, message, run_id, thread_id, digest,
            )
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_feedback(
        &self,
        kind: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::feedback::FeedbackEvent>> {
        self.repositories.learning.list_feedback(kind, limit).await
    }

    #[allow(unused_variables)]
    pub async fn feedback_stats(
        &self,
        since_days: u64,
    ) -> phoenix_core::Result<crate::feedback::FeedbackStats> {
        self.repositories.learning.feedback_stats(since_days).await
    }

    #[allow(unused_variables)]
    pub async fn feedback_opportunities(
        &self,
        since_days: u64,
    ) -> phoenix_core::Result<Vec<crate::feedback::FeedbackOpportunity>> {
        self.repositories
            .learning
            .feedback_opportunities(since_days)
            .await
    }

    #[allow(unused_variables)]
    pub async fn store_decision(
        &self,
        decision: &crate::feedback::StoredDecision,
    ) -> phoenix_core::Result<()> {
        self.repositories.learning.store_decision(decision).await
    }

    #[allow(unused_variables)]
    pub async fn list_decisions(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::feedback::StoredDecision>> {
        self.repositories.learning.list_decisions(limit).await
    }

    #[allow(unused_variables)]
    pub async fn clear_decisions(&self) -> phoenix_core::Result<usize> {
        self.repositories.learning.clear_decisions().await
    }

    #[allow(unused_variables)]
    pub async fn upsert_mod_rule(
        &self,
        id: &str,
        name: &str,
        origin: &str,
        position: i64,
        command_pattern: &str,
        argument_contains: Option<&str>,
        action: &str,
        reason: &str,
    ) -> phoenix_core::Result<crate::mods::ModRule> {
        self.repositories
            .mods
            .upsert_rule(
                id,
                name,
                origin,
                position,
                command_pattern,
                argument_contains,
                action,
                reason,
            )
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_mod_rules(
        &self,
        enabled_only: bool,
    ) -> phoenix_core::Result<Vec<crate::mods::ModRule>> {
        self.repositories.mods.list_rules(enabled_only).await
    }

    #[allow(unused_variables)]
    pub async fn remove_mod_rule(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.mods.remove_rule(id).await
    }

    #[allow(unused_variables)]
    pub async fn list_mod_holds(
        &self,
        state_filter: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::mods::ModHold>> {
        self.repositories.mods.list_holds(state_filter, limit).await
    }

    #[allow(unused_variables)]
    pub async fn resolve_mod_hold(
        &self,
        id: &str,
        resolved_by: &str,
        decision: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<Option<crate::mods::ModHold>> {
        self.repositories
            .mods
            .resolve_hold(id, resolved_by, decision, note)
            .await
    }

    #[allow(unused_variables)]
    pub async fn record_mod_audit(
        &self,
        command: &str,
        decision: &str,
        rule_id: Option<&str>,
        reason: &str,
        actor: &str,
    ) -> phoenix_core::Result<crate::mods::ModAuditEntry> {
        self.repositories
            .mods
            .record_audit(command, decision, rule_id, reason, actor)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_mod_audit(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::mods::ModAuditEntry>> {
        self.repositories.mods.list_audit(limit).await
    }

    #[allow(unused_variables)]
    pub async fn insert_benchmark_result(
        &self,
        row: &crate::operations::BenchmarkResultRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .operations
            .insert_benchmark_result(row)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_benchmark_results(
        &self,
        suite: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::operations::BenchmarkResultRow>> {
        self.repositories
            .operations
            .list_benchmark_results(suite, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn insert_credential_request(
        &self,
        row: &crate::operations::CredentialRequestRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .operations
            .insert_credential_request(row)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_credential_requests(
        &self,
    ) -> phoenix_core::Result<Vec<crate::operations::CredentialRequestRow>> {
        self.repositories
            .operations
            .list_credential_requests()
            .await
    }

    #[allow(unused_variables)]
    pub async fn resolve_credential_request(
        &self,
        id: &str,
        state: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .operations
            .resolve_credential_request(id, state)
            .await
    }

    #[allow(unused_variables)]
    pub async fn record_routing_decision(
        &self,
        decision: crate::routing::RoutingDecision,
    ) -> phoenix_core::Result<String> {
        self.repositories
            .routing
            .record_routing_decision(decision)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_routing_decisions(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::routing::RoutingDecisionRow>> {
        self.repositories
            .routing
            .list_routing_decisions(limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_skills(&self) -> phoenix_core::Result<Vec<crate::skills::SkillRow>> {
        self.repositories.skills.list_skills().await
    }

    #[allow(unused_variables)]
    pub async fn register_skill(
        &self,
        name: &str,
        description: &str,
        path: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .skills
            .register_skill(name, description, path)
            .await
    }

    #[allow(unused_variables)]
    pub async fn update_skill_description(
        &self,
        name: &str,
        description: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .skills
            .update_skill_description(name, description)
            .await
    }

    #[allow(unused_variables)]
    pub async fn remove_skill(&self, name: &str) -> phoenix_core::Result<bool> {
        self.repositories.skills.remove_skill(name).await
    }

    #[allow(unused_variables)]
    pub async fn get_skill_tier(
        &self,
        skill_name: &str,
    ) -> phoenix_core::Result<Option<crate::skills::SkillTierRow>> {
        self.repositories.skills.get_skill_tier(skill_name).await
    }

    #[allow(unused_variables)]
    pub async fn set_skill_tier(
        &self,
        skill_name: &str,
        tier: crate::skills::SkillTier,
        reason: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .skills
            .set_skill_tier(skill_name, tier, reason)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_skill_tiers(&self) -> phoenix_core::Result<Vec<crate::skills::SkillTierRow>> {
        self.repositories.skills.list_skill_tiers().await
    }

    #[allow(unused_variables)]
    pub async fn insert_skill_proposal(
        &self,
        proposal: &crate::skills::SkillProposalRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .skills
            .insert_skill_proposal(proposal)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_skill_proposals(
        &self,
        skill_name: Option<&str>,
        state: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::skills::SkillProposalRow>> {
        self.repositories
            .skills
            .list_skill_proposals(skill_name, state)
            .await
    }

    #[allow(unused_variables)]
    pub async fn get_skill_proposal(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::skills::SkillProposalRow>> {
        self.repositories.skills.get_skill_proposal(id).await
    }

    #[allow(unused_variables)]
    pub async fn review_skill_proposal(
        &self,
        id: &str,
        state: &str,
        reviewed_by: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .skills
            .review_skill_proposal(id, state, reviewed_by, note)
            .await
    }

    #[allow(unused_variables)]
    pub async fn record_skill_use(&self, skill_name: &str) -> phoenix_core::Result<()> {
        self.repositories.skills.record_skill_use(skill_name).await
    }

    #[allow(unused_variables)]
    pub async fn list_skill_usage(
        &self,
    ) -> phoenix_core::Result<Vec<crate::skills::SkillUsageRow>> {
        self.repositories.skills.list_skill_usage().await
    }

    #[allow(unused_variables)]
    pub async fn pin_skill(&self, skill_name: &str) -> phoenix_core::Result<()> {
        self.repositories.skills.pin_skill(skill_name).await
    }

    #[allow(unused_variables)]
    pub async fn unpin_skill(&self, skill_name: &str) -> phoenix_core::Result<bool> {
        self.repositories.skills.unpin_skill(skill_name).await
    }

    #[allow(unused_variables)]
    pub async fn list_pinned_skills(&self) -> phoenix_core::Result<Vec<String>> {
        self.repositories.skills.list_pinned_skills().await
    }

    #[allow(unused_variables)]
    pub async fn insert_skill_revision(
        &self,
        revision: &crate::skills::SkillRevisionRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .skills
            .insert_skill_revision(revision)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_skill_revisions(
        &self,
        skill_name: &str,
    ) -> phoenix_core::Result<Vec<crate::skills::SkillRevisionRow>> {
        self.repositories
            .skills
            .list_skill_revisions(skill_name)
            .await
    }

    #[allow(unused_variables)]
    pub async fn next_skill_version(&self, skill_name: &str) -> phoenix_core::Result<i64> {
        self.repositories
            .skills
            .next_skill_version(skill_name)
            .await
    }

    #[allow(unused_variables)]
    pub async fn insert_skill_graph_edge(
        &self,
        from_skill: &str,
        to_skill: &str,
        relation: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .skills
            .insert_skill_graph_edge(from_skill, to_skill, relation)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_skill_graph(
        &self,
    ) -> phoenix_core::Result<Vec<crate::skills::SkillGraphRow>> {
        self.repositories.skills.list_skill_graph().await
    }

    #[allow(unused_variables)]
    pub async fn insert_skill_curator_log(
        &self,
        row: &crate::skills::SkillCuratorRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.skills.insert_skill_curator_log(row).await
    }

    #[allow(unused_variables)]
    pub async fn list_skill_curator_log(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::skills::SkillCuratorRow>> {
        self.repositories.skills.list_skill_curator_log(limit).await
    }

#[async_trait::async_trait]
impl crate::EvolutionRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn EvolutionRepository> {
        self.repositories.evolution.scoped_to(owner_id)
    }
    async fn create_evolution_experiment(
        &self,
        id: &str,
        target_kind: &str,
        target_name: &str,
        config_json: &str,
        dataset_source: Option<&str>,
        owner_id: Option<&str>,
    ) -> phoenix_core::Result<crate::evolution::EvolutionExperimentRow> {
        self.repositories
            .evolution
            .create_evolution_experiment(
                id,
                target_kind,
                target_name,
                config_json,
                dataset_source,
                owner_id,
            )
            .await
    }
    async fn get_evolution_experiment(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::evolution::EvolutionExperimentRow>> {
        self.repositories
            .evolution
            .get_evolution_experiment(id)
            .await
    }
    async fn set_evolution_experiment_stage(
        &self,
        id: &str,
        stage: &str,
        iteration: i64,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .evolution
            .set_evolution_experiment_stage(id, stage, iteration)
            .await
    }
    async fn finish_evolution_experiment(
        &self,
        id: &str,
        status: &str,
        stage: &str,
        baseline_score: Option<f64>,
        best_score: Option<f64>,
        error: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .evolution
            .finish_evolution_experiment(id, status, stage, baseline_score, best_score, error)
            .await
    }
    async fn list_evolution_experiments(
        &self,
        target_kind: Option<&str>,
        target_name: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::evolution::EvolutionExperimentRow>> {
        self.repositories
            .evolution
            .list_evolution_experiments(target_kind, target_name, limit)
            .await
    }
    async fn insert_evolution_candidate(
        &self,
        id: &str,
        experiment_id: &str,
        iteration: i64,
        target_kind: &str,
        target_name: &str,
        body: &str,
        parent_id: Option<&str>,
        state: &str,
        score_json: Option<&str>,
        composite: Option<f64>,
        constraints_json: &str,
        rejection_reason: Option<&str>,
        rationale: Option<&str>,
    ) -> phoenix_core::Result<crate::evolution::EvolutionCandidateRow> {
        self.repositories
            .evolution
            .insert_evolution_candidate(
                id,
                experiment_id,
                iteration,
                target_kind,
                target_name,
                body,
                parent_id,
                state,
                score_json,
                composite,
                constraints_json,
                rejection_reason,
                rationale,
            )
            .await
    }
    async fn list_evolution_candidates(
        &self,
        experiment_id: &str,
    ) -> phoenix_core::Result<Vec<crate::evolution::EvolutionCandidateRow>> {
        self.repositories
            .evolution
            .list_evolution_candidates(experiment_id)
            .await
    }
    async fn set_evolution_candidate_state(
        &self,
        id: &str,
        state: &str,
        composite: Option<f64>,
        score_json: Option<&str>,
        rejection_reason: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .evolution
            .set_evolution_candidate_state(id, state, composite, score_json, rejection_reason)
            .await
    }
    async fn insert_evolution_evaluation(
        &self,
        id: &str,
        experiment_id: &str,
        candidate_id: Option<&str>,
        dataset_name: &str,
        split: &str,
        examples: i64,
        score: f64,
        metrics_json: &str,
        report_json: Option<&str>,
    ) -> phoenix_core::Result<crate::evolution::EvolutionEvaluationRow> {
        self.repositories
            .evolution
            .insert_evolution_evaluation(
                id,
                experiment_id,
                candidate_id,
                dataset_name,
                split,
                examples,
                score,
                metrics_json,
                report_json,
            )
            .await
    }
    async fn list_evolution_evaluations(
        &self,
        experiment_id: &str,
    ) -> phoenix_core::Result<Vec<crate::evolution::EvolutionEvaluationRow>> {
        self.repositories
            .evolution
            .list_evolution_evaluations(experiment_id)
            .await
    }
    async fn insert_evolution_examples(
        &self,
        experiment_id: &str,
        dataset_name: &str,
        examples: &[(String, String, String, String, String)],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .evolution
            .insert_evolution_examples(experiment_id, dataset_name, examples)
            .await
    }
    async fn list_evolution_examples(
        &self,
        experiment_id: &str,
    ) -> phoenix_core::Result<Vec<crate::evolution::EvolutionExampleRow>> {
        self.repositories
            .evolution
            .list_evolution_examples(experiment_id)
            .await
    }
    async fn insert_evolution_traces(
        &self,
        experiment_id: &str,
        candidate_id: Option<&str>,
        traces: &[(String, Option<String>, bool, f64, u64, String)],
    ) -> phoenix_core::Result<()> {
        self.repositories
            .evolution
            .insert_evolution_traces(experiment_id, candidate_id, traces)
            .await
    }
    async fn list_evolution_traces(
        &self,
        experiment_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<(String, Option<String>, bool, f64, u64, String)>> {
        self.repositories
            .evolution
            .list_evolution_traces(experiment_id, limit)
            .await
    }
    async fn push_evolution_version(
        &self,
        id: &str,
        target_kind: &str,
        target_name: &str,
        body: &str,
        source_candidate_id: Option<&str>,
        note: Option<&str>,
    ) -> phoenix_core::Result<crate::evolution::EvolutionVersionRow> {
        self.repositories
            .evolution
            .push_evolution_version(
                id,
                target_kind,
                target_name,
                body,
                source_candidate_id,
                note,
            )
            .await
    }
    async fn list_evolution_versions(
        &self,
        target_kind: &str,
        target_name: &str,
    ) -> phoenix_core::Result<Vec<crate::evolution::EvolutionVersionRow>> {
        self.repositories
            .evolution
            .list_evolution_versions(target_kind, target_name)
            .await
    }
    async fn set_evolution_live_version(
        &self,
        target_kind: &str,
        target_name: &str,
        version: i64,
    ) -> phoenix_core::Result<Option<crate::evolution::EvolutionVersionRow>> {
        self.repositories
            .evolution
            .set_evolution_live_version(target_kind, target_name, version)
            .await
    }
    async fn insert_evolution_decision(
        &self,
        id: &str,
        experiment_id: &str,
        candidate_id: Option<&str>,
        decision: &str,
        reason: Option<&str>,
        decided_by: Option<&str>,
    ) -> phoenix_core::Result<crate::evolution::EvolutionDecisionRow> {
        self.repositories
            .evolution
            .insert_evolution_decision(
                id,
                experiment_id,
                candidate_id,
                decision,
                reason,
                decided_by,
            )
            .await
    }
    async fn list_evolution_decisions(
        &self,
        experiment_id: &str,
    ) -> phoenix_core::Result<Vec<crate::evolution::EvolutionDecisionRow>> {
        self.repositories
            .evolution
            .list_evolution_decisions(experiment_id)
            .await
    }
}

#[async_trait::async_trait]
impl crate::LearningRepository for Store {
    async fn record_feedback(
        &self,
        kind: crate::FeedbackKind,
        tool: Option<&str>,
        success: Option<bool>,
        error_kind: Option<&str>,
        message: Option<&str>,
        run_id: Option<&str>,
        thread_id: Option<&str>,
        digest: Option<&str>,
    ) -> phoenix_core::Result<crate::feedback::FeedbackEvent> {
        self.repositories
            .learning
            .record_feedback(
                kind, tool, success, error_kind, message, run_id, thread_id, digest,
            )
            .await
    }
    async fn list_feedback(
        &self,
        kind: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::feedback::FeedbackEvent>> {
        self.repositories.learning.list_feedback(kind, limit).await
    }
    async fn feedback_stats(
        &self,
        since_days: u64,
    ) -> phoenix_core::Result<crate::feedback::FeedbackStats> {
        self.repositories.learning.feedback_stats(since_days).await
    }
    async fn feedback_opportunities(
        &self,
        since_days: u64,
    ) -> phoenix_core::Result<Vec<crate::feedback::FeedbackOpportunity>> {
        self.repositories
            .learning
            .feedback_opportunities(since_days)
            .await
    }
    async fn store_decision(
        &self,
        decision: &crate::feedback::StoredDecision,
    ) -> phoenix_core::Result<()> {
        self.repositories.learning.store_decision(decision).await
    }
    async fn list_decisions(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::feedback::StoredDecision>> {
        self.repositories.learning.list_decisions(limit).await
    }
    async fn clear_decisions(&self) -> phoenix_core::Result<usize> {
        self.repositories.learning.clear_decisions().await
    }
    async fn store_belief(
        &self,
        belief: &crate::feedback::StoredBelief,
    ) -> phoenix_core::Result<()> {
        self.repositories.learning.store_belief(belief).await
    }
    async fn list_stored_beliefs(
        &self,
        confidence: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::feedback::StoredBelief>> {
        self.repositories
            .learning
            .list_stored_beliefs(confidence, limit)
            .await
    }
    async fn touch_belief(&self, key: &str) -> phoenix_core::Result<bool> {
        self.repositories.learning.touch_belief(key).await
    }
}

#[async_trait::async_trait]
impl crate::ModRepository for Store {
    async fn upsert_rule(
        &self,
        id: &str,
        name: &str,
        origin: &str,
        position: i64,
        command_pattern: &str,
        argument_contains: Option<&str>,
        action: &str,
        reason: &str,
    ) -> phoenix_core::Result<crate::mods::ModRule> {
        self.repositories
            .mods
            .upsert_rule(
                id,
                name,
                origin,
                position,
                command_pattern,
                argument_contains,
                action,
                reason,
            )
            .await
    }
    async fn list_rules(
        &self,
        enabled_only: bool,
    ) -> phoenix_core::Result<Vec<crate::mods::ModRule>> {
        self.repositories.mods.list_rules(enabled_only).await
    }
    async fn remove_rule(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.mods.remove_rule(id).await
    }
    async fn enqueue_hold(
        &self,
        command: &str,
        arguments: &str,
        rule_id: &str,
        reason: &str,
    ) -> phoenix_core::Result<crate::mods::ModHold> {
        self.repositories
            .mods
            .enqueue_hold(command, arguments, rule_id, reason)
            .await
    }
    async fn list_holds(
        &self,
        state: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::mods::ModHold>> {
        self.repositories.mods.list_holds(state, limit).await
    }
    async fn resolve_hold(
        &self,
        id: &str,
        resolved_by: &str,
        decision: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<Option<crate::mods::ModHold>> {
        self.repositories
            .mods
            .resolve_hold(id, resolved_by, decision, note)
            .await
    }
    async fn record_audit(
        &self,
        command: &str,
        decision: &str,
        rule_id: Option<&str>,
        reason: &str,
        actor: &str,
    ) -> phoenix_core::Result<crate::mods::ModAuditEntry> {
        self.repositories
            .mods
            .record_audit(command, decision, rule_id, reason, actor)
            .await
    }
    async fn list_audit(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::mods::ModAuditEntry>> {
        self.repositories.mods.list_audit(limit).await
    }
}

#[async_trait::async_trait]
impl crate::SkillRepository for Store {
    async fn list_skills(&self) -> phoenix_core::Result<Vec<crate::skills::SkillRow>> {
        self.repositories.skills.list_skills().await
    }
    async fn register_skill(
        &self,
        name: &str,
        description: &str,
        path: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .skills
            .register_skill(name, description, path)
            .await
    }
    async fn update_skill_description(
        &self,
        name: &str,
        description: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .skills
            .update_skill_description(name, description)
            .await
    }
    async fn remove_skill(&self, name: &str) -> phoenix_core::Result<bool> {
        self.repositories.skills.remove_skill(name).await
    }
    async fn get_skill_tier(
        &self,
        skill_name: &str,
    ) -> phoenix_core::Result<Option<crate::skills::SkillTierRow>> {
        self.repositories.skills.get_skill_tier(skill_name).await
    }
    async fn set_skill_tier(
        &self,
        skill_name: &str,
        tier: crate::skills::SkillTier,
        reason: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .skills
            .set_skill_tier(skill_name, tier, reason)
            .await
    }
    async fn list_skill_tiers(&self) -> phoenix_core::Result<Vec<crate::skills::SkillTierRow>> {
        self.repositories.skills.list_skill_tiers().await
    }
    async fn insert_skill_proposal(
        &self,
        proposal: &crate::skills::SkillProposalRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .skills
            .insert_skill_proposal(proposal)
            .await
    }
    async fn list_skill_proposals(
        &self,
        skill_name: Option<&str>,
        state: Option<&str>,
    ) -> phoenix_core::Result<Vec<crate::skills::SkillProposalRow>> {
        self.repositories
            .skills
            .list_skill_proposals(skill_name, state)
            .await
    }
    async fn get_skill_proposal(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::skills::SkillProposalRow>> {
        self.repositories.skills.get_skill_proposal(id).await
    }
    async fn review_skill_proposal(
        &self,
        id: &str,
        state: &str,
        reviewed_by: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .skills
            .review_skill_proposal(id, state, reviewed_by, note)
            .await
    }
    async fn record_skill_use(&self, skill_name: &str) -> phoenix_core::Result<()> {
        self.repositories.skills.record_skill_use(skill_name).await
    }
    async fn list_skill_usage(&self) -> phoenix_core::Result<Vec<crate::skills::SkillUsageRow>> {
        self.repositories.skills.list_skill_usage().await
    }
    async fn pin_skill(&self, skill_name: &str) -> phoenix_core::Result<()> {
        self.repositories.skills.pin_skill(skill_name).await
    }
    async fn unpin_skill(&self, skill_name: &str) -> phoenix_core::Result<bool> {
        self.repositories.skills.unpin_skill(skill_name).await
    }
    async fn list_pinned_skills(&self) -> phoenix_core::Result<Vec<String>> {
        self.repositories.skills.list_pinned_skills().await
    }
    async fn insert_skill_revision(
        &self,
        revision: &crate::skills::SkillRevisionRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .skills
            .insert_skill_revision(revision)
            .await
    }
    async fn list_skill_revisions(
        &self,
        skill_name: &str,
    ) -> phoenix_core::Result<Vec<crate::skills::SkillRevisionRow>> {
        self.repositories
            .skills
            .list_skill_revisions(skill_name)
            .await
    }
    async fn next_skill_version(&self, skill_name: &str) -> phoenix_core::Result<i64> {
        self.repositories
            .skills
            .next_skill_version(skill_name)
            .await
    }
    async fn insert_skill_graph_edge(
        &self,
        from_skill: &str,
        to_skill: &str,
        relation: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .skills
            .insert_skill_graph_edge(from_skill, to_skill, relation)
            .await
    }
    async fn list_skill_graph(&self) -> phoenix_core::Result<Vec<crate::skills::SkillGraphRow>> {
        self.repositories.skills.list_skill_graph().await
    }
    async fn insert_skill_curator_log(
        &self,
        row: &crate::skills::SkillCuratorRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.skills.insert_skill_curator_log(row).await
    }
    async fn list_skill_curator_log(
        &self,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::skills::SkillCuratorRow>> {
        self.repositories.skills.list_skill_curator_log(limit).await
    }
}
