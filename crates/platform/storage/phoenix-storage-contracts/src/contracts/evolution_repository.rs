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

/// One durable decision record. The actor fields are filled from the
/// authenticated principal, never from a request body, and the baseline,
/// digest and result version make the decision recoverable on their own.
///
/// The spec owns its strings because the storage engine's retrying transaction
/// body must be re-runnable and therefore cannot borrow caller data.
#[derive(Debug, Clone)]
pub struct EvolutionDecisionSpec {
    pub id: String,
    pub experiment_id: String,
    pub candidate_id: Option<String>,
    pub decision: String,
    pub reason: Option<String>,
    /// Stable id of the authenticated actor.
    pub decided_by: Option<String>,
    /// RBAC role of the authenticated actor at decision time.
    pub actor_role: Option<String>,
    /// The live version the actor observed when deciding; 0 means none.
    pub baseline_version: Option<i64>,
    /// SHA-256 of the candidate content the decision was made about.
    pub candidate_digest: Option<String>,
}

/// The live-version effect of a decision.
#[derive(Debug, Clone)]
pub enum EvolutionVersionChange {
    /// Publish the next version of the target and make it live.
    Publish {
        id: String,
        target_kind: String,
        target_name: String,
        body: String,
        note: Option<String>,
    },
    /// Make an existing version live again (a revert).
    Activate {
        target_kind: String,
        target_name: String,
        version: i64,
    },
}

/// A guarded candidate-state transition committed with the decision.
#[derive(Debug, Clone)]
pub struct EvolutionCandidateTransition {
    pub candidate_id: String,
    pub expected_state: String,
    pub next_state: String,
    /// Written to the candidate's `rejection_reason` in the same guarded
    /// update when present (a reviewer rejection); untouched otherwise.
    pub rejection_reason: Option<String>,
}

/// One atomic evolution decision: the audit row, the optional candidate-state
/// transition and the optional live-version change commit together, or the
/// commit is refused because the baseline or candidate moved since it was read.
#[derive(Debug, Clone)]
pub struct EvolutionCommitSpec {
    pub decision: EvolutionDecisionSpec,
    pub version_change: Option<EvolutionVersionChange>,
    pub candidate: Option<EvolutionCandidateTransition>,
    /// Required with a version change: the live version the caller observed.
    /// The commit is refused when a different version is live by then.
    pub expected_live_version: Option<i64>,
}

/// The rows written by one committed decision.
#[derive(Debug, Clone)]
pub struct EvolutionCommitOutcome {
    pub decision: EvolutionDecisionRow,
    pub version: Option<EvolutionVersionRow>,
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
    /// Commit one decision atomically.
    ///
    /// The row is always written. When the spec also requests a live-version
    /// change, it happens in the same transaction and only if the target's live
    /// version is still `expected_live_version`; when it requests a candidate
    /// transition, it happens only if the candidate is still in
    /// `expected_state`. A refused guard writes nothing and yields
    /// [`phoenix_core::PhoenixError::Conflict`].
    async fn commit_evolution_decision(
        &self,
        spec: EvolutionCommitSpec,
    ) -> Result<EvolutionCommitOutcome>;
    async fn list_evolution_decisions(
        &self,
        experiment_id: &str,
    ) -> Result<Vec<EvolutionDecisionRow>>;
}
