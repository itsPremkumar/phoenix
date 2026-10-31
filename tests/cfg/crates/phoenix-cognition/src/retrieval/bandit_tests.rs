// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cognition\src\retrieval\bandit.rs
// original inline module name: tests

    use super::*;

    fn arm(strategy: Strategy, pulls: i64, mean: f64) -> StrategyStats {
        StrategyStats {
            strategy,
            pulls,
            reward_sum: pulls as f64 * mean,
            reward_sq: pulls as f64 * mean * mean,
        }
    }

    /// Five warm arms with one shared pull count and per-arm means, in
    /// declaration order — the shape a loaded store converges to.
    fn warm(pulls: i64, means: [f64; 5]) -> Vec<StrategyStats> {
        Strategy::ALL
            .iter()
            .zip(means)
            .map(|(strategy, mean)| arm(*strategy, pulls, mean))
            .collect()
    }

    #[test]
    fn cold_arms_win_in_declaration_order() {
        // An empty store starts with the first arm.
        assert_eq!(ucb1(&[], 1.2), Strategy::Lexical);
        // So does a store whose arms are all present but unpulled.
        let stats = warm(0, [0.0; 5]);
        assert_eq!(ucb1(&stats, 1.2), Strategy::Lexical);
        // Once lexical has pulls, the next cold arm is next in order.
        let stats = vec![
            arm(Strategy::Lexical, 4, 0.5),
            arm(Strategy::Vector, 0, 0.0),
            arm(Strategy::Hybrid, 0, 0.0),
            arm(Strategy::Graph, 0, 0.0),
            arm(Strategy::Ppr, 0, 0.0),
        ];
        assert_eq!(ucb1(&stats, 1.2), Strategy::Vector);
        let stats = vec![
            arm(Strategy::Lexical, 4, 0.5),
            arm(Strategy::Vector, 2, 0.1),
            arm(Strategy::Hybrid, 9, 0.4),
            arm(Strategy::Graph, 0, 0.0),
            arm(Strategy::Ppr, 0, 0.0),
        ];
        assert_eq!(ucb1(&stats, 1.2), Strategy::Graph);
        // An arm absent from the slice entirely counts as cold.
        let stats = vec![
            arm(Strategy::Lexical, 4, 0.5),
            arm(Strategy::Vector, 2, 0.1),
            arm(Strategy::Hybrid, 9, 0.4),
            arm(Strategy::Graph, 3, 0.4),
        ];
        assert_eq!(ucb1(&stats, 1.2), Strategy::Ppr);
    }

    #[test]
    fn the_better_arm_converges() {
        // Equal pull counts make the bonuses identical, so the higher mean
        // wins under any exploration constant, shy or bold.
        let stats = warm(100, [0.1, 0.8, 0.4, 0.4, 0.4]);
        assert_eq!(ucb1(&stats, 0.1), Strategy::Vector);
        assert_eq!(ucb1(&stats, 1.2), Strategy::Vector);
        assert_eq!(ucb1(&stats, 5.0), Strategy::Vector);
    }

    #[test]
    fn an_under_pulled_arm_gets_its_bonus_back() {
        // Same mean, very different pull counts: the uncertainty bonus must
        // favor the less-sampled arm at a realistic exploration constant.
        let stats = vec![
            arm(Strategy::Lexical, 1000, 0.5),
            arm(Strategy::Vector, 5, 0.5),
            arm(Strategy::Hybrid, 100, 0.2),
            arm(Strategy::Graph, 100, 0.2),
            arm(Strategy::Ppr, 100, 0.2),
        ];
        assert_eq!(ucb1(&stats, 1.2), Strategy::Vector);
    }

    #[test]
    fn ties_resolve_to_the_earlier_arm() {
        let stats = vec![
            arm(Strategy::Lexical, 10, 0.5),
            arm(Strategy::Vector, 20, 0.2),
            arm(Strategy::Hybrid, 10, 0.5),
            arm(Strategy::Graph, 20, 0.2),
            arm(Strategy::Ppr, 20, 0.2),
        ];
        assert_eq!(ucb1(&stats, 1.2), Strategy::Lexical);
        let stats = vec![
            arm(Strategy::Lexical, 20, 0.1),
            arm(Strategy::Vector, 20, 0.1),
            arm(Strategy::Hybrid, 7, 0.6),
            arm(Strategy::Graph, 7, 0.6),
            arm(Strategy::Ppr, 20, 0.1),
        ];
        assert_eq!(ucb1(&stats, 1.2), Strategy::Hybrid);
    }

    #[test]
    fn reward_from_scales_with_hits_and_saturates() {
        assert!((reward_from(true, 0) - 0.7).abs() < 1e-9);
        assert!((reward_from(true, 1) - 0.76).abs() < 1e-9);
        assert!((reward_from(true, 5) - 1.0).abs() < 1e-9);
        assert!((reward_from(true, 50) - 1.0).abs() < 1e-9);
        assert_eq!(reward_from(false, 5), 0.0);
        assert_eq!(reward_from(false, 0), 0.0);
    }

    #[test]
    fn apply_reward_updates_the_matching_arm_only() {
        let mut stats = vec![
            arm(Strategy::Lexical, 3, 0.2),
            arm(Strategy::Vector, 1, 0.0),
            arm(Strategy::Hybrid, 2, 0.5),
            arm(Strategy::Graph, 1, 0.4),
            arm(Strategy::Ppr, 1, 0.3),
        ];
        apply_reward(&mut stats, Strategy::Hybrid, 1.0);
        let hybrid = stats
            .iter()
            .find(|arm| arm.strategy == Strategy::Hybrid)
            .unwrap();
        assert_eq!(hybrid.pulls, 3);
        assert!((hybrid.reward_sum - 2.0).abs() < 1e-9);
        assert!((hybrid.reward_sq - 1.5).abs() < 1e-9);
        let lexical = stats
            .iter()
            .find(|arm| arm.strategy == Strategy::Lexical)
            .unwrap();
        assert_eq!(lexical.pulls, 3);
        // A missing arm is appended, not lost.
        let mut sparse = vec![arm(Strategy::Lexical, 1, 0.0)];
        apply_reward(&mut sparse, Strategy::Ppr, 0.7);
        let ppr = sparse
            .iter()
            .find(|arm| arm.strategy == Strategy::Ppr)
            .unwrap();
        assert_eq!(ppr.pulls, 1);
        assert!((ppr.reward_sum - 0.7).abs() < 1e-9);
    }
