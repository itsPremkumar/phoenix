// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\contrast.rs
// original inline module name: tests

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
