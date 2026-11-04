//! The adaptive recursion.
//!
//! A recursion that runs a fixed number of iterations is either wasting time or stopping
//! early. The adaptive recursion stops when it has nothing left to learn: it measures
//! how much the last iteration improved on the best so far, it estimates how complex
//! the candidate has become, and it stops when the improvement has fallen below the
//! threshold or the complexity has passed the budget.
//!
//! The base bundle may be overridden. A run normally starts from the target's current
//! body; naming a bundle starts it from that exact content instead, so a run can be
//! repeated against a known starting point.

use serde::{Deserialize, Serialize};

/// How complex a candidate has become.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ComplexityEstimate {
    /// The size of the body, in bytes.
    pub bytes: usize,
    /// The number of lines.
    pub lines: usize,
    /// The number of the words that carry meaning.
    pub words: usize,
    /// The score the budget is compared against.
    pub score: f64,
}

/// Estimate how complex a body is.
///
/// The score is the length of the body plus a weight for its structure, so a body that
/// grew by a hundred lines scores higher than one that grew by a hundred words on the
/// same line. A body that is emptied scores zero.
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

/// The improvement of a score over the best score so far.
///
/// A first score has nothing to improve on, so it counts as no improvement. A negative
/// improvement is a regression and is reported as one.
pub fn marginal_improvement(previous: Option<f64>, current: f64) -> f64 {
    match previous {
        Some(previous) => current - previous,
        None => 0.0,
    }
}

/// What the recursion should do next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecursionAction {
    /// Run another iteration.
    Continue,
    /// Stop the recursion.
    Stop,
}

/// The decision the recursion made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecursionDecision {
    /// What to do.
    pub action: RecursionAction,
    /// Why.
    pub reason: String,
    /// How much the last iteration improved on the best so far.
    pub marginal_improvement: f64,
    /// How complex the candidate is.
    pub complexity: ComplexityEstimate,
}

/// The state the decision is made from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecursionState {
    /// How many iterations have run.
    pub iteration: usize,
    /// The most iterations the recursion may run.
    pub max_iterations: usize,
    /// The best score so far.
    pub best_score: Option<f64>,
    /// The score of the last iteration.
    pub last_score: Option<f64>,
    /// How complex the candidate is.
    pub complexity: ComplexityEstimate,
    /// The largest complexity score the recursion tolerates.
    pub max_complexity: f64,
    /// The smallest improvement that counts as progress.
    pub min_improvement: f64,
    /// The time, in seconds since the epoch, before which nothing may change.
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

/// Decide whether the recursion continues.
///
/// The order of the checks matters: a spent budget and an elapsed cooldown stop the
/// recursion before anything is measured, because there is nothing to measure it for.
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
        // The values are exactly representable in binary floating point, so the
        // subtraction is exact and the equality is honest.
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
