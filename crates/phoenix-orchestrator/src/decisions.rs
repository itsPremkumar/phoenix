//! The typed decision models.
//!
//! A decision is made under a model, and the model decides what an answer is allowed to
//! look like. A choice names one of a fixed set of options; a score falls inside a fixed
//! range; a noul is an abstention and carries no answer at all.
//!
//! The point of typing the answer is that a decision cannot be read back as if it had
//! been made under a different model. A score of `0.8` is not a choice of `"0.8"`, and a
//! choice of `"yes"` is not a noul that happens to have a value. The record carries the
//! model it was made under, and a reader that asks for a different model is told so.

use serde::{Deserialize, Serialize};

/// The model a decision is made under.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DecisionModel {
    /// Pick exactly one of the named options.
    Choice {
        /// The options that may be picked.
        options: Vec<String>,
    },
    /// Give a score inside the range.
    Score {
        /// The lowest score the model admits.
        min: f64,
        /// The highest score the model admits.
        max: f64,
    },
    /// Abstain. No answer is given.
    Noul,
}

impl DecisionModel {
    /// The stable wire name of the model's kind.
    pub fn kind(&self) -> &'static str {
        match self {
            DecisionModel::Choice { .. } => "choice",
            DecisionModel::Score { .. } => "score",
            DecisionModel::Noul => "noul",
        }
    }
}

/// The answer to a decision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum DecisionAnswer {
    /// One of the model's options.
    Choice(String),
    /// A score inside the model's range.
    Score(f64),
    /// No answer.
    Noul,
}

impl DecisionAnswer {
    /// The stable wire name of the answer's kind.
    pub fn kind(&self) -> &'static str {
        match self {
            DecisionAnswer::Choice(_) => "choice",
            DecisionAnswer::Score(_) => "score",
            DecisionAnswer::Noul => "noul",
        }
    }
}

/// Why a decision was refused.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum DecisionRefusal {
    /// The choice model has no options, so nothing can be picked.
    EmptyChoice,
    /// The answer is not one of the model's options.
    UnknownOption {
        /// The option that was named.
        option: String,
    },
    /// The score is outside the model's range.
    ScoreOutOfRange {
        /// The score that was given.
        score: f64,
        /// The lowest score the model admits.
        min: f64,
        /// The highest score the model admits.
        max: f64,
    },
    /// The answer does not belong to the model.
    ModelMismatch {
        /// The kind of answer the model admits.
        expected: String,
        /// The kind of answer that was given.
        got: String,
    },
    /// A model that abstains was given an answer.
    AbstainedWithAnswer,
    /// The confidence is not a number between zero and one.
    InvalidConfidence {
        /// The confidence that was given.
        confidence: f64,
    },
    /// The threshold is not a number between zero and one.
    InvalidThreshold {
        /// The threshold that was given.
        threshold: f64,
    },
}

/// A decision that was made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DecisionRecord {
    /// The model the decision was made under.
    pub model: DecisionModel,
    /// The answer that was given.
    pub answer: DecisionAnswer,
    /// Why the decision is valid.
    pub reason: String,
}

impl DecisionRecord {
    /// Whether the decision was made under the given model.
    ///
    /// The comparison is on the kind, not on the contents: a choice over a different set
    /// of options is still a choice, and the reader that wants to know the options gets
    /// them from the record.
    pub fn is_under(&self, model: &DecisionModel) -> bool {
        self.model.kind() == model.kind()
    }
}

/// A decision and the confidence it was made with.
///
/// A decision that arrived with low confidence is not thrown away and it is not acted on
/// either: it falls back to a deterministic answer, and the record says which answer was
/// taken and why.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GatedDecision {
    /// The decision that was made.
    pub record: DecisionRecord,
    /// The confidence the answer came with.
    pub confidence: f64,
    /// Whether the confidence was high enough for the decision to stand.
    pub accepted: bool,
    /// The decision that was actually taken, when the confidence was too low.
    pub fallback: Option<DecisionRecord>,
    /// Why.
    pub reason: String,
}

/// Make a decision under a model, gated by the confidence it came with.
///
/// `threshold` is the confidence the decision has to reach to stand. Below it the
/// fallback is taken: the fallback the caller named, if it names one and it fits the
/// model, and otherwise an abstention. An abstention is the deterministic fallback when
/// the caller names none, because "not enough confidence to decide" is a decision too.
pub fn decide_gated(
    model: &DecisionModel,
    answer: &DecisionAnswer,
    confidence: f64,
    threshold: f64,
    fallback: Option<&DecisionAnswer>,
) -> Result<GatedDecision, DecisionRefusal> {
    if !confidence.is_finite() || !(0.0..=1.0).contains(&confidence) {
        return Err(DecisionRefusal::InvalidConfidence { confidence });
    }
    if !threshold.is_finite() || !(0.0..=1.0).contains(&threshold) {
        return Err(DecisionRefusal::InvalidThreshold { threshold });
    }
    let record = decide(model, answer)?;
    if confidence >= threshold {
        return Ok(GatedDecision {
            record,
            confidence,
            accepted: true,
            fallback: None,
            reason: format!("the confidence {confidence} reaches the threshold {threshold}"),
        });
    }
    let fallback_record = match fallback {
        Some(fallback) => Some(decide(model, fallback)?),
        None => Some(DecisionRecord {
            model: DecisionModel::Noul,
            answer: DecisionAnswer::Noul,
            reason: "the decision abstained".to_string(),
        }),
    };
    Ok(GatedDecision {
        record,
        confidence,
        accepted: false,
        fallback: fallback_record,
        reason: format!(
            "the confidence {confidence} is below the threshold {threshold}, so the fallback was taken"
        ),
    })
}

/// Make a decision under a model.
///
/// The answer is checked against the model before the decision is recorded. A decision
/// that does not fit its model is refused rather than recorded and explained later.
pub fn decide(
    model: &DecisionModel,
    answer: &DecisionAnswer,
) -> Result<DecisionRecord, DecisionRefusal> {
    match (model, answer) {
        (DecisionModel::Noul, DecisionAnswer::Noul) => Ok(DecisionRecord {
            model: model.clone(),
            answer: answer.clone(),
            reason: "the decision abstained, which is a decision".to_string(),
        }),
        (DecisionModel::Noul, other) => Err(DecisionRefusal::AbstainedWithAnswer),
        (DecisionModel::Choice { options }, DecisionAnswer::Choice(option)) => {
            let options = options
                .iter()
                .map(|option| option.trim().to_string())
                .filter(|option| !option.is_empty())
                .collect::<Vec<_>>();
            if options.is_empty() {
                return Err(DecisionRefusal::EmptyChoice);
            }
            let chosen = option.trim();
            if options.iter().any(|option| option == chosen) {
                Ok(DecisionRecord {
                    model: model.clone(),
                    answer: answer.clone(),
                    reason: format!("`{chosen}` is one of the model's options"),
                })
            } else {
                Err(DecisionRefusal::UnknownOption {
                    option: option.clone(),
                })
            }
        }
        (DecisionModel::Choice { .. }, other) => Err(DecisionRefusal::ModelMismatch {
            expected: "choice".to_string(),
            got: other.kind().to_string(),
        }),
        (DecisionModel::Score { min, max }, DecisionAnswer::Score(score)) => {
            if min > max {
                return Err(DecisionRefusal::ScoreOutOfRange {
                    score: *score,
                    min: *min,
                    max: *max,
                });
            }
            if score.is_finite() && *score >= *min && *score <= *max {
                Ok(DecisionRecord {
                    model: model.clone(),
                    answer: answer.clone(),
                    reason: format!("{score} is inside the model's range"),
                })
            } else {
                Err(DecisionRefusal::ScoreOutOfRange {
                    score: *score,
                    min: *min,
                    max: *max,
                })
            }
        }
        (DecisionModel::Score { .. }, other) => Err(DecisionRefusal::ModelMismatch {
            expected: "score".to_string(),
            got: other.kind().to_string(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_names_one_of_the_options() {
        let model = DecisionModel::Choice {
            options: vec!["ship".into(), "hold".into()],
        };
        let record = decide(&model, &DecisionAnswer::Choice("ship".into())).unwrap();
        assert!(record.is_under(&model));
    }

    #[test]
    fn a_choice_of_something_else_is_refused() {
        let model = DecisionModel::Choice {
            options: vec!["ship".into(), "hold".into()],
        };
        let refusal = decide(&model, &DecisionAnswer::Choice("maybe".into())).unwrap_err();
        assert_eq!(
            refusal,
            DecisionRefusal::UnknownOption {
                option: "maybe".into()
            }
        );
    }

    #[test]
    fn a_score_outside_the_range_is_refused() {
        let model = DecisionModel::Score {
            min: 0.0,
            max: 1.0,
        };
        let refusal = decide(&model, &DecisionAnswer::Score(1.5)).unwrap_err();
        assert!(matches!(refusal, DecisionRefusal::ScoreOutOfRange { .. }));
        assert!(decide(&model, &DecisionAnswer::Score(0.5)).is_ok());
    }

    #[test]
    fn a_noul_model_records_an_abstention_and_refuses_an_answer() {
        let model = DecisionModel::Noul;
        let record = decide(&model, &DecisionAnswer::Noul).unwrap();
        assert!(record.is_under(&model));
        assert_eq!(
            decide(&model, &DecisionAnswer::Score(1.0)).unwrap_err(),
            DecisionRefusal::AbstainedWithAnswer
        );
    }

    #[test]
    fn an_answer_of_the_wrong_kind_is_refused() {
        let model = DecisionModel::Choice {
            options: vec!["ship".into()],
        };
        let refusal = decide(&model, &DecisionAnswer::Score(1.0)).unwrap_err();
        assert_eq!(
            refusal,
            DecisionRefusal::ModelMismatch {
                expected: "choice".into(),
                got: "score".into(),
            }
        );
    }

    #[test]
    fn a_decision_under_one_model_is_not_under_another() {
        let record = decide(
            &DecisionModel::Score {
                min: 0.0,
                max: 1.0,
            },
            &DecisionAnswer::Score(0.5),
        )
        .unwrap();
        assert!(!record.is_under(&DecisionModel::Noul));
        assert!(!record.is_under(&DecisionModel::Choice {
            options: vec!["ship".into()]
        }));
    }

    #[test]
    fn a_confident_decision_stands() {
        let model = DecisionModel::Choice {
            options: vec!["ship".into(), "hold".into()],
        };
        let gated = decide_gated(
            &model,
            &DecisionAnswer::Choice("ship".into()),
            0.9,
            0.6,
            None,
        )
        .unwrap();
        assert!(gated.accepted);
        assert!(gated.fallback.is_none());
    }

    #[test]
    fn a_low_confidence_decision_falls_back_to_an_abstention() {
        let model = DecisionModel::Choice {
            options: vec!["ship".into(), "hold".into()],
        };
        let gated = decide_gated(
            &model,
            &DecisionAnswer::Choice("ship".into()),
            0.3,
            0.6,
            None,
        )
        .unwrap();
        assert!(!gated.accepted);
        let fallback = gated.fallback.expect("the fallback was taken");
        assert_eq!(fallback.answer, DecisionAnswer::Noul);
        // The answer that was refused is still recorded: it is not hidden.
        assert_eq!(gated.record.answer, DecisionAnswer::Choice("ship".into()));
    }

    #[test]
    fn a_low_confidence_decision_takes_the_fallback_the_caller_named() {
        let model = DecisionModel::Choice {
            options: vec!["ship".into(), "hold".into()],
        };
        let gated = decide_gated(
            &model,
            &DecisionAnswer::Choice("ship".into()),
            0.3,
            0.6,
            Some(&DecisionAnswer::Choice("hold".into())),
        )
        .unwrap();
        assert!(!gated.accepted);
        let fallback = gated.fallback.expect("the fallback was taken");
        assert_eq!(fallback.answer, DecisionAnswer::Choice("hold".into()));
    }

    #[test]
    fn a_confidence_outside_the_range_is_refused() {
        let model = DecisionModel::Noul;
        assert!(matches!(
            decide_gated(&model, &DecisionAnswer::Noul, 1.5, 0.5, None),
            Err(DecisionRefusal::InvalidConfidence { .. })
        ));
        assert!(matches!(
            decide_gated(&model, &DecisionAnswer::Noul, 0.5, -1.0, None),
            Err(DecisionRefusal::InvalidThreshold { .. })
        ));
    }
}
