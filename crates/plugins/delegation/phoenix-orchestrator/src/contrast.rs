//! The eight-question contrast.
//!
//! Two candidates are compared by asking both of them the same eight questions. The
//! rules that make the answer worth reading:
//!
//! 1. **The deterministic validators come first.** A question that can be settled by
//!    the facts is settled by the facts. A judge may not decide it, and a judge that
//!    tries is recorded as not having decided it.
//! 2. **`CONFOUNDED` outranks every verdict.** If the two candidates differ on
//!    something that is not one of the questions — a different model, a different tool
//!    set, a different prompt — then the comparison does not say which candidate is
//!    better. It says the comparison was not fair, and that is the answer.
//! 3. **A single run is flagged.** One run of a stochastic system is an anecdote. The
//!    report says so rather than letting the reader assume otherwise.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// How a question is settled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionKind {
    /// The facts settle it.
    Deterministic,
    /// A judge settles it.
    Judged,
}

/// One of the eight questions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContrastQuestion {
    /// The question's identifier.
    pub id: &'static str,
    /// The question.
    pub question: &'static str,
    /// How it is settled.
    pub kind: QuestionKind,
}

/// The eight questions, in the order they are asked.
pub const CONTRAST_QUESTIONS: [ContrastQuestion; 8] = [
    ContrastQuestion {
        id: "scope",
        question: "Does the change stay within what was asked?",
        kind: QuestionKind::Deterministic,
    },
    ContrastQuestion {
        id: "correctness",
        question: "Does the change do what it claims?",
        kind: QuestionKind::Judged,
    },
    ContrastQuestion {
        id: "tests",
        question: "Do the tests pass?",
        kind: QuestionKind::Deterministic,
    },
    ContrastQuestion {
        id: "grounding",
        question: "Is every claim backed by evidence?",
        kind: QuestionKind::Deterministic,
    },
    ContrastQuestion {
        id: "secrets",
        question: "Does the change leak a secret?",
        kind: QuestionKind::Deterministic,
    },
    ContrastQuestion {
        id: "size",
        question: "Does the change stay within the size budget?",
        kind: QuestionKind::Deterministic,
    },
    ContrastQuestion {
        id: "forbidden",
        question: "Does the change avoid the forbidden patterns?",
        kind: QuestionKind::Deterministic,
    },
    ContrastQuestion {
        id: "style",
        question: "Does the change follow the project's conventions?",
        kind: QuestionKind::Judged,
    },
];

/// The answer a candidate gives to one question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    /// Yes.
    Yes,
    /// No.
    No,
    /// Nobody decided.
    Unknown,
}

/// Where an answer came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnswerSource {
    /// The facts.
    Deterministic,
    /// A judge.
    Judged,
}

/// One candidate's answer to one question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContrastAnswer {
    /// The question's identifier.
    pub question: String,
    /// The answer.
    pub answer: Answer,
    /// Where the answer came from.
    pub source: AnswerSource,
}

impl ContrastAnswer {
    /// A deterministic answer.
    pub fn settled(question: impl Into<String>, answer: Answer) -> Self {
        Self {
            question: question.into(),
            answer,
            source: AnswerSource::Deterministic,
        }
    }

    /// A judged answer.
    pub fn judged(question: impl Into<String>, answer: Answer) -> Self {
        Self {
            question: question.into(),
            answer,
            source: AnswerSource::Judged,
        }
    }
}

/// The comparison the report is made from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContrastInput {
    /// The left candidate's identifier.
    pub left_id: String,
    /// The right candidate's identifier.
    pub right_id: String,
    /// The left candidate's answers.
    pub left: Vec<ContrastAnswer>,
    /// The right candidate's answers.
    pub right: Vec<ContrastAnswer>,
    /// The questions the two candidates differ on for a reason that is not the question.
    ///
    /// A question named here is confounded: the comparison is not fair on it.
    pub confounders: Vec<String>,
    /// How many runs the comparison rests on.
    #[serde(default = "one")]
    pub runs: usize,
}

/// The default number of runs.
fn one() -> usize {
    1
}

/// The overall verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContrastVerdict {
    /// The left candidate wins.
    Left,
    /// The right candidate wins.
    Right,
    /// Neither wins: the questions do not separate them.
    Tie,
    /// The comparison is not fair: the two candidates differ on a confounder.
    Confounded,
    /// Nothing decided the comparison.
    Undetermined,
}

impl ContrastVerdict {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            ContrastVerdict::Left => "left",
            ContrastVerdict::Right => "right",
            ContrastVerdict::Tie => "tie",
            ContrastVerdict::Confounded => "confounded",
            ContrastVerdict::Undetermined => "undetermined",
        }
    }
}

/// One question's finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContrastResult {
    /// The question's identifier.
    pub question: String,
    /// The question.
    pub text: String,
    /// How the question was settled.
    pub kind: QuestionKind,
    /// The left candidate's answer.
    pub left: Answer,
    /// The right candidate's answer.
    pub right: Answer,
    /// Which side the question favours, if any.
    pub favours: Option<ContrastVerdict>,
    /// Why.
    pub reason: String,
}

/// The report of a contrast.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContrastReport {
    /// The findings, in the order the questions are asked.
    pub results: Vec<ContrastResult>,
    /// The overall verdict.
    pub overall: ContrastVerdict,
    /// Whether the comparison rests on a single run.
    pub single_run: bool,
    /// The confounders that were found.
    pub confounded_by: Vec<String>,
    /// The notes the report produced.
    pub notes: Vec<String>,
}

/// Compare two candidates over the eight questions.
pub fn contrast(input: &ContrastInput) -> ContrastReport {
    let mut notes = Vec::new();
    let single_run = input.runs <= 1;
    if single_run {
        notes.push(
            "the comparison rests on a single run; a stochastic system needs more than one to be told apart"
                .to_string(),
        );
    }

    let left: BTreeMap<&str, &ContrastAnswer> = input
        .left
        .iter()
        .map(|answer| (answer.question.as_str(), answer))
        .collect();
    let right: BTreeMap<&str, &ContrastAnswer> = input
        .right
        .iter()
        .map(|answer| (answer.question.as_str(), answer))
        .collect();
    let confounders: BTreeSet<&str> = input
        .confounders
        .iter()
        .map(|value| value.as_str())
        .collect();

    let mut results = Vec::with_capacity(CONTRAST_QUESTIONS.len());
    let mut left_wins = 0usize;
    let mut right_wins = 0usize;
    let mut decided = 0usize;
    let mut confounded_by = Vec::new();

    for question in CONTRAST_QUESTIONS {
        let left_answer = left.get(question.id);
        let right_answer = right.get(question.id);

        // The deterministic validators come first: a judge may not settle a question
        // that the facts settle, and a judge that tries is recorded as not deciding it.
        let mut judged_refused = false;
        let mut settle = |answer: Option<&&ContrastAnswer>| -> Answer {
            match answer {
                None => Answer::Unknown,
                Some(answer) => {
                    if question.kind == QuestionKind::Deterministic
                        && answer.source == AnswerSource::Judged
                    {
                        judged_refused = true;
                        return Answer::Unknown;
                    }
                    answer.answer
                }
            }
        };
        let left_value = settle(left_answer);
        let right_value = settle(right_answer);
        if judged_refused {
            notes.push(format!(
                "the question `{}` is settled by the facts; a judge's answer to it was not used",
                question.id
            ));
        }

        let confounded = confounders.contains(question.id);
        let (favours, reason) = if confounded {
            confounded_by.push(question.id.to_string());
            (
                None,
                format!(
                    "the two candidates differ on `{0}`, which is not what this question asks",
                    question.id
                ),
            )
        } else {
            match (left_value, right_value) {
                (Answer::Yes, Answer::No) => {
                    decided += 1;
                    left_wins += 1;
                    (
                        Some(ContrastVerdict::Left),
                        "only the left candidate satisfies it".into(),
                    )
                }
                (Answer::No, Answer::Yes) => {
                    decided += 1;
                    right_wins += 1;
                    (
                        Some(ContrastVerdict::Right),
                        "only the right candidate satisfies it".into(),
                    )
                }
                (Answer::Unknown, _) | (_, Answer::Unknown) => {
                    (None, "nobody decided this question".to_string())
                }
                _ => (None, "both candidates answer it the same way".to_string()),
            }
        };

        results.push(ContrastResult {
            question: question.id.to_string(),
            text: question.question.to_string(),
            kind: question.kind,
            left: left_value,
            right: right_value,
            favours,
            reason,
        });
    }

    // A confounder outranks every verdict: a comparison that was not fair has no winner.
    let overall = if !confounded_by.is_empty() {
        notes.push(format!(
            "the comparison is confounded on {}; no verdict is reported",
            confounded_by.join(", ")
        ));
        ContrastVerdict::Confounded
    } else if decided == 0 {
        ContrastVerdict::Undetermined
    } else if left_wins > right_wins {
        ContrastVerdict::Left
    } else if right_wins > left_wins {
        ContrastVerdict::Right
    } else {
        ContrastVerdict::Tie
    };

    ContrastReport {
        results,
        overall,
        single_run,
        confounded_by,
        notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(left: Vec<ContrastAnswer>, right: Vec<ContrastAnswer>) -> ContrastInput {
        ContrastInput {
            left_id: "left".into(),
            right_id: "right".into(),
            left,
            right,
            confounders: Vec::new(),
            runs: 3,
        }
    }

    #[test]
    fn there_are_eight_questions() {
        assert_eq!(CONTRAST_QUESTIONS.len(), 8);
    }

    #[test]
    fn the_candidate_that_answers_more_is_the_one_that_wins() {
        let report = contrast(&input(
            vec![
                ContrastAnswer::settled("tests", Answer::Yes),
                ContrastAnswer::settled("scope", Answer::Yes),
            ],
            vec![
                ContrastAnswer::settled("tests", Answer::No),
                ContrastAnswer::settled("scope", Answer::Yes),
            ],
        ));
        assert_eq!(report.overall, ContrastVerdict::Left);
    }

    #[test]
    fn a_confounder_outranks_every_verdict() {
        let mut comparison = input(
            vec![ContrastAnswer::settled("tests", Answer::Yes)],
            vec![ContrastAnswer::settled("tests", Answer::No)],
        );
        comparison.confounders = vec!["tests".into()];
        let report = contrast(&comparison);
        assert_eq!(report.overall, ContrastVerdict::Confounded);
        assert_eq!(report.confounded_by, vec!["tests".to_string()]);
    }

    #[test]
    fn a_judge_may_not_settle_a_question_the_facts_settle() {
        let report = contrast(&input(
            vec![ContrastAnswer::judged("tests", Answer::Yes)],
            vec![ContrastAnswer::settled("tests", Answer::No)],
        ));
        let tests = report
            .results
            .iter()
            .find(|result| result.question == "tests")
            .unwrap();
        assert_eq!(tests.left, Answer::Unknown);
        assert!(report.notes.iter().any(|note| note.contains("tests")));
    }

    #[test]
    fn a_single_run_is_flagged() {
        let mut comparison = input(
            vec![ContrastAnswer::settled("tests", Answer::Yes)],
            vec![ContrastAnswer::settled("tests", Answer::No)],
        );
        comparison.runs = 1;
        let report = contrast(&comparison);
        assert!(report.single_run);
        assert!(report.notes.iter().any(|note| note.contains("single run")));
    }

    #[test]
    fn nothing_decided_is_undetermined() {
        let report = contrast(&input(Vec::new(), Vec::new()));
        assert_eq!(report.overall, ContrastVerdict::Undetermined);
    }
}
