//! The evolution service: the operations the API and the CLI both call.
//!
//! The HTTP layer and the command line are two front ends to the same operations, so the
//! operations live here. That is what makes the two front ends agree: the same gate, the
//! same approval requirement and the same rollback path, whichever one is used.
//!
//! The service never promotes anything on its own. Promotion is a separate, explicit call
//! that requires an approved candidate and re-checks it against the baseline.

use std::sync::Arc;

use phoenix_models::ModelRouter;

use crate::candidate::{select_best, Candidate, CandidateState};
use crate::config::{EvolutionConfig, EvolutionTarget, TargetKind};
use crate::dataset::{DatasetSource, EvalDataset};
use crate::engine::{build_dataset, EvolutionEngine, EvolutionOutcome, EvolutionStage};
use crate::error::{EvolutionError, Result};
use crate::promotion::PromotionGate;
use crate::registry::CandidateRegistry;
use crate::skill;

/// The result of promoting a candidate.
#[derive(Debug, Clone, PartialEq)]
pub struct PromotionResult {
    /// The candidate that was promoted.
    pub candidate_id: String,
    /// The target that was changed.
    pub target: EvolutionTarget,
    /// The version that was written.
    pub version: i64,
    /// Who authorised the promotion.
    pub decided_by: String,
}

/// The result of approving a candidate.
#[derive(Debug, Clone, PartialEq)]
pub struct ApprovalResult {
    /// The candidate that was approved.
    pub candidate_id: String,
    /// Who made the decision.
    pub decided_by: String,
}

/// The result of a rollback.
#[derive(Debug, Clone, PartialEq)]
pub struct RollbackResult {
    /// The target that was restored.
    pub target: EvolutionTarget,
    /// The version that is live again.
    pub version: i64,
    /// Who authorised the rollback.
    pub decided_by: String,
}

/// The operations the front ends share.
#[derive(Clone)]
pub struct EvolutionService {
    registry: CandidateRegistry,
    config: EvolutionConfig,
    router: Option<ModelRouter>,
    /// The candidate source. When it is set, it replaces the provider-backed generator, which
    /// is how a dry run or a test supplies candidates without a model.
    generator: Option<Arc<dyn crate::generator::CandidateSource>>,
    /// The bundle the run starts from, when it does not start from the live target.
    ///
    /// A run normally starts from the target's current body. A bundle names an exact
    /// starting point, so a run can be repeated against the same content.
    base_bundle: Option<crate::bundles::Bundle>,
}

impl EvolutionService {
    /// Build a service.
    pub fn new(
        registry: CandidateRegistry,
        config: EvolutionConfig,
        router: Option<ModelRouter>,
    ) -> Self {
        Self {
            registry,
            config,
            router,
            generator: None,
            base_bundle: None,
        }
    }

    /// Start the run from a bundle instead of the target's current body.
    pub fn with_base_bundle(mut self, bundle: crate::bundles::Bundle) -> Self {
        self.base_bundle = Some(bundle);
        self
    }

    /// The bundle the run starts from, when one was named.
    pub fn base_bundle(&self) -> Option<&crate::bundles::Bundle> {
        self.base_bundle.as_ref()
    }

    /// Replace the candidate source.
    pub fn with_generator(mut self, generator: Arc<dyn crate::generator::CandidateSource>) -> Self {
        self.generator = Some(generator);
        self
    }

    /// The configuration in force.
    pub fn config(&self) -> &EvolutionConfig {
        &self.config
    }

    /// The registry the service writes through.
    pub fn registry(&self) -> &CandidateRegistry {
        &self.registry
    }

    /// Replace the iteration limit.
    pub fn with_iterations(mut self, iterations: usize) -> Self {
        self.config.iterations = iterations.clamp(1, 1_000);
        self
    }

    /// Replace the population size.
    pub fn with_population_size(mut self, population_size: usize) -> Self {
        self.config.population_size = population_size.clamp(1, 64);
        self
    }

    /// Start a run.
    ///
    /// The dataset is built from the requested source, the run is executed, and the whole
    /// history — candidates, evaluations, examples, traces — is written to the registry.
    pub async fn start(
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
        // A named bundle overrides the baseline: the run starts from that exact content.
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

    /// Write a run's history to the registry.
    async fn persist(
        &self,
        experiment_id: &str,
        outcome: &EvolutionOutcome,
        dataset: &EvalDataset,
    ) -> Result<()> {
        for candidate in &outcome.candidates {
            self.registry.store_candidate(candidate).await?;
        }

        // The evaluation records carry the metrics, so a comparison can be inspected later.
        if let Some(report) = &outcome.baseline_report {
            let metrics =
                serde_json::to_string(&report.metrics).unwrap_or_else(|_| "{}".to_string());
            let body = serde_json::to_string(report).unwrap_or_else(|_| "{}".to_string());
            self.registry
                .store_evaluation(
                    &format!("eval_{experiment_id}_baseline"),
                    experiment_id,
                    None,
                    "default",
                    &report.split,
                    report.examples,
                    report.score(),
                    &metrics,
                    Some(&body),
                )
                .await?;
        }

        // The examples are stored so the benchmark can be reproduced.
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

        // The traces are the evidence a reflection acts on; they are kept so a later run can
        // reuse the diagnosis.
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

    /// Approve a candidate.
    ///
    /// The best candidate is approved when no candidate is named. A rejected candidate is
    /// never approved.
    pub async fn approve(
        &self,
        experiment_id: &str,
        candidate_id: Option<&str>,
        decided_by: &str,
        reason: Option<&str>,
    ) -> Result<ApprovalResult> {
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
        self.registry
            .store_decision(
                &format!("dec_{}", phoenix_core::EventId::new().simple()),
                experiment_id,
                Some(&chosen.id),
                "approved",
                reason,
                Some(decided_by),
            )
            .await?;
        self.registry
            .set_candidate_state(&chosen.id, CandidateState::Approved, None, None)
            .await?;
        Ok(ApprovalResult {
            candidate_id: chosen.id.clone(),
            decided_by: decided_by.to_string(),
        })
    }

    /// Promote an approved candidate.
    ///
    /// The candidate is re-checked against the baseline at promotion time, so a candidate
    /// that regressed between approval and promotion is refused. The previous version is
    /// kept, so the promotion can be undone.
    pub async fn promote(
        &self,
        experiment_id: &str,
        candidate_id: Option<&str>,
        decided_by: &str,
        reason: Option<&str>,
    ) -> Result<PromotionResult> {
        let experiment = self
            .registry
            .experiment(experiment_id)
            .await?
            .ok_or_else(|| {
                EvolutionError::TargetNotFound(format!(
                    "the experiment {experiment_id} does not exist"
                ))
            })?;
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

        let gate = PromotionGate::new(self.config.clone());
        let baseline_score = experiment.baseline_score.unwrap_or(0.0);
        let decision = gate.evaluate(&chosen, baseline_score, chosen.score());
        if !decision.approved {
            return Err(EvolutionError::InvalidCandidate(decision.reason));
        }

        // The live text is the candidate's text, with a skill's frontmatter preserved.
        let body = match chosen.target_kind {
            TargetKind::Skill => {
                let document = skill::find_skill(&chosen.target_name, None)?;
                document.reassemble(&chosen.body)
            }
            _ => chosen.body.clone(),
        };
        let version = self
            .registry
            .push_version(
                &format!("ver_{}", phoenix_core::EventId::new().simple()),
                &experiment.target,
                &body,
                Some(&chosen.id),
                reason,
            )
            .await?;
        self.registry
            .store_decision(
                &format!("dec_{}", phoenix_core::EventId::new().simple()),
                experiment_id,
                Some(&chosen.id),
                "promoted",
                reason,
                Some(decided_by),
            )
            .await?;
        self.registry
            .set_candidate_state(&chosen.id, CandidateState::Promoted, None, None)
            .await?;
        tracing::info!(
            experiment = experiment_id,
            candidate = %chosen.id,
            target = %experiment.target.key(),
            version = version.version,
            decided_by,
            "promoted a candidate"
        );
        Ok(PromotionResult {
            candidate_id: chosen.id,
            target: experiment.target,
            version: version.version,
            decided_by: decided_by.to_string(),
        })
    }

    /// Restore a previous version of a target.
    pub async fn rollback(
        &self,
        experiment_id: &str,
        version: Option<i64>,
        decided_by: &str,
        reason: Option<&str>,
    ) -> Result<RollbackResult> {
        let experiment = self
            .registry
            .experiment(experiment_id)
            .await?
            .ok_or_else(|| {
                EvolutionError::TargetNotFound(format!(
                    "the experiment {experiment_id} does not exist"
                ))
            })?;
        let versions = self.registry.versions(&experiment.target).await?;
        let version = match version {
            Some(version) => version,
            None => match versions.iter().position(|entry| entry.live) {
                Some(index) if index > 0 => versions[index - 1].version,
                _ => {
                    return Err(EvolutionError::InvalidTransition(
                        "there is no earlier version to roll back to".into(),
                    ))
                }
            },
        };
        let restored = self.registry.rollback(&experiment.target, version).await?;
        self.registry
            .store_decision(
                &format!("dec_{}", phoenix_core::EventId::new().simple()),
                experiment_id,
                restored.source_candidate_id.as_deref(),
                "rolled_back",
                reason,
                Some(decided_by),
            )
            .await?;
        tracing::info!(
            experiment = experiment_id,
            target = %experiment.target.key(),
            version = restored.version,
            decided_by,
            "restored an earlier version"
        );
        Ok(RollbackResult {
            target: experiment.target,
            version: restored.version,
            decided_by: decided_by.to_string(),
        })
    }

    /// The stage an experiment reached, for a status readout.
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

/// A convenience constructor: a service over a store.
pub fn service_for(
    store: Arc<phoenix_storage_surrealdb::Store>,
    config: EvolutionConfig,
    router: Option<ModelRouter>,
) -> EvolutionService {
    EvolutionService::new(CandidateRegistry::new(store), config, router)
}
