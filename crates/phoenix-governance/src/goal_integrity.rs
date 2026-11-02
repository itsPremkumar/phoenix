//! Goal integrity and safety invariant checks.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoalIntegrityReport {
    pub goal_id: String,
    pub is_sound: bool,
    pub violations: Vec<String>,
}

pub fn check_goal_soundness(goal_id: &str, state: &str) -> GoalIntegrityReport {
    let mut violations = Vec::new();
    if state == "completed" && goal_id.is_empty() {
        violations.push("Empty goal id on completed goal".to_string());
    }
    GoalIntegrityReport {
        goal_id: goal_id.to_string(),
        is_sound: violations.is_empty(),
        violations,
    }
}
