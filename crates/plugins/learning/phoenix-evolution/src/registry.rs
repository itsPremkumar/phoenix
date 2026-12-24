use std::sync::Arc;

use phoenix_storage_surrealdb::contracts::{EvolutionCandidateSpec, EvolutionEvaluationSpec};
use phoenix_storage_surrealdb::EvolutionRepository;

use crate::candidate::{Candidate, CandidateState};
use crate::config::{EvolutionTarget, TargetKind};
use crate::constraints::ConstraintResult;
use crate::error::{EvolutionError, Result};
use crate::fitness::FitnessScore;

#[derive(Debug, Clone, PartialEq)]
pub struct ExperimentRecord {
    pub id: String,
    pub target: EvolutionTarget,
    pub status: String,
    pub stage: String,
    pub iteration: usize,
    pub baseline_score: Option<f64>,
    pub best_score: Option<f64>,
    pub error: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StoredVersion {
    pub version: i64,
    pub body: String,
    pub live: bool,
    pub source_candidate_id: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DecisionRecord {
    pub candidate_id: Option<String>,
    pub decision: String,
    pub reason: Option<String>,
    pub decided_by: Option<String>,
    pub actor_role: Option<String>,
    pub baseline_version: Option<i64>,
    pub candidate_digest: Option<String>,
    pub result_version: Option<i64>,
    pub created_at: String,
}

#[derive(Clone)]
pub struct CandidateRegistry {
    store: Arc<dyn EvolutionRepository>,
}

impl CandidateRegistry {
    pub fn new(store: Arc<dyn EvolutionRepository>) -> Self {
        Self { store }
    }

    pub fn store(&self) -> &Arc<dyn EvolutionRepository> {
        &self.store
    }

    pub async fn create_experiment(
        &self,
        id: &str,
        target: &EvolutionTarget,
        config_json: &str,
        dataset_source: Option<&str>,
        owner_id: Option<&str>,
    ) -> Result<ExperimentRecord> {
        let row = self
            .store
            .create_evolution_experiment(
                id,
                target.kind.as_str(),
                &target.name,
                config_json,
                dataset_source,
                owner_id,
            )
            .await
            .map_err(|error| EvolutionError::Storage(error.to_string()))?;
        Ok(experiment_from_row(&row))
    }

    pub async fn experiment(&self, id: &str) -> Result<Option<ExperimentRecord>> {
        let row = self
            .store
            .get_evolution_experiment(id)
            .await
            .map_err(|error| EvolutionError::Storage(error.to_string()))?;
        Ok(row.as_ref().map(experiment_from_row))
    }

    pub async fn set_stage(&self, id: &str, stage: &str, iteration: usize) -> Result<()> {
        self.store
            .set_evolution_experiment_stage(id, stage, iteration as i64)
            .await
            .map_err(|error| EvolutionError::Storage(error.to_string()))
    }

    pub async fn finish_experiment(
        &self,
        id: &str,
        status: &str,
        stage: &str,
        baseline_score: Option<f64>,
        best_score: Option<f64>,
        error: Option<&str>,
    ) -> Result<()> {
        self.store
            .finish_evolution_experiment(id, status, stage, baseline_score, best_score, error)
            .await
            .map_err(|error| EvolutionError::Storage(error.to_string()))
    }

    pub async fn candidates(&self, experiment_id: &str) -> Result<Vec<Candidate>> {
        let rows = self
            .store
            .list_evolution_candidates(experiment_id)
            .await
            .map_err(|error| EvolutionError::Storage(error.to_string()))?;
        rows.iter().map(candidate_from_row).collect()
    }

    pub async fn store_candidate(&self, candidate: &Candidate) -> Result<()> {
        let score_json = candidate
            .score
            .as_ref()
            .and_then(|score| serde_json::to_string(score).ok());
        let constraints_json =
            serde_json::to_string(&candidate.constraints).unwrap_or_else(|_| "[]".to_string());
        self.store
            .insert_evolution_candidate(EvolutionCandidateSpec {
                id: &candidate.id,
                experiment_id: &candidate.experiment_id,
                iteration: candidate.iteration as i64,
                target_kind: candidate.target_kind.as_str(),
                target_name: &candidate.target_name,
                body: &candidate.body,
                parent_id: candidate.parent_id.as_deref(),
                state: candidate.state.as_str(),
                score_json: score_json.as_deref(),
                composite: candidate.composite,
                constraints_json: &constraints_json,
                rejection_reason: candidate.rejection_reason.as_deref(),
                rationale: candidate.rationale.as_deref(),
            })
            .await
            .map_err(|error| EvolutionError::Storage(error.to_string()))?;
        Ok(())
    }

    pub async fn set_candidate_state(
        &self,
        id: &str,
        state: CandidateState,
        composite: Option<f64>,
        rejection_reason: Option<&str>,
    ) -> Result<()> {
        self.store
            .set_evolution_candidate_state(id, state.as_str(), composite, None, rejection_reason)
            .await
            .map_err(|error| EvolutionError::Storage(error.to_string()))
    }

    pub async fn store_evaluation(
        &self,
        id: &str,
        experiment_id: &str,
        candidate_id: Option<&str>,
        dataset_name: &str,
        split: &str,
        examples: usize,
        score: f64,
        metrics_json: &str,
        report_json: Option<&str>,
    ) -> Result<()> {
        self.store
            .insert_evolution_evaluation(EvolutionEvaluationSpec {
                id,
                experiment_id,
                candidate_id,
                dataset_name,
                split,
                examples: examples as i64,
                score,
                metrics_json,
                report_json,
            })
            .await
            .map_err(|error| EvolutionError::Storage(error.to_string()))?;
        Ok(())
    }

    pub async fn store_examples(
        &self,
        experiment_id: &str,
        dataset_name: &str,
        examples: &[(String, String, String, String, String)],
    ) -> Result<()> {
        self.store
            .insert_evolution_examples(experiment_id, dataset_name, examples)
            .await
            .map_err(|error| EvolutionError::Storage(error.to_string()))
    }

    pub async fn store_traces(
        &self,
        experiment_id: &str,
        candidate_id: Option<&str>,
        traces: &[(String, Option<String>, bool, f64, u64, String)],
    ) -> Result<()> {
        self.store
            .insert_evolution_traces(experiment_id, candidate_id, traces)
            .await
            .map_err(|error| EvolutionError::Storage(error.to_string()))
    }

    /// Commit one decision (and its optional candidate/version effects)
    /// atomically. A storage conflict is surfaced as a typed evolution
    /// conflict so callers can distinguish "someone else moved first" from a
    /// real storage failure.
    pub async fn commit_decision(
        &self,
        spec: phoenix_storage_surrealdb::EvolutionCommitSpec,
    ) -> Result<phoenix_storage_surrealdb::EvolutionCommitOutcome> {
        self.store
            .commit_evolution_decision(spec)
            .await
            .map_err(|error| match error {
                phoenix_core::PhoenixError::Conflict(message) => {
                    EvolutionError::DecisionConflict(message)
                }
                other => EvolutionError::Storage(other.to_string()),
            })
    }

    pub async fn decisions(&self, experiment_id: &str) -> Result<Vec<DecisionRecord>> {
        let rows = self
            .store
            .list_evolution_decisions(experiment_id)
            .await
            .map_err(|error| EvolutionError::Storage(error.to_string()))?;
        Ok(rows
            .into_iter()
            .map(|row| DecisionRecord {
                candidate_id: row.candidate_id,
                decision: row.decision,
                reason: row.reason,
                decided_by: row.decided_by,
                actor_role: row.actor_role,
                baseline_version: row.baseline_version,
                candidate_digest: row.candidate_digest,
                result_version: row.result_version,
                created_at: row.created_at,
            })
            .collect())
    }

    pub async fn push_version(
        &self,
        id: &str,
        target: &EvolutionTarget,
        body: &str,
        source_candidate_id: Option<&str>,
        note: Option<&str>,
    ) -> Result<StoredVersion> {
        let row = self
            .store
            .push_evolution_version(
                id,
                target.kind.as_str(),
                &target.name,
                body,
                source_candidate_id,
                note,
            )
            .await
            .map_err(|error| EvolutionError::Storage(error.to_string()))?;
        Ok(StoredVersion {
            version: row.version,
            body: row.body,
            live: row.live,
            source_candidate_id: row.source_candidate_id,
            created_at: row.created_at,
        })
    }

    pub async fn versions(&self, target: &EvolutionTarget) -> Result<Vec<StoredVersion>> {
        let rows = self
            .store
            .list_evolution_versions(target.kind.as_str(), &target.name)
            .await
            .map_err(|error| EvolutionError::Storage(error.to_string()))?;
        Ok(rows
            .into_iter()
            .map(|row| StoredVersion {
                version: row.version,
                body: row.body,
                live: row.live,
                source_candidate_id: row.source_candidate_id,
                created_at: row.created_at,
            })
            .collect())
    }

    pub async fn live_version(&self, target: &EvolutionTarget) -> Result<Option<StoredVersion>> {
        Ok(self
            .versions(target)
            .await?
            .into_iter()
            .find(|version| version.live))
    }

    pub async fn rollback(&self, target: &EvolutionTarget, version: i64) -> Result<StoredVersion> {
        let row = self
            .store
            .set_evolution_live_version(target.kind.as_str(), &target.name, version)
            .await
            .map_err(|error| EvolutionError::Storage(error.to_string()))?
            .ok_or_else(|| {
                EvolutionError::TargetNotFound(format!(
                    "there is no version {version} of {}",
                    target.key()
                ))
            })?;
        Ok(StoredVersion {
            version: row.version,
            body: row.body,
            live: row.live,
            source_candidate_id: row.source_candidate_id,
            created_at: row.created_at,
        })
    }
}

fn experiment_from_row(
    row: &phoenix_storage_surrealdb::evolution::EvolutionExperimentRow,
) -> ExperimentRecord {
    let kind = TargetKind::parse(&row.target_kind).unwrap_or(TargetKind::Skill);
    ExperimentRecord {
        id: row.id.clone(),
        target: EvolutionTarget::new(kind, row.target_name.clone()),
        status: row.status.clone(),
        stage: row.stage.clone(),
        iteration: row.iteration.max(0) as usize,
        baseline_score: row.baseline_score,
        best_score: row.best_score,
        error: row.error.clone(),
        created_at: row.created_at.clone(),
    }
}

fn candidate_from_row(
    row: &phoenix_storage_surrealdb::evolution::EvolutionCandidateRow,
) -> Result<Candidate> {
    let kind = TargetKind::parse(&row.target_kind).ok_or_else(|| {
        EvolutionError::Storage(format!("unknown target kind `{}`", row.target_kind))
    })?;
    let score = row
        .score_json
        .as_deref()
        .and_then(|json| serde_json::from_str::<FitnessScore>(json).ok());
    let constraints =
        serde_json::from_str::<Vec<ConstraintResult>>(&row.constraints_json).unwrap_or_default();
    Ok(Candidate {
        id: row.id.clone(),
        experiment_id: row.experiment_id.clone(),
        iteration: row.iteration.max(0) as usize,
        target_kind: kind,
        target_name: row.target_name.clone(),
        body: row.body.clone(),
        parent_id: row.parent_id.clone(),
        score,
        composite: row.composite,
        constraints,
        state: CandidateState::parse(&row.state).unwrap_or(CandidateState::Proposed),
        rejection_reason: row.rejection_reason.clone(),
        rationale: row.rationale.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_storage_surrealdb::{SurrealConfig, SurrealRepositories};

    async fn registry() -> CandidateRegistry {
        let repositories =
            SurrealRepositories::open_isolated(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE)
                .await
                .unwrap();
        CandidateRegistry::new(Arc::new(
            repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE),
        ))
    }

    #[tokio::test]
    async fn an_experiment_round_trips_through_the_registry() {
        let registry = registry().await;
        let target = EvolutionTarget::new(TargetKind::Skill, "release");
        let record = registry
            .create_experiment("exp-1", &target, "{}", Some("synthetic"), Some("owner"))
            .await
            .unwrap();
        assert_eq!(record.target, target);
        assert_eq!(record.status, "running");

        registry.set_stage("exp-1", "generating", 1).await.unwrap();
        let record = registry.experiment("exp-1").await.unwrap().unwrap();
        assert_eq!(record.stage, "generating");
        assert_eq!(record.iteration, 1);
    }

    #[tokio::test]
    async fn a_candidate_round_trips_through_the_registry() {
        let registry = registry().await;
        let target = EvolutionTarget::new(TargetKind::Skill, "release");
        registry
            .create_experiment("exp-1", &target, "{}", None, None)
            .await
            .unwrap();
        let mut candidate = Candidate::proposed(
            "cand-1",
            "exp-1",
            0,
            TargetKind::Skill,
            "release",
            "the body",
        );
        candidate.composite = Some(0.75);
        candidate.score = Some(FitnessScore {
            correctness: 0.8,
            procedure_following: 0.7,
            conciseness: 0.6,
            length_penalty: 0.0,
            feedback: "fine".into(),
        });
        registry.store_candidate(&candidate).await.unwrap();

        let stored = registry.candidates("exp-1").await.unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].body, "the body");
        assert_eq!(stored[0].composite, Some(0.75));
        assert_eq!(stored[0].score.as_ref().unwrap().correctness, 0.8);
    }

    #[tokio::test]
    async fn a_version_is_pushed_and_rolled_back() {
        let registry = registry().await;
        let target = EvolutionTarget::new(TargetKind::Skill, "release");
        registry
            .create_experiment("exp-1", &target, "{}", None, None)
            .await
            .unwrap();
        let candidate = Candidate::proposed(
            "cand-1",
            "exp-1",
            0,
            TargetKind::Skill,
            "release",
            "body two",
        );
        registry.store_candidate(&candidate).await.unwrap();
        registry
            .push_version("v-1", &target, "body one", None, Some("initial"))
            .await
            .unwrap();
        let second = registry
            .push_version("v-2", &target, "body two", Some("cand-1"), None)
            .await
            .unwrap();
        assert_eq!(second.version, 2);
        assert!(second.live);

        let live = registry.live_version(&target).await.unwrap().unwrap();
        assert_eq!(live.body, "body two");

        let restored = registry.rollback(&target, 1).await.unwrap();
        assert_eq!(restored.body, "body one");
        assert!(restored.live);

        let versions = registry.versions(&target).await.unwrap();
        assert_eq!(versions.len(), 2);
    }

    #[tokio::test]
    async fn rolling_back_to_a_missing_version_is_refused() {
        let registry = registry().await;
        let target = EvolutionTarget::new(TargetKind::Skill, "release");
        assert!(registry.rollback(&target, 7).await.is_err());
    }

    #[tokio::test]
    async fn a_decision_is_recorded() {
        let registry = registry().await;
        let target = EvolutionTarget::new(TargetKind::Skill, "release");
        registry
            .create_experiment("exp-1", &target, "{}", None, None)
            .await
            .unwrap();
        registry
            .commit_decision(phoenix_storage_surrealdb::EvolutionCommitSpec {
                decision: phoenix_storage_surrealdb::EvolutionDecisionSpec {
                    id: "dec-1".into(),
                    experiment_id: "exp-1".into(),
                    candidate_id: Some("cand-1".into()),
                    decision: "approved".into(),
                    reason: Some("it improved".into()),
                    decided_by: Some("operator".into()),
                    actor_role: Some("operator".into()),
                    baseline_version: Some(0),
                    candidate_digest: Some("digest".into()),
                },
                version_change: None,
                candidate: None,
                expected_live_version: None,
            })
            .await
            .unwrap();
        let decisions = registry.decisions("exp-1").await.unwrap();
        assert_eq!(decisions.len(), 1);
        assert_eq!(decisions[0].decision, "approved");
        assert_eq!(decisions[0].decided_by.as_deref(), Some("operator"));
        assert_eq!(decisions[0].baseline_version, Some(0));
    }

    #[tokio::test]
    async fn examples_and_traces_are_stored() {
        let registry = registry().await;
        let target = EvolutionTarget::new(TargetKind::Skill, "release");
        registry
            .create_experiment("exp-1", &target, "{}", None, None)
            .await
            .unwrap();
        registry
            .store_examples(
                "exp-1",
                "default",
                &[(
                    "ex-1".into(),
                    "train".into(),
                    "synthetic".into(),
                    "task".into(),
                    "rubric".into(),
                )],
            )
            .await
            .unwrap();
        registry
            .store_traces(
                "exp-1",
                None,
                &[(
                    "trace-1".into(),
                    Some("ex-1".into()),
                    false,
                    0.1,
                    5,
                    "{}".into(),
                )],
            )
            .await
            .unwrap();
        let stored = registry
            .store
            .list_evolution_examples("exp-1")
            .await
            .unwrap();
        assert_eq!(stored.len(), 1);
        let traces = registry
            .store
            .list_evolution_traces("exp-1", 10)
            .await
            .unwrap();
        assert_eq!(traces.len(), 1);
    }

    #[tokio::test]
    async fn a_candidate_state_can_be_moved_forward() {
        let registry = registry().await;
        let target = EvolutionTarget::new(TargetKind::Skill, "release");
        registry
            .create_experiment("exp-1", &target, "{}", None, None)
            .await
            .unwrap();
        let candidate =
            Candidate::proposed("cand-1", "exp-1", 0, TargetKind::Skill, "release", "body");
        registry.store_candidate(&candidate).await.unwrap();
        registry
            .set_candidate_state("cand-1", CandidateState::Approved, Some(0.9), None)
            .await
            .unwrap();
        let stored = registry.candidates("exp-1").await.unwrap();
        assert_eq!(stored[0].state, CandidateState::Approved);
        assert_eq!(stored[0].composite, Some(0.9));
    }

    #[tokio::test]
    async fn an_experiment_survives_a_restart() {
        let target = EvolutionTarget::new(TargetKind::Skill, "release");
        // One isolated external database, reused across the simulated restart.
        let config = SurrealConfig::isolated_for_tests().unwrap();
        {
            let repositories =
                SurrealRepositories::open(&config, phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE)
                    .await
                    .unwrap();
            let registry = CandidateRegistry::new(Arc::new(
                repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE),
            ));
            registry
                .create_experiment("exp-1", &target, "{}", None, None)
                .await
                .unwrap();
            registry
                .push_version("v-1", &target, "body one", None, None)
                .await
                .unwrap();
            drop(registry);
            repositories.engine.shutdown().await.unwrap();
        }
        let repositories =
            SurrealRepositories::open(&config, phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE)
                .await
                .unwrap();
        let registry = CandidateRegistry::new(Arc::new(
            repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE),
        ));
        let record = registry.experiment("exp-1").await.unwrap().unwrap();
        assert_eq!(record.target.name, "release");
        let versions = registry.versions(&target).await.unwrap();
        assert_eq!(versions.len(), 1);
        assert_eq!(versions[0].body, "body one");
        repositories.engine.shutdown().await.unwrap();
    }
}
