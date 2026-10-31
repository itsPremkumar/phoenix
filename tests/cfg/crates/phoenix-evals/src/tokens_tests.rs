// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evals\src\tokens.rs
// original inline module name: tests

    use super::*;

    fn run() -> TokenUsage {
        TokenUsage {
            model: "test".into(),
            provider: "mock".into(),
            input: TokenAccount::observed(1000),
            output: TokenAccount::observed(200),
            cached: TokenAccount::observed(100),
            reasoning: TokenAccount::estimated(0),
        }
    }

    #[test]
    fn a_complete_run_passes() {
        let report = check(&[run()]);
        assert!(report.ok());
        assert_eq!(report.total_input(), 1000);
        assert_eq!(report.total_output(), 200);
    }

    #[test]
    fn cached_tokens_may_not_exceed_the_input_tokens() {
        let mut broken = run();
        broken.cached = TokenAccount::observed(2000);
        let report = check(&[broken]);
        assert!(!report.ok());
        assert!(report.problems[0].contains("cached tokens"));
    }

    #[test]
    fn an_estimated_count_is_recorded_as_estimated() {
        let account = estimate_tokens(400);
        assert_eq!(account.tokens, 100);
        assert_eq!(account.source, Source::Estimated);
    }

    #[test]
    fn an_observed_count_is_recorded_as_observed() {
        assert_eq!(TokenAccount::observed(5).source, Source::Observed);
    }

    #[test]
    fn the_totals_add_up() {
        let report = check(&[run(), run()]);
        assert_eq!(report.total_input(), 2000);
        assert_eq!(report.total_output(), 400);
    }
