//! Candidates: the alternative instructions an optimisation run produces.
//!
//! A candidate is *text*, never code. It carries the score it earned, the constraints it
//! satisfied, the candidate it was derived from and the reason it was rejected, so the history
//! of a run is reconstructable from the registry alone.

use serde::{Deserialize, Serialize};

use crate::config::TargetKind;
use crate::constraints::ConstraintResult;
use crate::fitness::FitnessScore;

/// The lifecycle of a candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateState {
    /// Proposed but not yet evaluated.
    Proposed,
    /// Evaluated and valid.
    Evaluated,
    /// Rejected: a constraint failed, or it regressed against the baseline.
    Rejected,
    /// The best candidate so far.
    Selected,
    /// Approved for promotion.
    Approved,
    /// Live in production.
    Promoted,
    /// Superseded by a later promotion.
    Superseded,
    /// Restored after a rollback.
    RolledBack,
}

impl CandidateState {
    /// The stable wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            CandidateState::Proposed => "proposed",
            CandidateState::Evaluated => "evaluated",
            CandidateState::Rejected => "rejected",
            CandidateState::Selected => "selected",
            CandidateState::Approved => "approved",
            CandidateState::Promoted => "promoted",
            CandidateState::Superseded => "superseded",
            CandidateState::RolledBack => "rolled_back",
        }
    }

    /// Parse a state name.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "proposed" => Some(CandidateState::Proposed),
            "evaluated" => Some(CandidateState::Evaluated),
            "rejected" => Some(CandidateState::Rejected),
            "selected" => Some(CandidateState::Selected),
            "approved" => Some(CandidateState::Approved),
            "promoted" => Some(CandidateState::Promoted),
            "superseded" => Some(CandidateState::Superseded),
            "rolled_back" => Some(CandidateState::RolledBack),
            _ => None,
        }
    }
}

/// One candidate version.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    /// The candidate's identifier.
    pub id: String,
    /// The experiment that produced it.
    pub experiment_id: String,
    /// The iteration that produced it.
    pub iteration: usize,
    /// The kind of artifact it is.
    pub target_kind: TargetKind,
    /// The artifact's name.
    pub target_name: String,
    /// The candidate's text.
    pub body: String,
    /// The candidate it was derived from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    /// The score it earned.
    pub score: Option<FitnessScore>,
    /// The composite score, kept separately so a comparison does not need the whole score.
    #[serde(default)]
    pub composite: Option<f64>,
    /// The constraints it satisfied or failed.
    #[serde(default)]
    pub constraints: Vec<ConstraintResult>,
    /// Its lifecycle state.
    pub state: CandidateState,
    /// Why it was rejected, if it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rejection_reason: Option<String>,
    /// The reflection that produced it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rationale: Option<String>,
}

impl Candidate {
    /// Build a proposed candidate.
    pub fn proposed(
        id: impl Into<String>,
        experiment_id: impl Into<String>,
        iteration: usize,
        target_kind: TargetKind,
        target_name: impl Into<String>,
        body: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            experiment_id: experiment_id.into(),
            iteration,
            target_kind,
            target_name: target_name.into(),
            body: body.into(),
            parent_id: None,
            score: None,
            composite: None,
            constraints: Vec::new(),
            state: CandidateState::Proposed,
            rejection_reason: None,
            rationale: None,
        }
    }

    /// Whether the candidate is valid: every constraint passed.
    pub fn is_valid(&self) -> bool {
        self.constraints.iter().all(|constraint| constraint.passed)
    }

    /// The composite score, or zero when the candidate was never evaluated.
    pub fn score(&self) -> f64 {
        self.composite.unwrap_or(0.0)
    }

    /// A one-line description used in the run report.
    pub fn summary(&self) -> String {
        format!(
            "candidate {} (iteration {}, score {:.3}, {})",
            self.id,
            self.iteration,
            self.score(),
            self.state.as_str()
        )
    }
}

/// Compares candidates and selects the best.
///
/// Selection is by composite score, with a tie broken by the candidate that was produced
/// earlier — the first candidate wins a tie, so a run is reproducible.
pub fn select_best(candidates: &[Candidate]) -> Option<&Candidate> {
    candidates
        .iter()
        .filter(|candidate| candidate.is_valid() && candidate.state != CandidateState::Rejected)
        .max_by(|left, right| {
            left.score()
                .partial_cmp(&right.score())
                .unwrap_or(std::cmp::Ordering::Equal)
                // `max_by` returns the *last* maximum, so the comparison is reversed to keep the
                // earliest candidate on a tie.
                .then_with(|| right.iteration.cmp(&left.iteration))
        })
}

/// Selects a Pareto front over several objectives.
///
/// A candidate is on the front when no other candidate is at least as good on every objective
/// and strictly better on one. This is the multi-objective selection the reference describes
/// for GEPA; Phoenix exposes the same rule over the fitness dimensions.
pub fn pareto_front(candidates: &[Candidate]) -> Vec<&Candidate> {
    let objectives = |candidate: &Candidate| {
        let score = candidate.score.as_ref();
        (
            score.map(|s| s.correctness).unwrap_or(0.0),
            score.map(|s| s.procedure_following).unwrap_or(0.0),
            score.map(|s| s.conciseness).unwrap_or(0.0),
        )
    };
    candidates
        .iter()
        .filter(|candidate| candidate.is_valid())
        .filter(|candidate| {
            let candidate_objectives = objectives(candidate);
            !candidates
                .iter()
                .filter(|other| other.is_valid())
                .any(|other| {
                    if std::ptr::eq(other, *candidate) {
                        return false;
                    }
                    let other_objectives = objectives(other);
                    let at_least_as_good = other_objectives.0 >= candidate_objectives.0
                        && other_objectives.1 >= candidate_objectives.1
                        && other_objectives.2 >= candidate_objectives.2;
                    let strictly_better = other_objectives.0 > candidate_objectives.0
                        || other_objectives.1 > candidate_objectives.1
                        || other_objectives.2 > candidate_objectives.2;
                    at_least_as_good && strictly_better
                })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(id: &str, iteration: usize, composite: f64) -> Candidate {
        let mut candidate =
            Candidate::proposed(id, "exp-1", iteration, TargetKind::Skill, "release", "body");
        candidate.composite = Some(composite);
        candidate.state = CandidateState::Evaluated;
        candidate
    }

    #[test]
    fn the_best_candidate_wins() {
        let candidates = vec![
            candidate("a", 0, 0.4),
            candidate("b", 1, 0.9),
            candidate("c", 2, 0.6),
        ];
        assert_eq!(select_best(&candidates).unwrap().id, "b");
    }

    #[test]
    fn a_rejected_candidate_never_wins() {
        let mut rejected = candidate("a", 0, 0.99);
        rejected.state = CandidateState::Rejected;
        let candidates = vec![rejected, candidate("b", 1, 0.5)];
        assert_eq!(select_best(&candidates).unwrap().id, "b");
    }

    #[test]
    fn a_candidate_that_failed_a_constraint_never_wins() {
        let mut invalid = candidate("a", 0, 0.99);
        invalid.constraints.push(ConstraintResult {
            passed: false,
            constraint_name: "size_limit".into(),
            message: "too big".into(),
            details: None,
        });
        let candidates = vec![invalid, candidate("b", 1, 0.5)];
        assert_eq!(select_best(&candidates).unwrap().id, "b");
    }

    #[test]
    fn a_tie_keeps_the_earlier_candidate() {
        let candidates = vec![candidate("a", 0, 0.5), candidate("b", 1, 0.5)];
        assert_eq!(select_best(&candidates).unwrap().id, "a");
    }

    #[test]
    fn the_pareto_front_keeps_candidates_that_are_good_on_different_objectives() {
        let mut strong_correctness = candidate("a", 0, 0.0);
        strong_correctness.score = Some(FitnessScore {
            correctness: 1.0,
            procedure_following: 0.2,
            conciseness: 0.2,
            length_penalty: 0.0,
            feedback: String::new(),
        });
        let mut strong_conciseness = candidate("b", 1, 0.0);
        strong_conciseness.score = Some(FitnessScore {
            correctness: 0.2,
            procedure_following: 0.2,
            conciseness: 1.0,
            length_penalty: 0.0,
            feedback: String::new(),
        });
        let population = [strong_correctness, strong_conciseness];
        let front = pareto_front(&population);
        assert_eq!(front.len(), 2);
    }

    #[test]
    fn a_dominated_candidate_is_not_on_the_front() {
        let mut good = candidate("a", 0, 0.0);
        good.score = Some(FitnessScore {
            correctness: 1.0,
            procedure_following: 1.0,
            conciseness: 1.0,
            length_penalty: 0.0,
            feedback: String::new(),
        });
        let mut dominated = candidate("b", 1, 0.0);
        dominated.score = Some(FitnessScore {
            correctness: 0.1,
            procedure_following: 0.1,
            conciseness: 0.1,
            length_penalty: 0.0,
            feedback: String::new(),
        });
        let population = [good, dominated];
        let front = pareto_front(&population);
        assert_eq!(front.len(), 1);
        assert_eq!(front[0].id, "a");
    }
}
