//! Evaluation: running a candidate against a fixed dataset and comparing it with the baseline.
//!
//! The reference implementation evaluates the baseline and the evolved skill on the holdout
//! set and compares the averages. Phoenix does the same, with two additions: the evaluation is
//! deterministic by default (a heuristic judge), and every metric beyond the score is recorded
//! so a comparison can be inspected rather than trusted.

use std::sync::Arc;
use std::time::Instant;

use phoenix_core::Message;
use phoenix_models::{ChatRequest, ModelRouter};
use serde::{Deserialize, Serialize};

use crate::dataset::{EvalExample, Split};
use crate::error::{EvolutionError, Result};
use crate::fitness::{task_messages, FitnessScore, HeuristicJudge, Judge};
use crate::trace::{ExecutionTrace, TraceCollector, TraceEvent};

/// The metrics an evaluation produced.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Metrics {
    /// The mean composite score.
    pub score: f64,
    /// The mean correctness score.
    pub correctness: f64,
    /// The mean procedure-following score.
    pub procedure_following: f64,
    /// The mean conciseness score.
    pub conciseness: f64,
    /// The mean length penalty.
    pub length_penalty: f64,
    /// How many examples the attempt succeeded on.
    pub successes: usize,
    /// How many examples were attempted.
    pub attempts: usize,
    /// The total time the evaluation took, in milliseconds.
    pub duration_ms: u64,
    /// The tokens the evaluation consumed.
    pub tokens_in: i64,
    pub tokens_out: i64,
    /// The cost the evaluation incurred, in micro-units.
    pub cost_micros: i64,
    /// How many provider calls failed.
    pub provider_failures: usize,
}

impl Metrics {
    /// The success rate, 0..1.
    pub fn success_rate(&self) -> f64 {
        if self.attempts == 0 {
            return 0.0;
        }
        self.successes as f64 / self.attempts as f64
    }

    /// The mean score, used when comparing two candidates.
    pub fn mean_score(&self) -> f64 {
        self.score
    }
}

/// The result of evaluating one artifact against one dataset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvaluationReport {
    /// What was evaluated.
    pub target: String,
    /// The split the evaluation used.
    pub split: String,
    /// How many examples were evaluated.
    pub examples: usize,
    /// The metrics.
    pub metrics: Metrics,
    /// The per-example scores.
    pub scores: Vec<FitnessScore>,
    /// The traces the evaluation produced.
    pub traces: Vec<ExecutionTrace>,
}

impl EvaluationReport {
    /// The mean composite score.
    pub fn score(&self) -> f64 {
        self.metrics.score
    }
}

/// The score below which an attempt counts as a failure.
///
/// A run that produced an answer but scored poorly is still a failure: that is precisely the
/// weakness a reflection needs to find.
pub const SUCCESS_THRESHOLD: f64 = 0.5;

/// Runs evaluations.
pub struct EvaluationEngine {
    router: Option<ModelRouter>,
    model: String,
    judge: Arc<dyn Judge>,
    success_threshold: f64,
}

impl EvaluationEngine {
    /// Build an engine that scores with a deterministic heuristic.
    ///
    /// This is the default: a reproducible benchmark cannot depend on a model call for every
    /// score.
    pub fn deterministic() -> Self {
        Self {
            router: None,
            model: String::new(),
            judge: Arc::new(HeuristicJudge),
            success_threshold: SUCCESS_THRESHOLD,
        }
    }

    /// Build an engine that scores with a model and runs the task with a model.
    pub fn with_provider(router: ModelRouter, model: impl Into<String>) -> Self {
        let model = model.into();
        Self {
            judge: Arc::new(crate::fitness::LlmJudge::new(router.clone(), model.clone())),
            router: Some(router),
            model,
            success_threshold: SUCCESS_THRESHOLD,
        }
    }

    /// Build an engine with a custom judge and an optional provider.
    pub fn with_judge(
        router: Option<ModelRouter>,
        model: impl Into<String>,
        judge: Arc<dyn Judge>,
    ) -> Self {
        Self {
            router,
            model: model.into(),
            judge,
            success_threshold: SUCCESS_THRESHOLD,
        }
    }

    /// Evaluate an artifact against a set of examples.
    ///
    /// The artifact is the instruction text the agent follows. Every example is attempted; the
    /// attempt's output is scored, and the traces are collected so a reflection can act on them.
    pub async fn evaluate(
        &self,
        target_name: &str,
        artifact_text: &str,
        examples: &[&EvalExample],
        max_artifact_size: Option<usize>,
        collect_traces: bool,
    ) -> Result<EvaluationReport> {
        if examples.is_empty() {
            return Err(EvolutionError::InvalidCandidate(
                "the evaluation set is empty".into(),
            ));
        }
        let started = Instant::now();
        let collector = TraceCollector::new();
        let mut scores = Vec::with_capacity(examples.len());
        let mut successes = 0usize;
        let tokens_in = 0i64;
        let tokens_out = 0i64;
        let cost_micros = 0i64;
        let mut provider_failures = 0usize;

        for example in examples {
            let mut trace = ExecutionTrace::new(&example.id, &example.task_input, artifact_text);
            let output = match self.run_example(artifact_text, example).await {
                Ok(output) => output,
                Err(error) => {
                    provider_failures += 1;
                    trace.events.push(TraceEvent::failure(
                        "provider.error",
                        None,
                        &error.to_string(),
                    ));
                    trace.success = false;
                    if collect_traces {
                        collector.record(trace);
                    }
                    scores.push(FitnessScore::default());
                    continue;
                }
            };
            trace.output = output.clone();
            let score = self
                .judge
                .score(
                    &example.task_input,
                    &example.expected_behavior,
                    &output,
                    artifact_text,
                )
                .await?;
            let score = score.with_length_penalty(
                max_artifact_size.map(|_| artifact_text.chars().count()),
                max_artifact_size,
            );
            trace.score = score.composite();
            trace.success =
                score.composite() >= self.success_threshold && !output.trim().is_empty();
            if trace.success {
                successes += 1;
            }
            scores.push(score);
            if collect_traces {
                collector.record(trace);
            }
        }

        let count = scores.len().max(1) as f64;
        let metrics = Metrics {
            score: scores.iter().map(|score| score.composite()).sum::<f64>() / count,
            correctness: scores.iter().map(|score| score.correctness).sum::<f64>() / count,
            procedure_following: scores
                .iter()
                .map(|score| score.procedure_following)
                .sum::<f64>()
                / count,
            conciseness: scores.iter().map(|score| score.conciseness).sum::<f64>() / count,
            length_penalty: scores.iter().map(|score| score.length_penalty).sum::<f64>() / count,
            successes,
            attempts: examples.len(),
            duration_ms: started.elapsed().as_millis() as u64,
            tokens_in,
            tokens_out,
            cost_micros,
            provider_failures,
        };
        Ok(EvaluationReport {
            target: target_name.to_string(),
            split: Split::All.as_str().to_string(),
            examples: examples.len(),
            metrics,
            scores,
            traces: collector.traces(),
        })
    }

    /// Run one example, producing the agent's answer.
    async fn run_example(&self, artifact_text: &str, example: &EvalExample) -> Result<String> {
        let Some(router) = self.router.as_ref() else {
            // Without a provider the artifact cannot be executed, so the evaluation is a
            // *static* one: the artifact itself is scored against the rubric. This keeps the
            // pipeline exercisable end to end without a model, and the score is clearly
            // attributable to the artifact rather than to a run.
            return Ok(artifact_text.to_string());
        };
        let messages = task_messages(artifact_text, &example.task_input);
        let prompt = messages
            .iter()
            .map(|message| message.text())
            .collect::<Vec<_>>()
            .join("\n\n");
        let request = ChatRequest::new(self.model.clone(), vec![Message::user(prompt)]);
        let response = router
            .complete_with(&request, None)
            .await
            .map_err(|error| EvolutionError::Provider(error.to_string()))?;
        Ok(response.content)
    }
}

impl Split {
    /// The stable wire name of a split.
    pub fn as_str(&self) -> &'static str {
        match self {
            Split::Train => "train",
            Split::Val => "val",
            Split::Holdout => "holdout",
            Split::All => "all",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dataset::{DatasetSource, EvalDataset};

    fn example(index: usize) -> EvalExample {
        EvalExample::new(
            format!("ex-{index}"),
            format!("task {index}"),
            format!("rubric {index}"),
            DatasetSource::Synthetic,
        )
    }

    #[tokio::test]
    async fn an_evaluation_scores_every_example() {
        let engine = EvaluationEngine::deterministic();
        let examples = vec![example(0), example(1)];
        let refs: Vec<&EvalExample> = examples.iter().collect();
        let report = engine
            .evaluate(
                "release",
                "the skill body mentions rubric 0 and rubric 1",
                &refs,
                None,
                true,
            )
            .await
            .unwrap();
        assert_eq!(report.examples, 2);
        assert_eq!(report.metrics.attempts, 2);
        assert!(report.metrics.score > 0.0);
        assert_eq!(report.traces.len(), 2);
    }

    #[tokio::test]
    async fn an_empty_evaluation_set_is_refused() {
        let engine = EvaluationEngine::deterministic();
        assert!(engine
            .evaluate("release", "body", &[], None, false)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn the_metrics_report_a_success_rate() {
        let engine = EvaluationEngine::deterministic();
        let examples = vec![example(0)];
        let refs: Vec<&EvalExample> = examples.iter().collect();
        let report = engine
            .evaluate("release", "rubric 0", &refs, None, false)
            .await
            .unwrap();
        assert_eq!(report.metrics.success_rate(), 1.0);
    }

    #[tokio::test]
    async fn a_length_penalty_is_applied() {
        let engine = EvaluationEngine::deterministic();
        let examples = vec![example(0)];
        let refs: Vec<&EvalExample> = examples.iter().collect();
        let long = "x".repeat(2_000);
        let report = engine
            .evaluate("release", &long, &refs, Some(1_000), false)
            .await
            .unwrap();
        assert!(report.metrics.length_penalty > 0.0);
    }

    #[test]
    fn the_split_names_are_stable() {
        assert_eq!(Split::Holdout.as_str(), "holdout");
        assert_eq!(Split::Train.as_str(), "train");
    }

    #[test]
    fn a_dataset_split_returns_its_examples() {
        let examples: Vec<EvalExample> = (0..8).map(example).collect();
        let dataset = EvalDataset::new(examples, 0.5, 0.25);
        assert_eq!(dataset.split(Split::Train).len(), 4);
        assert_eq!(dataset.split(Split::Val).len(), 2);
        assert_eq!(dataset.split(Split::Holdout).len(), 2);
        assert_eq!(dataset.split(Split::All).len(), 8);
    }
}
