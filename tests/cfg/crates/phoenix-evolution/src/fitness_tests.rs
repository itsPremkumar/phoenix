// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evolution\src\fitness.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_composite_matches_the_reference_weights() {
        let score = FitnessScore {
            correctness: 1.0,
            procedure_following: 1.0,
            conciseness: 1.0,
            length_penalty: 0.0,
            feedback: String::new(),
        };
        assert!((score.composite() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn the_length_penalty_reduces_the_composite() {
        let score = FitnessScore {
            correctness: 1.0,
            procedure_following: 1.0,
            conciseness: 1.0,
            length_penalty: 0.3,
            feedback: String::new(),
        };
        assert!((score.composite() - 0.7).abs() < 1e-9);
    }

    #[test]
    fn the_length_penalty_starts_above_ninety_percent() {
        let score = FitnessScore::default().with_length_penalty(Some(900), Some(1_000));
        assert_eq!(score.length_penalty, 0.0);
        let score = FitnessScore::default().with_length_penalty(Some(950), Some(1_000));
        assert!((score.length_penalty - 0.15).abs() < 1e-9);
        let score = FitnessScore::default().with_length_penalty(Some(1_000), Some(1_000));
        assert!((score.length_penalty - 0.3).abs() < 1e-9);
    }

    #[test]
    fn a_judgement_is_parsed() {
        let score = parse_judgement(
            "correctness: 0.8\nprocedure_following: 0.6\nconciseness: 0.4\nfeedback: mention the rollback step",
        );
        assert!((score.correctness - 0.8).abs() < 1e-9);
        assert!((score.procedure_following - 0.6).abs() < 1e-9);
        assert!((score.conciseness - 0.4).abs() < 1e-9);
        assert_eq!(score.feedback, "mention the rollback step");
    }

    #[test]
    fn an_unparseable_judgement_is_neutral_not_fatal() {
        let score = parse_judgement("I am not sure how to score this.");
        assert_eq!(score.correctness, 0.0);
        assert!(!score.feedback.is_empty());
    }

    #[test]
    fn an_out_of_range_score_is_clamped() {
        assert_eq!(parse_score("1.7"), 1.0);
        assert_eq!(parse_score("-0.4"), 0.0);
        assert_eq!(parse_score("not a number"), 0.5);
    }

    #[test]
    fn the_heuristic_judge_is_deterministic() {
        let judge = HeuristicJudge;
        let first = judge.score_static("cut a release tag publish", "tag publish the release");
        let second = judge.score_static("cut a release tag publish", "tag publish the release");
        assert_eq!(first, second);
        assert!(first > 0.5);
    }

    #[test]
    fn an_empty_output_scores_zero() {
        assert_eq!(HeuristicJudge.score_static("anything", "   "), 0.0);
    }
