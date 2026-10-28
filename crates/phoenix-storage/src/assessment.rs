//! Goal assessment and hill climbing.
//!
//! Hill climbing improves a goal's outcome one measured step at a time. Each
//! *iteration* records the baseline, the target, the evidence it acted on, the
//! action taken, the measured delta, and whether the stop rule fired. Baselines
//! and targets are persisted so a run can resume or be recovered after an
//! interruption, and every iteration is evidence-backed for review.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// The measurable target a goal is climbing toward.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AssessmentTarget {
    /// Metric name, e.g. `coverage`, `latency_ms`, `tokens`.
    pub metric: String,
    /// Direction of improvement.
    pub direction: String,
    /// Target value to reach.
    pub value: f64,
    /// Current best known value (the running baseline).
    pub current: f64,
}

/// One hill-climbing step with its evidence and measured outcome.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AssessmentIteration {
    /// Phoenix record id (`assessment_iteration:<uuid>`).
    pub record_id: String,
    /// Owning goal id.
    pub goal_id: String,
    /// Iteration index, starting at 1.
    pub step: i64,
    /// Baseline value at the start of the step.
    pub baseline: f64,
    /// Target value for the step.
    pub target: f64,
    /// Evidence the step was based on (ids, quotes, metrics). JSON.
    pub evidence: String,
    /// Concrete action taken this step.
    pub action: String,
    /// Measured value after the action.
    pub measured: f64,
    /// `measured - baseline` (improvement delta).
    pub delta: f64,
    /// Whether this step satisfied a stop rule.
    pub stopped: bool,
    /// Reason the run stopped or continued.
    pub reason: Option<String>,
    /// ISO timestamp.
    pub created_at: String,
}

/// A persisted goal-level assessment, tying baseline, target and stop rules
/// together so an interrupted run can be recovered.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Assessment {
    /// Phoenix record id (`assessment:<uuid>`).
    pub record_id: String,
    /// Owning goal id.
    pub goal_id: String,
    /// Metric being optimised.
    pub metric: String,
    /// Direction of improvement (`increase` | `decrease`).
    pub direction: String,
    /// Starting baseline value.
    pub baseline: f64,
    /// Target value to reach.
    pub target: f64,
    /// Stop rule expression, e.g. `delta < 0.001 OR step >= 20`.
    pub stop_rule: String,
    /// Number of completed iterations.
    pub iterations: i64,
    /// Whether a stop rule has fired.
    pub converged: bool,
    /// Last measured value (running best).
    pub last_measured: Option<f64>,
    /// ISO timestamp.
    pub updated_at: String,
}

/// Owner-bound goal assessment and hill-climbing ledger.
#[async_trait]
pub trait AssessmentRepository: Send + Sync {
    /// Return an owner-scoped view of this repository.
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn AssessmentRepository>;

    /// Create or replace the assessment for a goal (baseline, target, stop rule).
    async fn upsert_assessment(
        &self,
        goal_id: &str,
        metric: &str,
        direction: &str,
        baseline: f64,
        target: f64,
        stop_rule: &str,
    ) -> Result<Assessment>;

    /// Load the assessment for a goal.
    async fn get_assessment(&self, goal_id: &str) -> Result<Option<Assessment>>;

    /// Record an evidence-backed hill-climbing step and recompute the running
    /// baseline / convergence. Returns the stored iteration.
    async fn record_iteration(
        &self,
        goal_id: &str,
        baseline: f64,
        target: f64,
        evidence: &str,
        action: &str,
        measured: f64,
    ) -> Result<AssessmentIteration>;

    /// Mark the assessment converged (stop rule fired or run recovered to done).
    async fn mark_converged(&self, goal_id: &str, reason: Option<&str>) -> Result<Assessment>;

    /// List iterations for a goal in step order.
    async fn list_iterations(
        &self,
        goal_id: &str,
        limit: usize,
    ) -> Result<Vec<AssessmentIteration>>;

    /// Recover the last known good state for a goal after an interruption.
    async fn recover_state(&self, goal_id: &str) -> Result<Option<Assessment>>;
}

/// Evaluate a simple stop rule against a step. Supported operators: `<`, `>`, `<=`,
/// `>=` on expressions of the form `delta`, `step`, `measured`, `target`.
///
/// This is intentionally small and auditable; the agent workflow calls it after
/// each iteration. A rule failing to parse is treated as "continue" (never a
/// silent stop).
pub fn evaluate_stop_rule(rule: &str, step: i64, delta: f64, measured: f64, target: f64) -> bool {
    let rule = rule.trim();
    if rule.is_empty() {
        return false;
    }
    for clause in rule.split("OR").map(|c| c.trim()) {
        let (lhs, op, rhs) = match parse_comparison(clause) {
            Some(parsed) => parsed,
            None => continue,
        };
        let left = resolve_operand(lhs, step, delta, measured, target);
        let right = match resolve_constant(rhs) {
            Some(value) => value,
            None => continue,
        };
        let fired = match op {
            "<" => left < right,
            ">" => left > right,
            "<=" => left <= right,
            ">=" => left >= right,
            _ => false,
        };
        if fired {
            return true;
        }
    }
    false
}

fn parse_comparison(clause: &str) -> Option<(&str, &str, &str)> {
    for op in ["<=", ">=", "<", ">"] {
        if let Some(idx) = clause.find(op) {
            let lhs = clause[..idx].trim();
            let rhs = clause[idx + op.len()..].trim();
            if !lhs.is_empty() && !rhs.is_empty() {
                return Some((lhs, op, rhs));
            }
        }
    }
    None
}

fn resolve_operand(token: &str, step: i64, delta: f64, measured: f64, target: f64) -> f64 {
    match token {
        "step" => step as f64,
        "delta" => delta,
        "measured" => measured,
        "target" => target,
        other => resolve_constant(other).unwrap_or(f64::NAN),
    }
}

fn resolve_constant(token: &str) -> Option<f64> {
    token.parse::<f64>().ok()
}

impl Assessment {
    /// Build an [`AssessmentIteration`]-free helper used by the recovery path to
    /// describe why a run was considered stopped.
    pub fn stop_reason(&self) -> Option<String> {
        if self.converged {
            Some("stop rule converged".to_string())
        } else {
            None
        }
    }
}

/// Validate a metric direction string.
pub fn is_valid_direction(direction: &str) -> bool {
    matches!(direction, "increase" | "decrease")
}

/// Guard used by callers to avoid persisting a nonsensical assessment.
pub fn validate_assessment(
    metric: &str,
    direction: &str,
    baseline: f64,
    target: f64,
) -> Result<()> {
    if metric.trim().is_empty() {
        return Err(PhoenixError::Invalid(
            "assessment metric is required".into(),
        ));
    }
    if !is_valid_direction(direction) {
        return Err(PhoenixError::Invalid(format!(
            "invalid direction {direction:?}; expected increase|decrease"
        )));
    }
    if !baseline.is_finite() || !target.is_finite() {
        return Err(PhoenixError::Invalid(
            "baseline and target must be finite".into(),
        ));
    }
    Ok(())
}
