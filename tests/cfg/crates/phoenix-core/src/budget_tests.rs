// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-core\src\budget.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_daily_budget_with_no_limit_is_unlimited() {
        let budget = DailyBudget::unlimited();
        assert_eq!(budget.state(1_000_000, None), BudgetState::Unlimited);
        assert!(!BudgetState::Unlimited.should_pause());
    }

    #[test]
    fn a_daily_budget_warns_before_it_pauses() {
        let budget = DailyBudget::default();
        assert_eq!(budget.state(700, Some(1_000)), BudgetState::WithinLimit);
        assert_eq!(budget.state(800, Some(1_000)), BudgetState::Warned);
        assert!(BudgetState::Warned.should_warn());
        assert!(!BudgetState::Warned.should_pause());
        assert_eq!(budget.state(950, Some(1_000)), BudgetState::Paused);
        assert!(BudgetState::Paused.should_pause());
    }

    #[test]
    fn a_zero_daily_limit_is_a_limit_not_an_unlimited_budget() {
        let budget = DailyBudget::default();
        assert_eq!(budget.state(0, Some(0)), BudgetState::Paused);
    }

    #[test]
    fn a_reservation_is_pessimistic_by_the_overestimate_factor() {
        let budget = DailyBudget::default();
        assert_eq!(budget.reserve(100), 120);
        assert_eq!(budget.reserve(0), 0);
    }

    #[test]
    fn a_broken_overestimate_factor_reserves_the_estimate_itself() {
        let budget = DailyBudget {
            overestimate_factor: 0.0,
            ..Default::default()
        };
        assert_eq!(budget.reserve(100), 100);
        let budget = DailyBudget {
            overestimate_factor: f64::NAN,
            ..Default::default()
        };
        assert_eq!(budget.reserve(100), 100);
    }

    #[test]
    fn most_restrictive_takes_the_tighter_limit_per_dimension() {
        let host = Budget {
            max_total_tokens: Some(10_000),
            max_steps: Some(50),
            ..Default::default()
        };
        let bot = Budget {
            max_total_tokens: Some(2_000),
            max_steps: Some(80),
            max_cost_micros: Some(100),
            ..Default::default()
        };
        let merged = host.most_restrictive(bot);
        assert_eq!(merged.max_total_tokens, Some(2_000));
        assert_eq!(merged.max_steps, Some(50));
        assert_eq!(merged.max_cost_micros, Some(100));
        assert_eq!(merged.max_tool_calls, None);
    }

    #[test]
    fn most_restrictive_never_widens_an_unlimited_host() {
        let merged = Budget::default().most_restrictive(Budget::subagent());
        assert_eq!(merged, Budget::subagent());
        let merged = Budget::subagent().most_restrictive(Budget::default());
        assert_eq!(merged, Budget::subagent());
    }

    #[test]
    fn unlimited_budget_never_blocks() {
        let tracker = BudgetTracker::new(Budget::default());
        for _ in 0..1_000 {
            tracker.record_step();
        }
        assert!(tracker.check().is_ok());
    }

    #[test]
    fn step_limit_is_enforced_before_overflow() {
        let tracker = BudgetTracker::new(Budget {
            max_steps: Some(2),
            ..Default::default()
        });
        tracker.record_step();
        assert!(tracker.check().is_ok());
        tracker.record_step();
        let err = tracker.check().unwrap_err();
        assert!(matches!(err, PhoenixError::BudgetExhausted(_)));
    }

    #[test]
    fn token_accounting_accumulates() {
        let tracker = BudgetTracker::new(Budget {
            max_total_tokens: Some(100),
            ..Default::default()
        });
        tracker.record_usage(&Usage {
            input_tokens: 40,
            output_tokens: 20,
            ..Default::default()
        });
        tracker.record_usage(&Usage {
            input_tokens: 10,
            output_tokens: 5,
            ..Default::default()
        });
        assert_eq!(tracker.snapshot().total_tokens(), 75);
        assert!(tracker.check().is_ok());
        tracker.record_usage(&Usage {
            input_tokens: 30,
            output_tokens: 0,
            ..Default::default()
        });
        assert!(tracker.check().is_err());
    }

    #[test]
    fn cost_is_accumulated_in_micros() {
        let tracker = BudgetTracker::new(Budget {
            max_cost_micros: Some(1_000_000),
            ..Default::default()
        });
        tracker.record_usage(&Usage {
            input_tokens: 1,
            output_tokens: 1,
            reported_cost_usd: Some(0.25),
            ..Default::default()
        });
        assert_eq!(tracker.snapshot().cost_micros, 250_000);
        assert!(tracker.check().is_ok());
    }

    #[test]
    fn wall_clock_limit_uses_elapsed_time() {
        let tracker = BudgetTracker::new(Budget {
            max_wall_clock_secs: Some(0),
            ..Default::default()
        });
        assert!(tracker.check().is_err());
    }

    #[test]
    fn restoring_snapshot_preserves_accounting_and_elapsed_budget() {
        let snapshot = BudgetSnapshot {
            input_tokens: 11,
            output_tokens: 7,
            cost_micros: 23,
            steps: 2,
            tool_calls: 3,
            elapsed_ms: 4_000,
        };
        let tracker = BudgetTracker::from_snapshot(
            Budget {
                max_steps: Some(5),
                max_tool_calls: Some(5),
                max_wall_clock_secs: Some(10),
                ..Default::default()
            },
            snapshot,
        );
        let restored = tracker.snapshot();
        assert_eq!(restored.input_tokens, 11);
        assert_eq!(restored.output_tokens, 7);
        assert_eq!(restored.cost_micros, 23);
        assert_eq!(restored.steps, 2);
        assert_eq!(restored.tool_calls, 3);
        assert!(restored.elapsed_ms >= 4_000);
        assert!(tracker.check().is_ok());
    }

    #[test]
    fn wall_clock_only_check_allows_an_already_counted_approved_call() {
        let tracker = BudgetTracker::from_snapshot(
            Budget {
                max_tool_calls: Some(1),
                max_steps: Some(1),
                max_wall_clock_secs: Some(10),
                ..Default::default()
            },
            BudgetSnapshot {
                input_tokens: 0,
                output_tokens: 0,
                cost_micros: 0,
                steps: 1,
                tool_calls: 1,
                elapsed_ms: 1,
            },
        );
        assert!(tracker.check().is_err());
        assert!(tracker.check_wall_clock().is_ok());
    }
