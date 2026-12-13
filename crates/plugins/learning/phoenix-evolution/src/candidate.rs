use serde::{Deserialize, Serialize};

use crate::config::TargetKind;
use crate::constraints::ConstraintResult;
use crate::fitness::FitnessScore;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateState {
    Proposed,
    Evaluated,
    Rejected,
    Selected,
    Approved,
    Promoted,
    Superseded,
    RolledBack,
}

impl CandidateState {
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    pub id: String,
    pub experiment_id: String,
    pub iteration: usize,
    pub target_kind: TargetKind,
    pub target_name: String,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    pub score: Option<FitnessScore>,
    #[serde(default)]
    pub composite: Option<f64>,
    #[serde(default)]
    pub constraints: Vec<ConstraintResult>,
    pub state: CandidateState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rejection_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rationale: Option<String>,
}

impl Candidate {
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

    pub fn is_valid(&self) -> bool {
        self.constraints.iter().all(|constraint| constraint.passed)
    }

    pub fn score(&self) -> f64 {
        self.composite.unwrap_or(0.0)
    }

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

/// Stable SHA-256 digest of a candidate's content.
///
/// The digest is compare-and-set evidence: a reviewer records the digest of
/// the candidate it inspected, and a later reader can recompute it from the
/// immutable candidate row to prove the decision was made about exactly that
/// content. Mutable fields (state, rejection reason) are deliberately excluded.
pub fn candidate_digest(candidate: &Candidate) -> String {
    use sha2::{Digest, Sha256};

    let score = candidate
        .score
        .as_ref()
        .and_then(|score| serde_json::to_string(score).ok())
        .unwrap_or_default();
    let constraints = serde_json::to_string(&candidate.constraints).unwrap_or_default();
    let composite = candidate
        .composite
        .map(|value| value.to_bits().to_string())
        .unwrap_or_default();
    let iteration = candidate.iteration.to_string();
    let mut hasher = Sha256::new();
    for field in [
        candidate.id.as_str(),
        candidate.experiment_id.as_str(),
        candidate.target_kind.as_str(),
        candidate.target_name.as_str(),
        candidate.body.as_str(),
        candidate.parent_id.as_deref().unwrap_or_default(),
        score.as_str(),
        constraints.as_str(),
        composite.as_str(),
        iteration.as_str(),
    ] {
        hasher.update(format!("{}:", field.len()).as_bytes());
        hasher.update(field.as_bytes());
    }
    format!("{:x}", hasher.finalize())
}

pub fn select_best(candidates: &[Candidate]) -> Option<&Candidate> {
    candidates
        .iter()
        .filter(|candidate| candidate.is_valid() && candidate.state != CandidateState::Rejected)
        .max_by(|left, right| {
            left.score()
                .partial_cmp(&right.score())
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| right.iteration.cmp(&left.iteration))
        })
}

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
