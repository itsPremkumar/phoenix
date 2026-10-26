//! Backend-neutral persistence contract for self-evolution records.

use async_trait::async_trait;
use std::sync::Arc;

use crate::{
    evolution::{
        EvolutionCandidateRow, EvolutionDecisionRow, EvolutionEvaluationRow, EvolutionExampleRow,
        EvolutionExperimentRow, EvolutionVersionRow,
    },
    Store,
};
use phoenix_core::Result;

/// Persistence API used by the evolution engine and HTTP routes.
#[async_trait]
pub trait EvolutionRepository: Send + Sync {
    /// Bind all reads and writes to one owner. The legacy SQLite implementation is
    /// installation-wide and intentionally preserves its existing compatibility behavior.
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn EvolutionRepository>;
    async fn create_evolution_experiment(
        &self,
        id: &str,
        target_kind: &str,
        target_name: &str,
        config_json: &str,
        dataset_source: Option<&str>,
        owner_id: Option<&str>,
    ) -> Result<EvolutionExperimentRow>;
    async fn get_evolution_experiment(&self, id: &str) -> Result<Option<EvolutionExperimentRow>>;
    async fn set_evolution_experiment_stage(
        &self,
        id: &str,
        stage: &str,
        iteration: i64,
    ) -> Result<()>;
    async fn finish_evolution_experiment(
        &self,
        id: &str,
        status: &str,
        stage: &str,
        baseline_score: Option<f64>,
        best_score: Option<f64>,
        error: Option<&str>,
    ) -> Result<()>;
    async fn list_evolution_experiments(
        &self,
        target_kind: Option<&str>,
        target_name: Option<&str>,
        limit: usize,
    ) -> Result<Vec<EvolutionExperimentRow>>;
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
    ) -> Result<EvolutionCandidateRow>;
    async fn list_evolution_candidates(
        &self,
        experiment_id: &str,
    ) -> Result<Vec<EvolutionCandidateRow>>;
    async fn set_evolution_candidate_state(
        &self,
        id: &str,
        state: &str,
        composite: Option<f64>,
        score_json: Option<&str>,
        rejection_reason: Option<&str>,
    ) -> Result<()>;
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
    ) -> Result<EvolutionEvaluationRow>;
    async fn list_evolution_evaluations(
        &self,
        experiment_id: &str,
    ) -> Result<Vec<EvolutionEvaluationRow>>;
    async fn insert_evolution_examples(
        &self,
        experiment_id: &str,
        dataset_name: &str,
        examples: &[(String, String, String, String, String)],
    ) -> Result<()>;
    async fn list_evolution_examples(
        &self,
        experiment_id: &str,
    ) -> Result<Vec<EvolutionExampleRow>>;
    async fn insert_evolution_traces(
        &self,
        experiment_id: &str,
        candidate_id: Option<&str>,
        traces: &[(String, Option<String>, bool, f64, u64, String)],
    ) -> Result<()>;
    async fn list_evolution_traces(
        &self,
        experiment_id: &str,
        limit: usize,
    ) -> Result<Vec<(String, Option<String>, bool, f64, u64, String)>>;
    async fn push_evolution_version(
        &self,
        id: &str,
        target_kind: &str,
        target_name: &str,
        body: &str,
        source_candidate_id: Option<&str>,
        note: Option<&str>,
    ) -> Result<EvolutionVersionRow>;
    async fn list_evolution_versions(
        &self,
        target_kind: &str,
        target_name: &str,
    ) -> Result<Vec<EvolutionVersionRow>>;
    async fn set_evolution_live_version(
        &self,
        target_kind: &str,
        target_name: &str,
        version: i64,
    ) -> Result<Option<EvolutionVersionRow>>;
    async fn insert_evolution_decision(
        &self,
        id: &str,
        experiment_id: &str,
        candidate_id: Option<&str>,
        decision: &str,
        reason: Option<&str>,
        decided_by: Option<&str>,
    ) -> Result<EvolutionDecisionRow>;
    async fn list_evolution_decisions(
        &self,
        experiment_id: &str,
    ) -> Result<Vec<EvolutionDecisionRow>>;
}

// Keep the established SQLite implementation available to all existing callers.
// The Surreal adapter implements this same contract without changing domain code.
#[async_trait]
impl EvolutionRepository for Store {
    fn scoped_to(&self, _owner_id: &str) -> Arc<dyn EvolutionRepository> {
        Arc::new(self.clone())
    }
    async fn create_evolution_experiment(
        &self,
        id: &str,
        kind: &str,
        name: &str,
        config: &str,
        dataset: Option<&str>,
        owner: Option<&str>,
    ) -> Result<EvolutionExperimentRow> {
        Store::create_evolution_experiment(self, id, kind, name, config, dataset, owner).await
    }
    async fn get_evolution_experiment(&self, id: &str) -> Result<Option<EvolutionExperimentRow>> {
        Store::get_evolution_experiment(self, id).await
    }
    async fn set_evolution_experiment_stage(
        &self,
        id: &str,
        stage: &str,
        iteration: i64,
    ) -> Result<()> {
        Store::set_evolution_experiment_stage(self, id, stage, iteration).await
    }
    async fn finish_evolution_experiment(
        &self,
        id: &str,
        status: &str,
        stage: &str,
        baseline: Option<f64>,
        best: Option<f64>,
        error: Option<&str>,
    ) -> Result<()> {
        Store::finish_evolution_experiment(self, id, status, stage, baseline, best, error).await
    }
    async fn list_evolution_experiments(
        &self,
        kind: Option<&str>,
        name: Option<&str>,
        limit: usize,
    ) -> Result<Vec<EvolutionExperimentRow>> {
        Store::list_evolution_experiments(self, kind, name, limit).await
    }
    async fn insert_evolution_candidate(
        &self,
        id: &str,
        exp: &str,
        iter: i64,
        kind: &str,
        name: &str,
        body: &str,
        parent: Option<&str>,
        state: &str,
        score: Option<&str>,
        composite: Option<f64>,
        constraints: &str,
        rejection: Option<&str>,
        rationale: Option<&str>,
    ) -> Result<EvolutionCandidateRow> {
        Store::insert_evolution_candidate(
            self,
            id,
            exp,
            iter,
            kind,
            name,
            body,
            parent,
            state,
            score,
            composite,
            constraints,
            rejection,
            rationale,
        )
        .await
    }
    async fn list_evolution_candidates(&self, exp: &str) -> Result<Vec<EvolutionCandidateRow>> {
        Store::list_evolution_candidates(self, exp).await
    }
    async fn set_evolution_candidate_state(
        &self,
        id: &str,
        state: &str,
        composite: Option<f64>,
        score: Option<&str>,
        reason: Option<&str>,
    ) -> Result<()> {
        Store::set_evolution_candidate_state(self, id, state, composite, score, reason).await
    }
    async fn insert_evolution_evaluation(
        &self,
        id: &str,
        exp: &str,
        candidate: Option<&str>,
        dataset: &str,
        split: &str,
        examples: i64,
        score: f64,
        metrics: &str,
        report: Option<&str>,
    ) -> Result<EvolutionEvaluationRow> {
        Store::insert_evolution_evaluation(
            self, id, exp, candidate, dataset, split, examples, score, metrics, report,
        )
        .await
    }
    async fn list_evolution_evaluations(&self, exp: &str) -> Result<Vec<EvolutionEvaluationRow>> {
        Store::list_evolution_evaluations(self, exp).await
    }
    async fn insert_evolution_examples(
        &self,
        exp: &str,
        dataset: &str,
        examples: &[(String, String, String, String, String)],
    ) -> Result<()> {
        Store::insert_evolution_examples(self, exp, dataset, examples).await
    }
    async fn list_evolution_examples(&self, exp: &str) -> Result<Vec<EvolutionExampleRow>> {
        Store::list_evolution_examples(self, exp).await
    }
    async fn insert_evolution_traces(
        &self,
        exp: &str,
        candidate: Option<&str>,
        traces: &[(String, Option<String>, bool, f64, u64, String)],
    ) -> Result<()> {
        Store::insert_evolution_traces(self, exp, candidate, traces).await
    }
    async fn list_evolution_traces(
        &self,
        exp: &str,
        limit: usize,
    ) -> Result<Vec<(String, Option<String>, bool, f64, u64, String)>> {
        Store::list_evolution_traces(self, exp, limit).await
    }
    async fn push_evolution_version(
        &self,
        id: &str,
        kind: &str,
        name: &str,
        body: &str,
        candidate: Option<&str>,
        note: Option<&str>,
    ) -> Result<EvolutionVersionRow> {
        Store::push_evolution_version(self, id, kind, name, body, candidate, note).await
    }
    async fn list_evolution_versions(
        &self,
        kind: &str,
        name: &str,
    ) -> Result<Vec<EvolutionVersionRow>> {
        Store::list_evolution_versions(self, kind, name).await
    }
    async fn set_evolution_live_version(
        &self,
        kind: &str,
        name: &str,
        version: i64,
    ) -> Result<Option<EvolutionVersionRow>> {
        Store::set_evolution_live_version(self, kind, name, version).await
    }
    async fn insert_evolution_decision(
        &self,
        id: &str,
        exp: &str,
        candidate: Option<&str>,
        decision: &str,
        reason: Option<&str>,
        actor: Option<&str>,
    ) -> Result<EvolutionDecisionRow> {
        Store::insert_evolution_decision(self, id, exp, candidate, decision, reason, actor).await
    }
    async fn list_evolution_decisions(&self, exp: &str) -> Result<Vec<EvolutionDecisionRow>> {
        Store::list_evolution_decisions(self, exp).await
    }
}
