//! Owner-scoped evolution evidence and candidate promotion repository contract.

use crate::evolution::{
    EvolutionCandidateRow, EvolutionDecisionRow, EvolutionEvaluationRow, EvolutionExampleRow,
    EvolutionExperimentRow, EvolutionVersionRow,
};
use async_trait::async_trait;
use phoenix_core::Result;
use std::sync::Arc;

#[async_trait]
pub trait EvolutionRepository: Send + Sync {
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
