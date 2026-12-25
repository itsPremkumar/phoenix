use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use phoenix_models::ModelRouter;
use phoenix_security::identity::Role;
use phoenix_storage_surrealdb::{
    EvolutionCandidateTransition, EvolutionCommitSpec, EvolutionDecisionSpec,
    EvolutionVersionChange,
};
use tokio::sync::OwnedSemaphorePermit;

use crate::candidate::{candidate_digest, select_best, Candidate, CandidateState};
use crate::config::{EvolutionConfig, EvolutionTarget, TargetKind};
use crate::dataset::{DatasetSource, EvalDataset};
use crate::engine::{build_dataset, EvolutionEngine, EvolutionOutcome, EvolutionStage};
use crate::error::{EvolutionError, Result};
use crate::promotion::PromotionGate;
use crate::registry::{CandidateRegistry, DecisionRecord, ExperimentRecord, StoredVersion};
use crate::scheduler::{EvolutionScheduler, JobHandle, JobState};
use crate::skill;

/// The authenticated reviewer recorded on an evolution decision.
///
/// The API boundary builds this from the request principal; the decision
/// endpoints never accept an actor from the request body. `role` is the RBAC
/// role the permission check ran against, so the audit record states both who
/// decided and with what authority.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DecisionActor {
    /// Stable id of the authenticated user or service.
    pub id: String,
    /// RBAC role the actor acted with.
    pub role: Role,
}

impl DecisionActor {
    pub fn new(id: impl Into<String>, role: Role) -> Self {
        Self {
            id: id.into(),
            role,
        }
    }

    /// The OS-local CLI operator: trusted local access, no HTTP principal.
    pub fn local_operator() -> Self {
        Self::new("local-operator", Role::Owner)
    }
}

/// The live version number of a target, or 0 when nothing is live yet.
fn live_version(versions: &[StoredVersion]) -> i64 {
    versions
        .iter()
        .find(|version| version.live)
        .map(|version| version.version)
        .unwrap_or(0)
}

/// Refuse a decision made against a baseline that is no longer live.
fn require_expected_baseline(expected: Option<i64>, actual: i64) -> Result<()> {
    match expected {
        Some(expected) if expected != actual => {
            Err(EvolutionError::StaleBaseline { expected, actual })
        }
        _ => Ok(()),
    }
}

/// Refuse a decision made about candidate content that has since changed.
fn require_expected_digest(expected: Option<&str>, actual: &str) -> Result<()> {
    match expected {
        Some(expected) if expected != actual => Err(EvolutionError::DecisionConflict(
            "the candidate content changed since it was read; re-read and review it again".into(),
        )),
        _ => Ok(()),
    }
}

/// The stored baseline score, or a typed refusal instead of a silent zero.
///
/// A candidate score is only meaningful relative to the run that produced it.
/// An experiment with no recorded baseline cannot prove an improvement, so
/// approval and promotion fail closed instead of comparing against `0.0`.
fn require_baseline_score(experiment: &ExperimentRecord) -> Result<f64> {
    experiment.baseline_score.ok_or_else(|| {
        EvolutionError::PolicyViolation(format!(
            "the experiment {} has no baseline score; re-run it or restore its baseline before \
             approving or promoting a candidate",
            experiment.id
        ))
    })
}

/// Refuse a promotion whose stored candidate no longer matches the content the
/// approval decision recorded.
///
/// The approval is the reviewer's evidence that one specific candidate content
/// was inspected. Recomputing the digest from the stored row and comparing it
/// with the latest approval of that candidate closes the window between the
/// review and the promotion.
fn require_approved_digest(
    decisions: &[DecisionRecord],
    candidate_id: &str,
    actual: &str,
) -> Result<()> {
    let approval = decisions
        .iter()
        .rev()
        .find(|decision| {
            decision.decision == "approved"
                && decision.candidate_id.as_deref() == Some(candidate_id)
        })
        .ok_or_else(|| {
            EvolutionError::DecisionConflict(format!(
                "the candidate {candidate_id} has no recorded approval; approve it before \
                 promoting"
            ))
        })?;
    let expected = approval.candidate_digest.as_deref().ok_or_else(|| {
        EvolutionError::DecisionConflict(format!(
            "the approval of the candidate {candidate_id} recorded no digest; approve it again"
        ))
    })?;
    require_expected_digest(Some(expected), actual)
}

/// SHA-256 of a version body, recorded when a revert restores it.
fn content_digest(body: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(body.as_bytes()))
}

#[derive(Debug, Clone, PartialEq)]
pub struct PromotionResult {
    pub candidate_id: String,
    pub target: EvolutionTarget,
    pub version: i64,
    pub decided_by: String,
    /// Digest of the exact candidate content the decision was made about.
    pub candidate_digest: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ApprovalResult {
    pub candidate_id: String,
    pub decided_by: String,
    /// Digest of the exact candidate content the decision was made about.
    pub candidate_digest: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RollbackResult {
    pub target: EvolutionTarget,
    pub version: i64,
    pub decided_by: String,
}

/// Outcome of a reviewer rejection.
#[derive(Debug, Clone, PartialEq)]
pub struct RejectionResult {
    pub candidate_id: String,
    pub decided_by: String,
    /// Digest of the exact candidate content the decision was made about.
    pub candidate_digest: String,
}

/// Real counts for the generations surface. Every field is read from the
/// registry or the scheduler; no placeholder numbers are invented.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct GenerationsSummary {
    pub active_candidates: usize,
    pub promoted_variants: usize,
    pub running_jobs: usize,
    pub max_concurrent_jobs: usize,
}

static SCHEDULERS: OnceLock<Mutex<HashMap<usize, Arc<EvolutionScheduler>>>> = OnceLock::new();

/// Process-wide scheduler for a configured concurrency limit. API handlers
/// construct short-lived services, so the scheduler must outlive them to
/// actually bound concurrent evolution runs.
pub fn shared_scheduler(config: &EvolutionConfig) -> Arc<EvolutionScheduler> {
    let limit = config.max_concurrent_jobs.max(1);
    let schedulers = SCHEDULERS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut schedulers = schedulers
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    schedulers
        .entry(limit)
        .or_insert_with(|| Arc::new(EvolutionScheduler::new(limit)))
        .clone()
}

/// Owns one bounded job slot and always records a terminal state, including
/// on cancellation or an early error return.
struct RunningJob {
    scheduler: Arc<EvolutionScheduler>,
    id: String,
    target: String,
    /// Held for its RAII effect: the job handle is released on drop.
    _handle: JobHandle,
    /// Held for its RAII effect: the concurrency slot is released on drop.
    _permit: OwnedSemaphorePermit,
    finished: bool,
}

impl RunningJob {
    fn finish(&mut self, state: JobState, error: Option<String>) {
        if self.finished {
            return;
        }
        self.finished = true;
        self.scheduler.finish(&self.id, &self.target, state, error);
    }
}

impl Drop for RunningJob {
    fn drop(&mut self) {
        if !self.finished {
            self.finish(
                JobState::Failed,
                Some("the evolution job ended without a recorded outcome".into()),
            );
        }
    }
}

#[derive(Clone)]
pub struct EvolutionService {
    registry: CandidateRegistry,
    config: EvolutionConfig,
    router: Option<ModelRouter>,
    generator: Option<Arc<dyn crate::generator::CandidateSource>>,
    base_bundle: Option<crate::bundles::Bundle>,
    scheduler: Arc<EvolutionScheduler>,
}

impl EvolutionService {
    pub fn new(
        registry: CandidateRegistry,
        config: EvolutionConfig,
        router: Option<ModelRouter>,
    ) -> Self {
        Self {
            scheduler: shared_scheduler(&config),
            registry,
            config,
            router,
            generator: None,
            base_bundle: None,
        }
    }

    /// Inject a scheduler (used by embedders and tests to isolate job state).
    pub fn with_scheduler(mut self, scheduler: Arc<EvolutionScheduler>) -> Self {
        self.scheduler = scheduler;
        self
    }

    pub fn scheduler(&self) -> Arc<EvolutionScheduler> {
        self.scheduler.clone()
    }

    pub fn with_base_bundle(mut self, bundle: crate::bundles::Bundle) -> Self {
        self.base_bundle = Some(bundle);
        self
    }

    pub fn base_bundle(&self) -> Option<&crate::bundles::Bundle> {
        self.base_bundle.as_ref()
    }

    pub fn with_generator(mut self, generator: Arc<dyn crate::generator::CandidateSource>) -> Self {
        self.generator = Some(generator);
        self
    }

    pub fn config(&self) -> &EvolutionConfig {
        &self.config
    }

    pub fn registry(&self) -> &CandidateRegistry {
        &self.registry
    }

    pub fn with_iterations(mut self, iterations: usize) -> Self {
        self.config.iterations = iterations.clamp(1, 1_000);
        self
    }

    pub fn with_population_size(mut self, population_size: usize) -> Self {
        self.config.population_size = population_size.clamp(1, 64);
        self
    }

    /// Start a run through the bounded scheduler. The semaphore slot is held
    /// for the whole run and a terminal job state is always journaled.
    pub async fn start(
        &self,
        target: &EvolutionTarget,
        baseline: &str,
        source: DatasetSource,
        golden: Option<&str>,
        generated: Vec<crate::dataset::EvalExample>,
        experiment_id: &str,
    ) -> Result<EvolutionOutcome> {
        let mut job = self.begin_job(target, experiment_id)?;
        let result = self
            .start_inner(target, baseline, source, golden, generated, experiment_id)
            .await;
        let (state, error) = match &result {
            Ok(outcome) if outcome.stage == EvolutionStage::Failed => {
                (JobState::Failed, outcome.error.clone())
            }
            Ok(_) => (JobState::Completed, None),
            Err(EvolutionError::Cancelled) => (JobState::Cancelled, None),
            Err(error) => (JobState::Failed, Some(error.to_string())),
        };
        job.finish(state, error);
        result
    }

    fn begin_job(&self, target: &EvolutionTarget, experiment_id: &str) -> Result<RunningJob> {
        self.config
            .validate()
            .map_err(|error| EvolutionError::Config(error.to_string()))?;
        let permit = self.scheduler.try_acquire()?;
        let id = experiment_id.to_string();
        let job_target = target.key();
        let handle = self.scheduler.claim(&id, &job_target)?;
        Ok(RunningJob {
            scheduler: self.scheduler.clone(),
            id,
            target: job_target,
            _handle: handle,
            _permit: permit,
            finished: false,
        })
    }

    async fn start_inner(
        &self,
        target: &EvolutionTarget,
        baseline: &str,
        source: DatasetSource,
        golden: Option<&str>,
        generated: Vec<crate::dataset::EvalExample>,
        experiment_id: &str,
    ) -> Result<EvolutionOutcome> {
        self.config
            .validate()
            .map_err(|error| EvolutionError::Config(error.to_string()))?;
        let baseline: String = match &self.base_bundle {
            Some(bundle) => bundle
                .files
                .first()
                .map(|file| file.content.clone())
                .unwrap_or_else(|| baseline.to_string()),
            None => baseline.to_string(),
        };
        let baseline = baseline.as_str();
        let dataset: EvalDataset =
            build_dataset(&self.config, source, baseline, golden, generated)?;
        let config_json = serde_json::to_string(&self.config).unwrap_or_else(|_| "{}".to_string());
        self.registry
            .create_experiment(
                experiment_id,
                target,
                &config_json,
                Some(source.as_str()),
                None,
            )
            .await?;

        let engine = EvolutionEngine::for_text(
            self.config.clone(),
            target.clone(),
            baseline.to_string(),
            self.router.clone(),
        );
        let engine = match &self.generator {
            Some(generator) => engine.with_generator(generator.clone()),
            None => engine,
        };
        let outcome = match engine.run(experiment_id, &dataset).await {
            Ok(outcome) => outcome,
            Err(error) => {
                let _ = self
                    .registry
                    .finish_experiment(
                        experiment_id,
                        "failed",
                        "failed",
                        None,
                        None,
                        Some(&error.to_string()),
                    )
                    .await;
                return Err(error);
            }
        };
        self.persist(experiment_id, &outcome, &dataset).await?;
        Ok(outcome)
    }

    async fn persist(
        &self,
        experiment_id: &str,
        outcome: &EvolutionOutcome,
        dataset: &EvalDataset,
    ) -> Result<()> {
        for candidate in &outcome.candidates {
            self.registry.store_candidate(candidate).await?;
        }

        if let Some(report) = &outcome.baseline_report {
            let metrics =
                serde_json::to_string(&report.metrics).unwrap_or_else(|_| "{}".to_string());
            let body = serde_json::to_string(report).unwrap_or_else(|_| "{}".to_string());
            self.registry
                .store_evaluation(phoenix_storage_surrealdb::EvolutionEvaluationSpec {
                    id: &format!("eval_{experiment_id}_baseline"),
                    experiment_id,
                    candidate_id: None,
                    dataset_name: "default",
                    split: &report.split,
                    examples: i64::try_from(report.examples).unwrap_or(i64::MAX),
                    score: report.score(),
                    metrics_json: &metrics,
                    report_json: Some(&body),
                })
                .await?;
        }

        let examples: Vec<(String, String, String, String, String)> = dataset
            .examples
            .iter()
            .enumerate()
            .map(|(index, example)| {
                let split = if dataset.train.contains(&index) {
                    "train"
                } else if dataset.val.contains(&index) {
                    "val"
                } else {
                    "holdout"
                };
                (
                    example.id.clone(),
                    split.to_string(),
                    example.source.as_str().to_string(),
                    example.task_input.clone(),
                    example.expected_behavior.clone(),
                )
            })
            .collect();
        self.registry
            .store_examples(experiment_id, "default", &examples)
            .await?;

        if let Some(report) = &outcome.baseline_report {
            let traces: Vec<(String, Option<String>, bool, f64, u64, String)> = report
                .traces
                .iter()
                .map(|trace| {
                    (
                        format!("trace_{experiment_id}_{}", trace.example_id),
                        Some(trace.example_id.clone()),
                        trace.success,
                        trace.score,
                        trace.duration_ms,
                        serde_json::to_string(trace).unwrap_or_else(|_| "{}".to_string()),
                    )
                })
                .collect();
            self.registry
                .store_traces(experiment_id, None, &traces)
                .await?;
        }

        self.registry
            .finish_experiment(
                experiment_id,
                "completed",
                outcome.stage.as_str(),
                Some(outcome.baseline_score),
                outcome.best_score,
                outcome.error.as_deref(),
            )
            .await?;
        Ok(())
    }

    /// Approve a candidate and record the authenticated reviewer.
    ///
    /// `expected_version` is the live version the caller observed; when it is
    /// supplied and the target moved, nothing is written and a typed
    /// [`EvolutionError::StaleBaseline`] is returned.
    pub async fn approve(
        &self,
        experiment_id: &str,
        candidate_id: Option<&str>,
        actor: &DecisionActor,
        reason: Option<&str>,
        expected_version: Option<i64>,
        expected_digest: Option<&str>,
    ) -> Result<ApprovalResult> {
        let experiment = self.experiment(experiment_id).await?;
        let candidates = self.registry.candidates(experiment_id).await?;
        if candidates.is_empty() {
            return Err(EvolutionError::TargetNotFound(format!(
                "the experiment {experiment_id} produced no candidates"
            )));
        }
        let chosen: &Candidate = match candidate_id {
            Some(id) => candidates
                .iter()
                .find(|candidate| candidate.id == id)
                .ok_or_else(|| {
                    EvolutionError::TargetNotFound(format!("the candidate {id} does not exist"))
                })?,
            None => select_best(&candidates).ok_or_else(|| {
                EvolutionError::InvalidCandidate(
                    "there is no valid candidate to approve; every candidate was rejected".into(),
                )
            })?,
        };
        if chosen.state == CandidateState::Rejected || !chosen.is_valid() {
            return Err(EvolutionError::InvalidCandidate(format!(
                "the candidate {} was rejected and cannot be approved",
                chosen.id
            )));
        }
        if !matches!(
            chosen.state,
            CandidateState::Proposed
                | CandidateState::Evaluated
                | CandidateState::Selected
                | CandidateState::Approved
        ) {
            return Err(EvolutionError::InvalidTransition(format!(
                "the candidate {} is {} and cannot be approved",
                chosen.id,
                chosen.state.as_str()
            )));
        }
        // Conflict checks come first: a caller that read a stale baseline or
        // digest must get the re-read signal, not a gate verdict about the
        // content it no longer matches.
        let versions = self.registry.versions(&experiment.target).await?;
        let baseline = live_version(&versions);
        require_expected_baseline(expected_version, baseline)?;
        let digest = candidate_digest(chosen);
        require_expected_digest(expected_digest, &digest)?;
        self.require_promotable(&experiment, chosen)?;
        self.registry
            .commit_decision(EvolutionCommitSpec {
                decision: EvolutionDecisionSpec {
                    id: format!("dec_{}", phoenix_core::EventId::new().simple()),
                    experiment_id: experiment_id.to_owned(),
                    candidate_id: Some(chosen.id.clone()),
                    decision: "approved".into(),
                    reason: reason.map(str::to_owned),
                    decided_by: Some(actor.id.clone()),
                    actor_role: Some(actor.role.as_str().into()),
                    baseline_version: Some(baseline),
                    candidate_digest: Some(digest.clone()),
                },
                version_change: None,
                candidate: Some(EvolutionCandidateTransition {
                    candidate_id: chosen.id.clone(),
                    expected_state: chosen.state.as_str().into(),
                    next_state: CandidateState::Approved.as_str().into(),
                    rejection_reason: None,
                }),
                expected_live_version: Some(baseline),
            })
            .await?;
        Ok(ApprovalResult {
            candidate_id: chosen.id.clone(),
            decided_by: actor.id.clone(),
            candidate_digest: digest,
        })
    }

    /// Reject a candidate and record the authenticated reviewer.
    ///
    /// The candidate-state transition, the rejection reason and the decision
    /// audit row commit together, guarded by the live version and the
    /// candidate state the caller observed. A rejected candidate is never
    /// promoted or approved afterwards.
    pub async fn reject(
        &self,
        experiment_id: &str,
        candidate_id: Option<&str>,
        actor: &DecisionActor,
        reason: Option<&str>,
        expected_version: Option<i64>,
        expected_digest: Option<&str>,
    ) -> Result<RejectionResult> {
        let experiment = self.experiment(experiment_id).await?;
        let candidates = self.registry.candidates(experiment_id).await?;
        if candidates.is_empty() {
            return Err(EvolutionError::TargetNotFound(format!(
                "the experiment {experiment_id} produced no candidates"
            )));
        }
        let chosen: &Candidate = match candidate_id {
            Some(id) => candidates
                .iter()
                .find(|candidate| candidate.id == id)
                .ok_or_else(|| {
                    EvolutionError::TargetNotFound(format!("the candidate {id} does not exist"))
                })?,
            None => select_best(&candidates).ok_or_else(|| {
                EvolutionError::InvalidCandidate(
                    "there is no valid candidate to reject; every candidate was rejected".into(),
                )
            })?,
        };
        if matches!(
            chosen.state,
            CandidateState::Rejected | CandidateState::Promoted | CandidateState::RolledBack
        ) {
            return Err(EvolutionError::InvalidTransition(format!(
                "the candidate {} is {} and cannot be rejected",
                chosen.id,
                chosen.state.as_str()
            )));
        }
        let versions = self.registry.versions(&experiment.target).await?;
        let baseline = live_version(&versions);
        require_expected_baseline(expected_version, baseline)?;
        let digest = candidate_digest(chosen);
        require_expected_digest(expected_digest, &digest)?;
        self.registry
            .commit_decision(EvolutionCommitSpec {
                decision: EvolutionDecisionSpec {
                    id: format!("dec_{}", phoenix_core::EventId::new().simple()),
                    experiment_id: experiment_id.to_owned(),
                    candidate_id: Some(chosen.id.clone()),
                    decision: "rejected".into(),
                    reason: reason.map(str::to_owned),
                    decided_by: Some(actor.id.clone()),
                    actor_role: Some(actor.role.as_str().into()),
                    baseline_version: Some(baseline),
                    candidate_digest: Some(digest.clone()),
                },
                version_change: None,
                candidate: Some(EvolutionCandidateTransition {
                    candidate_id: chosen.id.clone(),
                    expected_state: chosen.state.as_str().into(),
                    next_state: CandidateState::Rejected.as_str().into(),
                    rejection_reason: reason.map(str::to_owned),
                }),
                expected_live_version: Some(baseline),
            })
            .await?;
        Ok(RejectionResult {
            candidate_id: chosen.id.clone(),
            decided_by: actor.id.clone(),
            candidate_digest: digest,
        })
    }

    /// Promote an approved candidate in one compare-and-set commit.
    ///
    /// The live version observed here is the expected baseline: the version
    /// pointer, the decision audit row and the candidate state all commit
    /// together, or nothing does. A concurrent promotion is retried and then
    /// refused with [`EvolutionError::StaleBaseline`] / a decision conflict, so
    /// exactly one promotion can win a baseline.
    pub async fn promote(
        &self,
        experiment_id: &str,
        candidate_id: Option<&str>,
        actor: &DecisionActor,
        reason: Option<&str>,
        expected_version: Option<i64>,
        expected_digest: Option<&str>,
    ) -> Result<PromotionResult> {
        let experiment = self.experiment(experiment_id).await?;
        let candidates = self.registry.candidates(experiment_id).await?;
        let chosen: Candidate = match candidate_id {
            Some(id) => candidates
                .iter()
                .find(|candidate| candidate.id == id)
                .cloned()
                .ok_or_else(|| {
                    EvolutionError::TargetNotFound(format!("the candidate {id} does not exist"))
                })?,
            None => candidates
                .iter()
                .find(|candidate| candidate.state == CandidateState::Approved)
                .cloned()
                .or_else(|| select_best(&candidates).cloned())
                .ok_or_else(|| {
                    EvolutionError::InvalidCandidate("there is no candidate to promote".into())
                })?,
        };
        if chosen.state != CandidateState::Approved {
            return Err(EvolutionError::InvalidTransition(format!(
                "the candidate {} must be approved before it can be promoted",
                chosen.id
            )));
        }
        if !chosen.is_valid() {
            return Err(EvolutionError::Constraint {
                constraint: "constraints".into(),
                message: "the candidate failed a constraint and cannot be promoted".into(),
            });
        }

        self.require_promotable(&experiment, &chosen)?;

        let body = match chosen.target_kind {
            TargetKind::Skill => {
                let document = skill::find_skill(&chosen.target_name, None)?;
                document.reassemble(&chosen.body)
            }
            _ => chosen.body.clone(),
        };
        let versions = self.registry.versions(&experiment.target).await?;
        let baseline = live_version(&versions);
        require_expected_baseline(expected_version, baseline)?;
        let digest = candidate_digest(&chosen);
        require_expected_digest(expected_digest, &digest)?;
        // Even when the caller supplies no digest, the stored content must
        // match what the approval decision actually reviewed.
        let decisions = self.registry.decisions(experiment_id).await?;
        require_approved_digest(&decisions, &chosen.id, &digest)?;
        let outcome = self
            .registry
            .commit_decision(EvolutionCommitSpec {
                decision: EvolutionDecisionSpec {
                    id: format!("dec_{}", phoenix_core::EventId::new().simple()),
                    experiment_id: experiment_id.to_owned(),
                    candidate_id: Some(chosen.id.clone()),
                    decision: "promoted".into(),
                    reason: reason.map(str::to_owned),
                    decided_by: Some(actor.id.clone()),
                    actor_role: Some(actor.role.as_str().into()),
                    baseline_version: Some(baseline),
                    candidate_digest: Some(digest.clone()),
                },
                version_change: Some(EvolutionVersionChange::Publish {
                    id: format!("ver_{}", phoenix_core::EventId::new().simple()),
                    target_kind: experiment.target.kind.as_str().into(),
                    target_name: experiment.target.name.clone(),
                    body,
                    note: reason.map(str::to_owned),
                }),
                candidate: Some(EvolutionCandidateTransition {
                    candidate_id: chosen.id.clone(),
                    expected_state: chosen.state.as_str().into(),
                    next_state: CandidateState::Promoted.as_str().into(),
                    rejection_reason: None,
                }),
                expected_live_version: Some(baseline),
            })
            .await?;
        let version = outcome.version.ok_or_else(|| {
            EvolutionError::Storage("the promotion committed without a version row".into())
        })?;
        tracing::info!(
            experiment = experiment_id,
            candidate = %chosen.id,
            target = %experiment.target.key(),
            version = version.version,
            baseline,
            decided_by = %actor.id,
            role = actor.role.as_str(),
            "promoted a candidate"
        );
        Ok(PromotionResult {
            candidate_id: chosen.id,
            target: experiment.target,
            version: version.version,
            decided_by: actor.id.clone(),
            candidate_digest: digest,
        })
    }

    /// Restore an earlier live version and record the authenticated reviewer.
    ///
    /// The pointer move and the decision row commit together, guarded by the
    /// live version observed when the request was read.
    pub async fn rollback(
        &self,
        experiment_id: &str,
        version: Option<i64>,
        actor: &DecisionActor,
        reason: Option<&str>,
    ) -> Result<RollbackResult> {
        let experiment = self.experiment(experiment_id).await?;
        let versions = self.registry.versions(&experiment.target).await?;
        let baseline = live_version(&versions);
        let version = match version {
            Some(version) => version,
            None => match versions.iter().position(|entry| entry.live) {
                Some(index) if index > 0 => versions
                    .get(index - 1)
                    .map(|entry| entry.version)
                    .ok_or_else(|| {
                        EvolutionError::InvalidTransition(
                            "there is no earlier version to roll back to".into(),
                        )
                    })?,
                _ => {
                    return Err(EvolutionError::InvalidTransition(
                        "there is no earlier version to roll back to".into(),
                    ))
                }
            },
        };
        let restored = versions
            .iter()
            .find(|entry| entry.version == version)
            .ok_or_else(|| {
                EvolutionError::TargetNotFound(format!(
                    "there is no version {version} of {}",
                    experiment.target.key()
                ))
            })?;
        let digest = content_digest(&restored.body);
        let outcome = self
            .registry
            .commit_decision(EvolutionCommitSpec {
                decision: EvolutionDecisionSpec {
                    id: format!("dec_{}", phoenix_core::EventId::new().simple()),
                    experiment_id: experiment_id.to_owned(),
                    candidate_id: restored.source_candidate_id.clone(),
                    decision: "rolled_back".into(),
                    reason: reason.map(str::to_owned),
                    decided_by: Some(actor.id.clone()),
                    actor_role: Some(actor.role.as_str().into()),
                    baseline_version: Some(baseline),
                    candidate_digest: Some(digest),
                },
                version_change: Some(EvolutionVersionChange::Activate {
                    target_kind: experiment.target.kind.as_str().into(),
                    target_name: experiment.target.name.clone(),
                    version,
                }),
                candidate: None,
                expected_live_version: Some(baseline),
            })
            .await?;
        let restored = outcome.version.ok_or_else(|| {
            EvolutionError::Storage("the revert committed without a version row".into())
        })?;
        tracing::info!(
            experiment = experiment_id,
            target = %experiment.target.key(),
            version = restored.version,
            baseline,
            decided_by = %actor.id,
            role = actor.role.as_str(),
            "restored an earlier version"
        );
        Ok(RollbackResult {
            target: experiment.target,
            version: restored.version,
            decided_by: actor.id.clone(),
        })
    }

    /// The experiment or a typed not-found error.
    async fn experiment(&self, experiment_id: &str) -> Result<crate::registry::ExperimentRecord> {
        self.registry
            .experiment(experiment_id)
            .await?
            .ok_or_else(|| {
                EvolutionError::TargetNotFound(format!(
                    "the experiment {experiment_id} does not exist"
                ))
            })
    }

    /// Run the promotion gate over a candidate and its experiment, refusing
    /// with the gate's own reason when it does not pass. Approval and
    /// promotion share this one path so a reviewer cannot approve what the
    /// promotion would later refuse.
    fn require_promotable(
        &self,
        experiment: &ExperimentRecord,
        candidate: &Candidate,
    ) -> Result<()> {
        let baseline_score = require_baseline_score(experiment)?;
        let decision = PromotionGate::new(self.config.clone()).evaluate(
            candidate,
            baseline_score,
            candidate.score(),
        );
        if decision.approved {
            Ok(())
        } else {
            Err(EvolutionError::InvalidCandidate(decision.reason))
        }
    }

    /// Count real candidates and promotions from the registry, bounded by an
    /// explicit experiment limit. Used by the plugin generations surface
    /// instead of hard-coded zeros.
    pub async fn generations_summary(&self, experiment_limit: usize) -> Result<GenerationsSummary> {
        let experiments = self
            .registry
            .store()
            .list_evolution_experiments(None, None, experiment_limit.clamp(1, 200))
            .await
            .map_err(|error| EvolutionError::Storage(error.to_string()))?;
        let mut active_candidates = 0usize;
        let mut promoted_variants = 0usize;
        for experiment in experiments {
            for candidate in self.registry.candidates(&experiment.id).await? {
                match candidate.state {
                    CandidateState::Proposed
                    | CandidateState::Evaluated
                    | CandidateState::Selected
                    | CandidateState::Approved => active_candidates += 1,
                    CandidateState::Promoted => promoted_variants += 1,
                    CandidateState::Rejected
                    | CandidateState::Superseded
                    | CandidateState::RolledBack => {}
                }
            }
        }
        Ok(GenerationsSummary {
            active_candidates,
            promoted_variants,
            running_jobs: self.scheduler.running(),
            max_concurrent_jobs: self.scheduler.max_concurrent(),
        })
    }

    pub async fn stage(&self, experiment_id: &str) -> Result<Option<EvolutionStage>> {
        Ok(self
            .registry
            .experiment(experiment_id)
            .await?
            .and_then(|experiment| match experiment.stage.as_str() {
                "starting" => Some(EvolutionStage::Starting),
                "building_dataset" => Some(EvolutionStage::BuildingDataset),
                "evaluating_baseline" => Some(EvolutionStage::EvaluatingBaseline),
                "reflecting" => Some(EvolutionStage::Reflecting),
                "generating" => Some(EvolutionStage::Generating),
                "evaluating" => Some(EvolutionStage::Evaluating),
                "selecting" => Some(EvolutionStage::Selecting),
                "awaiting_approval" => Some(EvolutionStage::AwaitingApproval),
                "completed" => Some(EvolutionStage::Completed),
                "failed" => Some(EvolutionStage::Failed),
                _ => None,
            }))
    }
}

pub fn service_for(
    store: Arc<phoenix_storage_surrealdb::Store>,
    config: EvolutionConfig,
    router: Option<ModelRouter>,
) -> EvolutionService {
    EvolutionService::new(CandidateRegistry::new(store), config, router)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_run_is_refused_when_the_configured_job_slots_are_held() {
        let registry = isolated_registry().await;
        let config = EvolutionConfig {
            max_concurrent_jobs: 1,
            ..EvolutionConfig::default()
        };
        let service = EvolutionService::new(registry, config, None);
        let _slot = service.scheduler().try_acquire().unwrap();
        let target = EvolutionTarget::new(TargetKind::Prompt, "bounded");
        let error = service
            .start(
                &target,
                "the baseline",
                DatasetSource::Synthetic,
                None,
                Vec::new(),
                "exp-bounded",
            )
            .await
            .unwrap_err();
        assert!(matches!(error, EvolutionError::BudgetExhausted(_)));
        assert_eq!(service.scheduler().running(), 0);
    }

    #[tokio::test]
    async fn generations_summary_reports_registry_counts() {
        let registry = isolated_registry().await;
        let target = EvolutionTarget::new(TargetKind::Prompt, "summary");
        registry
            .create_experiment("exp-1", &target, "{}", None, None)
            .await
            .unwrap();
        for id in ["cand-active", "cand-promoted", "cand-rejected"] {
            let mut candidate =
                Candidate::proposed(id, "exp-1", 0, TargetKind::Prompt, "summary", "a body");
            if id == "cand-rejected" {
                candidate.state = CandidateState::Rejected;
            }
            if id == "cand-promoted" {
                candidate.state = CandidateState::Promoted;
            }
            registry.store_candidate(&candidate).await.unwrap();
        }
        let config = EvolutionConfig {
            max_concurrent_jobs: 2,
            ..EvolutionConfig::default()
        };
        let service = EvolutionService::new(registry, config, None);
        let summary = service.generations_summary(10).await.unwrap();
        assert_eq!(summary.active_candidates, 1);
        assert_eq!(summary.promoted_variants, 1);
        assert_eq!(summary.running_jobs, 0);
        assert_eq!(summary.max_concurrent_jobs, 2);
    }

    /// One isolated database on the external SurrealDB test service.
    async fn isolated_registry() -> CandidateRegistry {
        let repositories = phoenix_storage_surrealdb::SurrealRepositories::open_isolated(
            phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
        )
        .await
        .unwrap();
        CandidateRegistry::new(Arc::new(
            repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE),
        ))
    }

    fn actor() -> DecisionActor {
        DecisionActor::new("usr_reviewer", Role::Operator)
    }

    async fn approved_candidate(
        registry: &CandidateRegistry,
        experiment_id: &str,
        target: &EvolutionTarget,
        candidate_id: &str,
    ) {
        registry
            .create_experiment(experiment_id, target, "{}", None, None)
            .await
            .unwrap();
        // A finished run always stores its baseline; the gate needs one.
        registry
            .finish_experiment(
                experiment_id,
                "completed",
                "completed",
                Some(0.5),
                Some(0.9),
                None,
            )
            .await
            .unwrap();
        let mut candidate = Candidate::proposed(
            candidate_id,
            experiment_id,
            0,
            target.kind,
            target.name.clone(),
            "the candidate body",
        );
        candidate.composite = Some(0.9);
        candidate.state = CandidateState::Approved;
        registry.store_candidate(&candidate).await.unwrap();
    }

    /// Record the approval a promote would have received from `approve`,
    /// without going through the service (used only by fixtures that start
    /// from an already-approved row).
    async fn record_approval(
        registry: &CandidateRegistry,
        experiment_id: &str,
        candidate: &Candidate,
    ) {
        registry
            .commit_decision(EvolutionCommitSpec {
                decision: EvolutionDecisionSpec {
                    id: format!("dec_fixture_{}", candidate.id),
                    experiment_id: experiment_id.to_owned(),
                    candidate_id: Some(candidate.id.clone()),
                    decision: "approved".into(),
                    reason: Some("fixture approval".into()),
                    decided_by: Some("usr_fixture".into()),
                    actor_role: Some(Role::Operator.as_str().into()),
                    baseline_version: Some(0),
                    candidate_digest: Some(candidate_digest(candidate)),
                },
                version_change: None,
                candidate: None,
                expected_live_version: None,
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn a_stale_baseline_is_refused_and_writes_nothing() {
        let registry = isolated_registry().await;
        let target = EvolutionTarget::new(TargetKind::Prompt, "stale");
        approved_candidate(&registry, "exp-stale", &target, "cand-stale").await;
        registry
            .push_version("ver-1", &target, "one", None, None)
            .await
            .unwrap();
        let service = EvolutionService::new(registry.clone(), EvolutionConfig::default(), None);

        let error = service
            .promote(
                "exp-stale",
                Some("cand-stale"),
                &actor(),
                None,
                Some(0),
                None,
            )
            .await
            .unwrap_err();
        assert!(
            matches!(
                error,
                EvolutionError::StaleBaseline {
                    expected: 0,
                    actual: 1
                }
            ),
            "{error}"
        );
        assert_eq!(registry.versions(&target).await.unwrap().len(), 1);
        assert!(registry.decisions("exp-stale").await.unwrap().is_empty());
        assert_eq!(
            registry.candidates("exp-stale").await.unwrap()[0].state,
            CandidateState::Approved
        );
    }

    #[tokio::test]
    async fn concurrent_promotions_admit_one_winner() {
        let registry = isolated_registry().await;
        let target = EvolutionTarget::new(TargetKind::Prompt, "race");
        approved_candidate(&registry, "exp-race", &target, "cand-a").await;
        let mut second = Candidate::proposed(
            "cand-b",
            "exp-race",
            0,
            TargetKind::Prompt,
            "race",
            "the second body",
        );
        second.composite = Some(0.8);
        second.state = CandidateState::Approved;
        registry.store_candidate(&second).await.unwrap();
        registry
            .push_version("ver-1", &target, "one", None, None)
            .await
            .unwrap();
        for candidate in registry.candidates("exp-race").await.unwrap() {
            record_approval(&registry, "exp-race", &candidate).await;
        }
        let service = EvolutionService::new(registry.clone(), EvolutionConfig::default(), None);

        let actor = actor();
        let (left, right) = tokio::join!(
            service.promote("exp-race", Some("cand-a"), &actor, None, Some(1), None),
            service.promote("exp-race", Some("cand-b"), &actor, None, Some(1), None),
        );
        let winners = [&left, &right]
            .iter()
            .filter(|result| result.is_ok())
            .count();
        assert_eq!(winners, 1, "left: {left:?}, right: {right:?}");
        let loser = if left.is_err() { &left } else { &right };
        assert!(
            matches!(
                loser,
                Err(EvolutionError::StaleBaseline { .. })
                    | Err(EvolutionError::DecisionConflict(_))
            ),
            "{loser:?}"
        );
        let versions = registry.versions(&target).await.unwrap();
        assert_eq!(versions.len(), 2, "exactly one version was published");
        assert_eq!(versions.iter().filter(|row| row.live).count(), 1);
        let decisions = registry.decisions("exp-race").await.unwrap();
        assert_eq!(
            decisions
                .iter()
                .filter(|decision| decision.decision == "promoted")
                .count(),
            1
        );
        let states: Vec<CandidateState> = registry
            .candidates("exp-race")
            .await
            .unwrap()
            .into_iter()
            .map(|candidate| candidate.state)
            .collect();
        assert_eq!(
            states
                .iter()
                .filter(|state| **state == CandidateState::Promoted)
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn a_missing_baseline_is_an_error_not_zero() {
        let registry = isolated_registry().await;
        let target = EvolutionTarget::new(TargetKind::Prompt, "no-baseline");
        registry
            .create_experiment("exp-no-baseline", &target, "{}", None, None)
            .await
            .unwrap();
        let mut candidate = Candidate::proposed(
            "cand-no-baseline",
            "exp-no-baseline",
            0,
            TargetKind::Prompt,
            "no-baseline",
            "the candidate body",
        );
        candidate.composite = Some(0.9);
        candidate.state = CandidateState::Approved;
        registry.store_candidate(&candidate).await.unwrap();
        let service = EvolutionService::new(registry.clone(), EvolutionConfig::default(), None);

        let error = service
            .promote(
                "exp-no-baseline",
                Some("cand-no-baseline"),
                &actor(),
                None,
                None,
                None,
            )
            .await
            .unwrap_err();
        assert!(
            matches!(error, EvolutionError::PolicyViolation(_)),
            "{error}"
        );
        assert!(error.to_string().contains("exp-no-baseline"), "{error}");
        assert!(registry.versions(&target).await.unwrap().is_empty());
        assert!(registry
            .decisions("exp-no-baseline")
            .await
            .unwrap()
            .is_empty());
        assert_eq!(
            registry.candidates("exp-no-baseline").await.unwrap()[0].state,
            CandidateState::Approved
        );
    }

    #[tokio::test]
    async fn approving_a_candidate_without_a_baseline_is_refused() {
        let registry = isolated_registry().await;
        let target = EvolutionTarget::new(TargetKind::Prompt, "approve-no-baseline");
        registry
            .create_experiment("exp-approve-no-baseline", &target, "{}", None, None)
            .await
            .unwrap();
        let mut candidate = Candidate::proposed(
            "cand-approve-no-baseline",
            "exp-approve-no-baseline",
            0,
            TargetKind::Prompt,
            "approve-no-baseline",
            "the candidate body",
        );
        candidate.composite = Some(0.9);
        registry.store_candidate(&candidate).await.unwrap();
        let service = EvolutionService::new(registry.clone(), EvolutionConfig::default(), None);

        let error = service
            .approve(
                "exp-approve-no-baseline",
                Some("cand-approve-no-baseline"),
                &actor(),
                None,
                None,
                None,
            )
            .await
            .unwrap_err();

        assert!(
            matches!(error, EvolutionError::PolicyViolation(_)),
            "{error}"
        );
        assert!(
            error.to_string().contains("exp-approve-no-baseline"),
            "{error}"
        );
        assert!(registry
            .decisions("exp-approve-no-baseline")
            .await
            .unwrap()
            .is_empty());
        assert_eq!(
            registry
                .candidates("exp-approve-no-baseline")
                .await
                .unwrap()[0]
                .state,
            CandidateState::Proposed
        );
    }

    #[tokio::test]
    async fn an_approval_with_a_stale_baseline_is_refused_before_the_gate() {
        let registry = isolated_registry().await;
        let target = EvolutionTarget::new(TargetKind::Prompt, "approve-stale-first");
        registry
            .create_experiment("exp-stale-first", &target, "{}", None, None)
            .await
            .unwrap();
        registry
            .push_version("ver-1", &target, "one", None, None)
            .await
            .unwrap();
        let mut candidate = Candidate::proposed(
            "cand-stale-first",
            "exp-stale-first",
            0,
            TargetKind::Prompt,
            "approve-stale-first",
            "the candidate body",
        );
        candidate.composite = Some(0.9);
        registry.store_candidate(&candidate).await.unwrap();
        let service = EvolutionService::new(registry.clone(), EvolutionConfig::default(), None);

        // The experiment has no baseline score, so the gate would refuse with a
        // PolicyViolation; the stale version must win because the caller's view
        // is outdated and the answer is to re-read, not to judge the content.
        let error = service
            .approve(
                "exp-stale-first",
                Some("cand-stale-first"),
                &actor(),
                None,
                Some(0),
                None,
            )
            .await
            .unwrap_err();

        assert!(
            matches!(
                error,
                EvolutionError::StaleBaseline {
                    expected: 0,
                    actual: 1
                }
            ),
            "{error}"
        );
        assert!(registry
            .decisions("exp-stale-first")
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn a_changed_candidate_cannot_be_promoted() {
        let registry = isolated_registry().await;
        let target = EvolutionTarget::new(TargetKind::Prompt, "changed");
        approved_candidate(&registry, "exp-changed", &target, "cand-changed").await;
        registry
            .push_version("ver-1", &target, "one", None, None)
            .await
            .unwrap();
        let service = EvolutionService::new(registry.clone(), EvolutionConfig::default(), None);
        service
            .approve(
                "exp-changed",
                Some("cand-changed"),
                &actor(),
                Some("reviewed"),
                Some(1),
                None,
            )
            .await
            .unwrap();

        // The stored content changes after the approval was recorded.
        registry
            .set_candidate_state("cand-changed", CandidateState::Approved, Some(0.85), None)
            .await
            .unwrap();

        let error = service
            .promote(
                "exp-changed",
                Some("cand-changed"),
                &actor(),
                None,
                Some(1),
                None,
            )
            .await
            .unwrap_err();
        assert!(
            matches!(error, EvolutionError::DecisionConflict(_)),
            "{error}"
        );
        let live = registry.live_version(&target).await.unwrap().unwrap();
        assert_eq!(live.body, "one");
        assert_eq!(registry.versions(&target).await.unwrap().len(), 1);
        assert_eq!(
            registry.candidates("exp-changed").await.unwrap()[0].state,
            CandidateState::Approved
        );
    }

    #[tokio::test]
    async fn approval_runs_the_promotion_gate() {
        let registry = isolated_registry().await;
        let target = EvolutionTarget::new(TargetKind::Prompt, "gate");
        registry
            .create_experiment("exp-gate", &target, "{}", None, None)
            .await
            .unwrap();
        registry
            .finish_experiment(
                "exp-gate",
                "completed",
                "completed",
                Some(0.8),
                Some(0.9),
                None,
            )
            .await
            .unwrap();
        let mut candidate = Candidate::proposed(
            "cand-gate",
            "exp-gate",
            0,
            TargetKind::Prompt,
            "gate",
            "the candidate body",
        );
        candidate.composite = Some(0.2);
        registry.store_candidate(&candidate).await.unwrap();
        let service = EvolutionService::new(registry.clone(), EvolutionConfig::default(), None);

        let error = service
            .approve("exp-gate", Some("cand-gate"), &actor(), None, None, None)
            .await
            .unwrap_err();
        assert!(
            matches!(error, EvolutionError::InvalidCandidate(_)),
            "{error}"
        );
        assert!(error.to_string().contains("regressed"), "{error}");
        assert!(registry.decisions("exp-gate").await.unwrap().is_empty());
        assert_eq!(
            registry.candidates("exp-gate").await.unwrap()[0].state,
            CandidateState::Proposed
        );
    }

    #[tokio::test]
    async fn an_approval_records_the_authenticated_actor_and_digest() {
        let registry = isolated_registry().await;
        let target = EvolutionTarget::new(TargetKind::Prompt, "approve");
        approved_candidate(&registry, "exp-approve", &target, "cand-approve").await;
        let service = EvolutionService::new(registry.clone(), EvolutionConfig::default(), None);
        let candidate = registry.candidates("exp-approve").await.unwrap().remove(0);

        let result = service
            .approve(
                "exp-approve",
                Some("cand-approve"),
                &actor(),
                Some("reviewed"),
                None,
                None,
            )
            .await
            .unwrap();
        assert_eq!(result.decided_by, "usr_reviewer");

        let decisions = registry.decisions("exp-approve").await.unwrap();
        assert_eq!(decisions.len(), 1);
        assert_eq!(decisions[0].decision, "approved");
        assert_eq!(decisions[0].decided_by.as_deref(), Some("usr_reviewer"));
        assert_eq!(decisions[0].actor_role.as_deref(), Some("operator"));
        assert_eq!(decisions[0].baseline_version, Some(0));
        let expected_digest = candidate_digest(&candidate);
        assert_eq!(
            decisions[0].candidate_digest.as_deref(),
            Some(expected_digest.as_str())
        );
        assert_eq!(
            registry.candidates("exp-approve").await.unwrap()[0].state,
            CandidateState::Approved
        );
    }

    #[tokio::test]
    async fn a_changed_candidate_digest_is_refused() {
        let registry = isolated_registry().await;
        let target = EvolutionTarget::new(TargetKind::Prompt, "digest");
        approved_candidate(&registry, "exp-digest", &target, "cand-digest").await;
        let service = EvolutionService::new(registry.clone(), EvolutionConfig::default(), None);

        let error = service
            .approve(
                "exp-digest",
                Some("cand-digest"),
                &actor(),
                None,
                None,
                Some("not-the-digest"),
            )
            .await
            .unwrap_err();
        assert!(
            matches!(error, EvolutionError::DecisionConflict(_)),
            "{error}"
        );
        assert!(registry.decisions("exp-digest").await.unwrap().is_empty());
        assert_eq!(
            registry.candidates("exp-digest").await.unwrap()[0].state,
            CandidateState::Approved
        );
    }

    #[tokio::test]
    async fn an_approval_is_refused_when_the_live_baseline_moved() {
        let registry = isolated_registry().await;
        let target = EvolutionTarget::new(TargetKind::Prompt, "approve-stale");
        approved_candidate(
            &registry,
            "exp-approve-stale",
            &target,
            "cand-approve-stale",
        )
        .await;
        registry
            .push_version("ver-1", &target, "one", None, None)
            .await
            .unwrap();
        let service = EvolutionService::new(registry.clone(), EvolutionConfig::default(), None);

        let error = service
            .approve(
                "exp-approve-stale",
                Some("cand-approve-stale"),
                &actor(),
                None,
                Some(0),
                None,
            )
            .await
            .unwrap_err();
        assert!(
            matches!(
                error,
                EvolutionError::StaleBaseline {
                    expected: 0,
                    actual: 1
                }
            ),
            "{error}"
        );
        assert!(registry
            .decisions("exp-approve-stale")
            .await
            .unwrap()
            .is_empty());
        assert_eq!(
            registry.candidates("exp-approve-stale").await.unwrap()[0].state,
            CandidateState::Approved
        );
    }

    #[tokio::test]
    async fn a_rejection_records_the_reviewer_reason_and_state() {
        let registry = isolated_registry().await;
        let target = EvolutionTarget::new(TargetKind::Prompt, "reject");
        approved_candidate(&registry, "exp-reject", &target, "cand-reject").await;
        let service = EvolutionService::new(registry.clone(), EvolutionConfig::default(), None);

        let result = service
            .reject(
                "exp-reject",
                Some("cand-reject"),
                &actor(),
                Some("it regressed"),
                None,
                None,
            )
            .await
            .unwrap();
        assert_eq!(result.candidate_id, "cand-reject");
        assert_eq!(result.decided_by, "usr_reviewer");

        let decisions = registry.decisions("exp-reject").await.unwrap();
        assert_eq!(decisions.len(), 1);
        assert_eq!(decisions[0].decision, "rejected");
        assert_eq!(decisions[0].reason.as_deref(), Some("it regressed"));
        assert_eq!(decisions[0].decided_by.as_deref(), Some("usr_reviewer"));
        assert_eq!(decisions[0].actor_role.as_deref(), Some("operator"));
        assert_eq!(decisions[0].baseline_version, Some(0));
        assert_eq!(
            decisions[0].candidate_digest.as_deref(),
            Some(result.candidate_digest.as_str())
        );

        let candidate = registry.candidates("exp-reject").await.unwrap().remove(0);
        assert_eq!(candidate.state, CandidateState::Rejected);
        assert_eq!(candidate.rejection_reason.as_deref(), Some("it regressed"));
    }

    #[tokio::test]
    async fn a_rejected_candidate_cannot_be_approved_or_promoted() {
        let registry = isolated_registry().await;
        let target = EvolutionTarget::new(TargetKind::Prompt, "rejected-next");
        approved_candidate(&registry, "exp-rejected-next", &target, "cand-next").await;
        let service = EvolutionService::new(registry.clone(), EvolutionConfig::default(), None);
        service
            .reject(
                "exp-rejected-next",
                Some("cand-next"),
                &actor(),
                None,
                None,
                None,
            )
            .await
            .unwrap();

        let approved = service
            .approve(
                "exp-rejected-next",
                Some("cand-next"),
                &actor(),
                None,
                None,
                None,
            )
            .await
            .unwrap_err();
        assert!(
            matches!(approved, EvolutionError::InvalidCandidate(_)),
            "{approved}"
        );
        let promoted = service
            .promote(
                "exp-rejected-next",
                Some("cand-next"),
                &actor(),
                None,
                None,
                None,
            )
            .await
            .unwrap_err();
        assert!(
            matches!(promoted, EvolutionError::InvalidTransition(_)),
            "{promoted}"
        );
        assert_eq!(
            registry.candidates("exp-rejected-next").await.unwrap()[0].state,
            CandidateState::Rejected
        );
        assert_eq!(
            registry.decisions("exp-rejected-next").await.unwrap().len(),
            1
        );
    }

    #[tokio::test]
    async fn a_promoted_candidate_cannot_be_approved_again() {
        let registry = isolated_registry().await;
        let target = EvolutionTarget::new(TargetKind::Prompt, "approve-promoted");
        approved_candidate(&registry, "exp-promoted", &target, "cand-promoted").await;
        registry
            .set_candidate_state("cand-promoted", CandidateState::Promoted, None, None)
            .await
            .unwrap();
        let service = EvolutionService::new(registry.clone(), EvolutionConfig::default(), None);

        let error = service
            .approve(
                "exp-promoted",
                Some("cand-promoted"),
                &actor(),
                None,
                None,
                None,
            )
            .await
            .unwrap_err();
        assert!(
            matches!(error, EvolutionError::InvalidTransition(_)),
            "{error}"
        );
        assert!(registry.decisions("exp-promoted").await.unwrap().is_empty());
        assert_eq!(
            registry.candidates("exp-promoted").await.unwrap()[0].state,
            CandidateState::Promoted
        );
    }

    #[tokio::test]
    async fn a_revert_restores_the_baseline_revision() {
        let registry = isolated_registry().await;
        let target = EvolutionTarget::new(TargetKind::Prompt, "revert");
        registry
            .create_experiment("exp-revert", &target, "{}", None, None)
            .await
            .unwrap();
        registry
            .push_version("ver-1", &target, "one", None, None)
            .await
            .unwrap();
        registry
            .push_version("ver-2", &target, "two", None, None)
            .await
            .unwrap();
        let service = EvolutionService::new(registry.clone(), EvolutionConfig::default(), None);

        let result = service
            .rollback("exp-revert", None, &actor(), Some("it regressed"))
            .await
            .unwrap();
        assert_eq!(result.version, 1);
        let live = registry.live_version(&target).await.unwrap().unwrap();
        assert_eq!(live.version, 1);
        assert_eq!(live.body, "one");

        let decisions = registry.decisions("exp-revert").await.unwrap();
        let decision = decisions.last().unwrap();
        assert_eq!(decision.decision, "rolled_back");
        assert_eq!(decision.decided_by.as_deref(), Some("usr_reviewer"));
        assert_eq!(decision.actor_role.as_deref(), Some("operator"));
        assert_eq!(decision.baseline_version, Some(2));
        assert_eq!(decision.result_version, Some(1));
        let expected_digest = content_digest("one");
        assert_eq!(
            decision.candidate_digest.as_deref(),
            Some(expected_digest.as_str())
        );
    }
}
