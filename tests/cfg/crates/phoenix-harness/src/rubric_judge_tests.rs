// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-harness\src\rubric_judge.rs
// original inline module name: tests

    use super::*;

    fn score_of(text: &str, n: usize) -> Option<Score> {
        parse_verdicts(text, n)
    }

    #[test]
    fn a_clean_verdict_parses() {
        let score = score_of(
            r#"{"results": [{"criterion": "a", "verdict": "pass", "reason": "x"},
                             {"criterion": "b", "verdict": "fail", "reason": "y"}]}"#,
            2,
        )
        .unwrap();
        assert_eq!(score.n_passed, Some(1));
        assert_eq!(score.n_criteria, Some(2));
        assert!(!score.all_pass);
        assert_eq!(score.raw["judge"], "model_rubric");
