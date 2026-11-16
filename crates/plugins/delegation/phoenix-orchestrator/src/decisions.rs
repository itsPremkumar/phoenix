use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DecisionModel {
    Choice {
        options: Vec<String>,
    },
    Score {
        min: f64,
        max: f64,
    },
    Noul,
}

impl DecisionModel {
    pub fn kind(&self) -> &'static str {
        match self {
            DecisionModel::Choice { .. } => "choice",
            DecisionModel::Score { .. } => "score",
            DecisionModel::Noul => "noul",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum DecisionAnswer {
    Choice(String),
    Score(f64),
    Noul,
}

impl DecisionAnswer {
    pub fn kind(&self) -> &'static str {
        match self {
            DecisionAnswer::Choice(_) => "choice",
            DecisionAnswer::Score(_) => "score",
            DecisionAnswer::Noul => "noul",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum DecisionRefusal {
    EmptyChoice,
    UnknownOption {
        option: String,
    },
    ScoreOutOfRange {
        score: f64,
        min: f64,
        max: f64,
    },
    ModelMismatch {
        expected: String,
        got: String,
    },
    AbstainedWithAnswer,
    InvalidConfidence {
        confidence: f64,
    },
    InvalidThreshold {
        threshold: f64,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DecisionRecord {
    pub model: DecisionModel,
    pub answer: DecisionAnswer,
    pub reason: String,
}

impl DecisionRecord {
    pub fn is_under(&self, model: &DecisionModel) -> bool {
        self.model.kind() == model.kind()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GatedDecision {
    pub record: DecisionRecord,
    pub confidence: f64,
    pub accepted: bool,
    pub fallback: Option<DecisionRecord>,
    pub reason: String,
}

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
        let model = DecisionModel::Score { min: 0.0, max: 1.0 };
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
            &DecisionModel::Score { min: 0.0, max: 1.0 },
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
