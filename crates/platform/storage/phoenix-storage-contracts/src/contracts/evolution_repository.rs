use crate::evolution::{
    EvolutionCandidateRow, EvolutionDecisionRow, EvolutionEvaluationRow, EvolutionExampleRow,
    EvolutionExperimentRow, EvolutionVersionRow,
};
use async_trait::async_trait;
use phoenix_core::Result;
use std::sync::Arc;

/// A candidate produced by an evolution experiment.
#[derive(Debug, Clone)]
pub struct EvolutionCandidateSpec<'a> {
    pub id: &'a str,
    pub experiment_id: &'a str,
    pub iteration: i64,
    pub target_kind: &'a str,
    pub target_name: &'a str,
    pub body: &'a str,
    pub parent_id: Option<&'a str>,
    pub state: &'a str,
    pub score_json: Option<&'a str>,
    pub composite: Option<f64>,
    pub constraints_json: &'a str,
    pub rejection_reason: Option<&'a str>,
    pub rationale: Option<&'a str>,
}

/// A scored evaluation of an evolution candidate.
#[derive(Debug, Clone)]
pub struct EvolutionEvaluationSpec<'a> {
    pub id: &'a str,
    pub experiment_id: &'a str,
    pub candidate_id: Option<&'a str>,
    pub dataset_name: &'a str,
    pub split: &'a str,
    pub examples: i64,
    pub score: f64,
    pub metrics_json: &'a str,
    pub report_json: Option<&'a str>,
}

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
        spec: EvolutionCandidateSpec<'_>,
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
        spec: EvolutionEvaluationSpec<'_>,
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
