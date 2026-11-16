use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionKind {
    Deterministic,
    Judged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContrastQuestion {
    pub id: &'static str,
    pub question: &'static str,
    pub kind: QuestionKind,
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Yes,
    No,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnswerSource {
    Deterministic,
    Judged,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContrastAnswer {
    pub question: String,
    pub answer: Answer,
    pub source: AnswerSource,
}

impl ContrastAnswer {
    pub fn settled(question: impl Into<String>, answer: Answer) -> Self {
        Self {
            question: question.into(),
            answer,
            source: AnswerSource::Deterministic,
        }
    }

    pub fn judged(question: impl Into<String>, answer: Answer) -> Self {
        Self {
            question: question.into(),
            answer,
            source: AnswerSource::Judged,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContrastInput {
    pub left_id: String,
    pub right_id: String,
    pub left: Vec<ContrastAnswer>,
    pub right: Vec<ContrastAnswer>,
    pub confounders: Vec<String>,
    #[serde(default = "one")]
    pub runs: usize,
}

fn one() -> usize {
    1
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContrastVerdict {
    Left,
    Right,
    Tie,
    Confounded,
    Undetermined,
}

impl ContrastVerdict {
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContrastResult {
    pub question: String,
    pub text: String,
    pub kind: QuestionKind,
    pub left: Answer,
    pub right: Answer,
    pub favours: Option<ContrastVerdict>,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContrastReport {
    pub results: Vec<ContrastResult>,
    pub overall: ContrastVerdict,
    pub single_run: bool,
    pub confounded_by: Vec<String>,
    pub notes: Vec<String>,
}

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
