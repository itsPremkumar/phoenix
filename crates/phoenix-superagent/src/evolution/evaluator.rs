//! Execution Failure & Friction Evaluator.
//!
//! Continuously observes tool calls, agent execution passes, retries, and failures
//! across tickets to identify structural friction points, systemic bottlenecks,
//! and missing tool capabilities.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrictionSeverity {
    Notice,
    Warning,
    Critical,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrictionPoint {
    pub id: String,
    pub pattern: String,
    pub severity: FrictionSeverity,
    pub occurrences: u32,
    pub affected_tickets: Vec<String>,
    pub proposed_solution: String,
    pub detected_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
}

#[derive(Default)]
pub struct EvolutionEvaluator {
    friction_points: HashMap<String, FrictionPoint>,
}

impl EvolutionEvaluator {
    pub fn new() -> Self {
        Self {
            friction_points: HashMap::new(),
        }
    }

    /// Records a detected error or friction pattern during ticket execution.
    pub fn record_friction(
        &mut self,
        pattern: impl Into<String>,
        ticket_id: impl Into<String>,
        suggested_solution: impl Into<String>,
    ) {
        let pattern = pattern.into();
        let ticket_id = ticket_id.into();
        let suggested_solution = suggested_solution.into();
        let now = Utc::now();

        if let Some(existing) = self.friction_points.get_mut(&pattern) {
            existing.occurrences += 1;
            existing.last_seen_at = now;
            if !existing.affected_tickets.contains(&ticket_id) {
                existing.affected_tickets.push(ticket_id);
            }
            if existing.occurrences >= 5 {
                existing.severity = FrictionSeverity::Critical;
            } else if existing.occurrences >= 2 {
                existing.severity = FrictionSeverity::Warning;
            }
        } else {
            let fp = FrictionPoint {
                id: format!("frict_{}", uuid::Uuid::new_v4().simple()),
                pattern: pattern.clone(),
                severity: FrictionSeverity::Notice,
                occurrences: 1,
                affected_tickets: vec![ticket_id],
                proposed_solution: suggested_solution,
                detected_at: now,
                last_seen_at: now,
            };
            self.friction_points.insert(pattern, fp);
        }
    }

    /// Returns all identified critical friction points requiring skill or plugin synthesis.
    pub fn get_critical_points(&self) -> Vec<&FrictionPoint> {
        self.friction_points
            .values()
            .filter(|fp| fp.severity == FrictionSeverity::Critical || fp.occurrences >= 3)
            .collect()
    }

    pub fn total_friction_points(&self) -> usize {
        self.friction_points.len()
    }
}
