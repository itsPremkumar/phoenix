//! Goal assessment targets, measured iterations, and repository contract.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AssessmentTarget {
    pub metric: String,
    pub direction: String,
    pub value: f64,
    pub current: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AssessmentIteration {
    pub record_id: String,
    pub goal_id: String,
    pub step: i64,
    pub baseline: f64,
    pub target: f64,
    pub evidence: String,
    pub action: String,
    pub measured: f64,
    pub delta: f64,
    pub stopped: bool,
    pub reason: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Assessment {
    pub record_id: String,
    pub goal_id: String,
    pub metric: String,
    pub direction: String,
    pub baseline: f64,
    pub target: f64,
    pub stop_rule: String,
    pub iterations: i64,
    pub converged: bool,
    pub last_measured: Option<f64>,
    pub updated_at: String,
}

#[async_trait]
pub trait AssessmentRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn AssessmentRepository>;
    async fn upsert_assessment(
        &self,
        goal_id: &str,
        metric: &str,
        direction: &str,
        baseline: f64,
        target: f64,
        stop_rule: &str,
    ) -> Result<Assessment>;
    async fn get_assessment(&self, goal_id: &str) -> Result<Option<Assessment>>;
    async fn record_iteration(
        &self,
        goal_id: &str,
        baseline: f64,
        target: f64,
        evidence: &str,
        action: &str,
        measured: f64,
    ) -> Result<AssessmentIteration>;
    async fn mark_converged(&self, goal_id: &str, reason: Option<&str>) -> Result<Assessment>;
    async fn list_iterations(
        &self,
        goal_id: &str,
        limit: usize,
    ) -> Result<Vec<AssessmentIteration>>;
    async fn recover_state(&self, goal_id: &str) -> Result<Option<Assessment>>;
}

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
    pub fn stop_reason(&self) -> Option<String> {
        if self.converged {
            Some("stop rule converged".to_string())
        } else {
            None
        }
    }
}

pub fn is_valid_direction(direction: &str) -> bool {
    matches!(direction, "increase" | "decrease")
}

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
