// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\decisions.rs
// original inline module name: tests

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
