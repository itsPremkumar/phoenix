// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evolution\src\recursion.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_complex_body_scores_higher_than_a_short_one() {
        let short = estimate_complexity("fn main() {}");
        let long = estimate_complexity("fn main() {\n    let x = 1;\n    let y = 2;\n}\n");
        assert!(long.score > short.score);
        assert_eq!(short.lines, 1);
    }

    #[test]
    fn the_first_score_improves_on_nothing() {
        assert_eq!(marginal_improvement(None, 0.9), 0.0);
        // The values are exactly representable in binary floating point, so the
        // subtraction is exact and the equality is honest.
        assert_eq!(marginal_improvement(Some(0.5), 0.75), 0.25);
        assert_eq!(marginal_improvement(Some(0.5), 0.25), -0.25);
    }

    #[test]
    fn the_recursion_stops_when_the_budget_is_spent() {
        let state = RecursionState {
            iteration: 10,
            max_iterations: 10,
            ..RecursionState::default()
        };
        let decision = decide(&state, 0);
        assert_eq!(decision.action, RecursionAction::Stop);
        assert!(decision.reason.contains("iteration budget"));
    }

    #[test]
    fn the_recursion_stops_when_the_improvement_falls_below_the_threshold() {
        let state = RecursionState {
            iteration: 3,
            max_iterations: 10,
            best_score: Some(0.8),
            last_score: Some(0.801),
            min_improvement: 0.01,
            ..RecursionState::default()
        };
        let decision = decide(&state, 0);
        assert_eq!(decision.action, RecursionAction::Stop);
        assert!(decision.reason.contains("threshold"));
    }

    #[test]
    fn the_recursion_stops_when_the_cooldown_has_not_elapsed() {
        let state = RecursionState {
            iteration: 1,
            max_iterations: 10,
            cooldown_until: Some(100),
            ..RecursionState::default()
        };
        let decision = decide(&state, 50);
        assert_eq!(decision.action, RecursionAction::Stop);
        assert!(decision.reason.contains("cooldown"));
    }

    #[test]
    fn the_recursion_stops_when_the_candidate_grows_past_the_budget() {
        let state = RecursionState {
            iteration: 1,
            max_iterations: 10,
            complexity: ComplexityEstimate {
                bytes: 100_000,
                lines: 2_000,
                words: 10_000,
                score: 200_000.0,
            },
            max_complexity: 64_000.0,
            ..RecursionState::default()
        };
        let decision = decide(&state, 0);
        assert_eq!(decision.action, RecursionAction::Stop);
        assert!(decision.reason.contains("complexity budget"));
