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

#[derive(Debug, Clone, PartialEq)]
pub struct PromotionResult {
    pub candidate_id: String,
    pub target: EvolutionTarget,
    pub version: i64,
    pub decided_by: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ApprovalResult {
    pub candidate_id: String,
    pub decided_by: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RollbackResult {
    pub target: EvolutionTarget,
    pub version: i64,
    pub decided_by: String,
}

#[derive(Clone)]
pub struct EvolutionService {
    registry: CandidateRegistry,
    config: EvolutionConfig,
    router: Option<ModelRouter>,
    generator: Option<Arc<dyn crate::generator::CandidateSource>>,
    base_bundle: Option<crate::bundles::Bundle>,
}

impl EvolutionService {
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
