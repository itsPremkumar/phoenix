//! `PlannerGeneratorEvaluator` (`swarms/structs/planner_generator_evaluator.py`
//! port): three-agent harness with an iterative feedback loop — a planner
//! produces thresholded steps, the generator executes each step, the evaluator
//! scores it against acceptance thresholds, and failures loop with feedback.

use crate::swarms::conversation::Conversation;
use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::llm::{request_json, LlmRequest};
use crate::swarms::structures::{impl_structure, SwarmContext};
use crate::swarms::types::{OutputType, SwarmType};
use parking_lot::RwLock;
use serde_json::{json, Value};
use std::sync::Arc;

/// One planned step with acceptance thresholds.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PlanStepSpec {
    pub step_number: usize,
    pub title: String,
    #[serde(default)]
    pub description: String,
    /// Criterion → minimum acceptable score (0-10).
    #[serde(default)]
    pub thresholds: std::collections::BTreeMap<String, f64>,
}

/// Evaluator report for one step.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct EvaluationReport {
    pub passed: bool,
    #[serde(default)]
    pub criterion_scores: std::collections::BTreeMap<String, f64>,
    #[serde(default)]
    pub actionable_feedback: String,
    #[serde(default)]
    pub summary: String,
}

/// Final harness result.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct HarnessResult {
    pub plan: Vec<PlanStepSpec>,
    pub step_outputs: Vec<(usize, String)>,
    pub total_steps_completed: usize,
    pub total_retries: u32,
}

/// Planner-Generator-Evaluator harness.
pub struct PlannerGeneratorEvaluator {
    ctx: SwarmContext,
    name: String,
    max_steps: usize,
    max_retries_per_step: u32,
    /// Merged under per-step thresholds.
    default_thresholds: std::collections::BTreeMap<String, f64>,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
    last_result: RwLock<Option<HarnessResult>>,
}

impl PlannerGeneratorEvaluator {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        max_steps: usize,
        max_retries_per_step: u32,
        default_thresholds: std::collections::BTreeMap<String, f64>,
        output_type: OutputType,
    ) -> Self {
        Self {
            ctx,
            name: name.into(),
            max_steps: max_steps.max(1),
            max_retries_per_step: max_retries_per_step.max(1),
            default_thresholds,
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
            last_result: RwLock::new(None),
        }
    }

    async fn plan(&self, task: &str) -> Result<Vec<PlanStepSpec>> {
        let schema = json!({
            "type": "object",
            "properties": {
                "steps": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "step_number": {"type": "integer"},
                            "title": {"type": "string"},
                            "description": {"type": "string"},
                            "thresholds": {
                                "type": "object",
                                "description": "criterion name -> minimum score 0-10",
                                "additionalProperties": {"type": "number"}
                            }
                        },
                        "required": ["step_number", "title"]
                    }
                }
            },
            "required": ["steps"]
        });
        let mut request = LlmRequest::new(self.ctx.default_model.clone(), Vec::new());
        request.messages.push(crate::swarms::types::ChatTurn::system(
            "You are the planner of a Planner-Generator-Evaluator harness. Decompose the task into sequential steps, each with acceptance thresholds per criterion. Respond only through the emit_plan function.",
        ));
        request
            .messages
            .push(crate::swarms::types::ChatTurn::user(format!(
                "Task: {task}\nMaximum steps: {}",
                self.max_steps
            )));
        let value = request_json(self.ctx.llm.as_ref(), &request, "emit_plan", schema).await?;
        let mut steps: Vec<PlanStepSpec> = value
            .get("steps")
            .and_then(|s| serde_json::from_value(s.clone()).ok())
            .unwrap_or_default();
        if steps.is_empty() {
            return Err(SwarmsError::Parse("planner emitted no steps".into()));
        }
        steps.truncate(self.max_steps);
        // Merge default thresholds under per-step thresholds.
        for step in steps.iter_mut() {
            for (criterion, threshold) in &self.default_thresholds {
                step.thresholds
                    .entry(criterion.clone())
                    .or_insert(*threshold);
            }
        }
        Ok(steps)
    }

    async fn generate(
        &self,
        task: &str,
        step: &PlanStepSpec,
        feedback: Option<&str>,
    ) -> Result<String> {
        let mut request = LlmRequest::new(self.ctx.default_model.clone(), Vec::new());
        request.messages.push(crate::swarms::types::ChatTurn::system(format!(
            "You are the Generator in a Planner-Generator-Evaluator harness. Execute exactly the requested step with high quality. Harness goal: {task}"
        )));
        let mut user = format!(
            "Step {}: {}\n{}",
            step.step_number, step.title, step.description
        );
        if let Some(feedback) = feedback {
            user.push_str(&format!(
                "\n\nPrevious evaluation feedback (address it):\n{feedback}"
            ));
        }
        request
            .messages
            .push(crate::swarms::types::ChatTurn::user(user));
        Ok(self.ctx.llm.complete(&request).await?.content)
    }

    async fn evaluate(&self, step: &PlanStepSpec, output: &str) -> Result<EvaluationReport> {
        let schema = json!({
            "type": "object",
            "properties": {
                "passed": {"type": "boolean"},
                "criterion_scores": {
                    "type": "object",
                    "description": "criterion name -> score 0-10",
                    "additionalProperties": {"type": "number"}
                },
                "actionable_feedback": {"type": "string"},
                "summary": {"type": "string"}
            },
            "required": ["passed", "summary"]
        });
        let mut request = LlmRequest::new(self.ctx.default_model.clone(), Vec::new());
        request.messages.push(crate::swarms::types::ChatTurn::system(
            "You are the Evaluator in a Planner-Generator-Evaluator harness. Score the step output per criterion and decide pass/fail strictly against the thresholds. Respond only through the evaluation_report function.",
        ));
        let thresholds: Vec<String> = step
            .thresholds
            .iter()
            .map(|(criterion, threshold)| format!("- {criterion}: minimum {threshold}"))
            .collect();
        request
            .messages
            .push(crate::swarms::types::ChatTurn::user(format!(
                "Step {}: {}\nAcceptance thresholds:\n{}\n\nStep output:\n{}",
                step.step_number,
                step.title,
                thresholds.join("\n"),
                output
            )));
        let value =
            request_json(self.ctx.llm.as_ref(), &request, "evaluation_report", schema).await?;
        let mut report: EvaluationReport =
            serde_json::from_value(value).map_err(|e| SwarmsError::Parse(e.to_string()))?;
        // Threshold enforcement is deterministic: a criterion below its threshold fails
        // the step even if the evaluator LLM said passed.
        for (criterion, threshold) in &step.thresholds {
            let score = report
                .criterion_scores
                .get(criterion)
                .copied()
                .unwrap_or(0.0);
            if score < *threshold {
                report.passed = false;
                report.actionable_feedback = format!(
                    "{}\nCriterion '{}' scored {score} below threshold {threshold}.",
                    report.actionable_feedback, criterion
                );
            }
        }
        Ok(report)
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::PlannerGeneratorEvaluator, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        let steps = self.plan(task).await?;
        conversation.add_system(format!("Plan: {} step(s)", steps.len()));
        let mut step_outputs: Vec<(usize, String)> = Vec::new();
        let mut total_retries: u32 = 0;
        for step in &steps {
            let mut feedback: Option<String> = None;
            let mut output = String::new();
            let mut passed = false;
            for _attempt in 0..self.max_retries_per_step {
                output = self.generate(task, step, feedback.as_deref()).await?;
                conversation.add(
                    &format!("Generator (step {})", step.step_number),
                    output.clone(),
                    None,
                    None,
                );
                let report = self.evaluate(step, &output).await?;
                conversation.add(
                    "Evaluator",
                    format!("passed: {} — {}", report.passed, report.summary),
                    None,
                    None,
                );
                if report.passed {
                    passed = true;
                    break;
                }
                feedback = Some(report.actionable_feedback.clone());
                total_retries += 1;
            }
            if !passed {
                return Err(SwarmsError::Run(format!(
                    "step {} '{}' failed after {} attempt(s)",
                    step.step_number, step.title, self.max_retries_per_step
                )));
            }
            step_outputs.push((step.step_number, output));
        }
        let final_output = step_outputs
            .last()
            .map(|(_, output)| output.clone())
            .unwrap_or_default();
        let harness = HarnessResult {
            plan: steps,
            total_steps_completed: step_outputs.len(),
            step_outputs,
            total_retries,
        };
        *self.last_result.write() = Some(harness.clone());
        Ok(match self.output_type {
            OutputType::Final => Value::String(final_output),
            _ => serde_json::to_value(harness).unwrap_or(Value::Null),
        })
    }

    /// The most recent harness result (`harness.last_result`).
    pub fn last_result(&self) -> Option<HarnessResult> {
        self.last_result.read().clone()
    }
}

impl_structure!(
    PlannerGeneratorEvaluator,
    SwarmType::PlannerGeneratorEvaluator
);
