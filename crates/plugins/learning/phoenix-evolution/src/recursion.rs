use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ComplexityEstimate {
    pub bytes: usize,
    pub lines: usize,
    pub words: usize,
    pub score: f64,
}

pub fn estimate_complexity(body: &str) -> ComplexityEstimate {
    let bytes = body.len();
    let lines = body.lines().count();
    let words = body.split_whitespace().count();
    let score = bytes as f64 + (lines as f64) * 32.0 + (words as f64) * 4.0;
    ComplexityEstimate {
        bytes,
        lines,
        words,
        score,
    }
}

pub fn marginal_improvement(previous: Option<f64>, current: f64) -> f64 {
    match previous {
        Some(previous) => current - previous,
        None => 0.0,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecursionAction {
    Continue,
    Stop,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecursionDecision {
    pub action: RecursionAction,
    pub reason: String,
    pub marginal_improvement: f64,
    pub complexity: ComplexityEstimate,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecursionState {
    pub iteration: usize,
    pub max_iterations: usize,
    pub best_score: Option<f64>,
    pub last_score: Option<f64>,
    pub complexity: ComplexityEstimate,
    pub max_complexity: f64,
    pub min_improvement: f64,
    #[serde(default)]
    pub cooldown_until: Option<i64>,
}

impl Default for RecursionState {
    fn default() -> Self {
        Self {
            iteration: 0,
            max_iterations: 10,
            best_score: None,
            last_score: None,
            complexity: estimate_complexity(""),
            max_complexity: 64_000.0,
            min_improvement: 0.01,
            cooldown_until: None,
        }
    }
}

pub fn decide(state: &RecursionState, now: i64) -> RecursionDecision {
    let improvement = marginal_improvement(state.best_score, state.last_score.unwrap_or(0.0));
    let mut stop = |reason: String| RecursionDecision {
        action: RecursionAction::Stop,
        reason,
        marginal_improvement: improvement,
        complexity: state.complexity,
    };
    if state.iteration >= state.max_iterations {
        return stop(format!(
            "the iteration budget is spent: {} of {}",
            state.iteration, state.max_iterations
        ));
    }
    if let Some(until) = state.cooldown_until {
        if now < until {
            return stop(format!(
                "the cooldown has not elapsed: it ends at {until} and it is now {now}"
            ));
        }
    }
    if state.complexity.score > state.max_complexity {
        return stop(format!(
            "the candidate grew past the complexity budget: {:.1} against {:.1}",
            state.complexity.score, state.max_complexity
        ));
    }
    if state.iteration > 0 && improvement < state.min_improvement {
        return stop(format!(
            "the last iteration improved by {improvement:.4}, which is below the threshold {:.4}",
            state.min_improvement
        ));
    }
    RecursionDecision {
        action: RecursionAction::Continue,
        reason: format!(
            "the last iteration improved by {improvement:.4} and the candidate is within the budget"
        ),
        marginal_improvement: improvement,
        complexity: state.complexity,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_complex_body_scores_higher_than_a_short_one() {
        let short = estimate_complexity("fn main() {}");
        let long = estimate_complexity("fn main() {\n    let x = 1;\n    let y = 2;\n}\n");
        assert!(long.score > short.score);
        assert_eq!(short.lines, 1);
    }

    #[test]
    fn the_first_score_improves_on_nothing() {
        assert_eq!(marginal_improvement(None, 0.9), 0.0);
        assert_eq!(marginal_improvement(Some(0.5), 0.75), 0.25);
        assert_eq!(marginal_improvement(Some(0.5), 0.25), -0.25);
    }

    #[test]
    fn the_recursion_stops_when_the_budget_is_spent() {
        let state = RecursionState {
            iteration: 10,
            max_iterations: 10,
            ..RecursionState::default()
        };
        let decision = decide(&state, 0);
        assert_eq!(decision.action, RecursionAction::Stop);
        assert!(decision.reason.contains("iteration budget"));
    }

    #[test]
    fn the_recursion_stops_when_the_improvement_falls_below_the_threshold() {
        let state = RecursionState {
            iteration: 3,
            max_iterations: 10,
            best_score: Some(0.8),
            last_score: Some(0.801),
            min_improvement: 0.01,
            ..RecursionState::default()
        };
        let decision = decide(&state, 0);
        assert_eq!(decision.action, RecursionAction::Stop);
        assert!(decision.reason.contains("threshold"));
    }

    #[test]
    fn the_recursion_stops_when_the_cooldown_has_not_elapsed() {
        let state = RecursionState {
            iteration: 1,
            max_iterations: 10,
            cooldown_until: Some(100),
            ..RecursionState::default()
        };
        let decision = decide(&state, 50);
        assert_eq!(decision.action, RecursionAction::Stop);
        assert!(decision.reason.contains("cooldown"));
    }

    #[test]
    fn the_recursion_stops_when_the_candidate_grows_past_the_budget() {
        let state = RecursionState {
            iteration: 1,
            max_iterations: 10,
            complexity: ComplexityEstimate {
                bytes: 100_000,
                lines: 2_000,
                words: 10_000,
                score: 200_000.0,
            },
            max_complexity: 64_000.0,
            ..RecursionState::default()
        };
        let decision = decide(&state, 0);
        assert_eq!(decision.action, RecursionAction::Stop);
        assert!(decision.reason.contains("complexity budget"));
    }

    #[test]
    fn the_recursion_continues_while_it_is_learning() {
        let state = RecursionState {
            iteration: 1,
            max_iterations: 10,
            best_score: Some(0.5),
            last_score: Some(0.7),
            min_improvement: 0.01,
            ..RecursionState::default()
        };
        assert_eq!(decide(&state, 0).action, RecursionAction::Continue);
    }
}
