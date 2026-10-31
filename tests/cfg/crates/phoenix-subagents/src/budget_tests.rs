// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-subagents\src\budget.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_child_never_exceeds_the_parent_on_any_axis() {
        let parent = Budget {
            max_steps: Some(100),
            timeout_secs: Some(600),
            max_concurrent_children: Some(2),
            max_depth: Some(3),
            max_summary_chars: Some(10_000),
        };
        let child = parent.intersect(&Budget {
            max_steps: Some(30),
            timeout_secs: None,
            max_concurrent_children: Some(5), // wider than the parent's 2
            max_depth: Some(10),              // wider than the parent's 3
            max_summary_chars: Some(500),
        });
        assert_eq!(child.max_steps, Some(30));
        assert_eq!(child.timeout_secs, Some(600));
        assert_eq!(child.max_concurrent_children, Some(2));
        assert_eq!(child.max_depth, Some(3));
        assert_eq!(child.max_summary_chars, Some(500));
    }

    #[test]
    fn narrowing_refuses_an_explicit_widening_attempt() {
        let parent = Budget::with_steps(50);
        let error = parent
            .narrow_to(&Budget::with_steps(500))
            .expect_err("widening is refused");
        assert!(
            error.to_string().contains("requested max_steps 500 exceeds"),
            "{error}"
        );
        assert!(parent.narrow_to(&Budget::with_steps(10)).is_ok());
        assert!(parent.narrow_to(&Budget::default()).is_ok());
    }

    #[test]
    fn depth_shrinks_by_one_for_each_generation() {
        let parent = Budget {
            max_depth: Some(3),
            ..Default::default()
        };
        assert_eq!(parent.child_budget().max_depth, Some(2));
        assert_eq!(parent.child_budget().child_budget().max_depth, Some(1));
        assert_eq!(
            parent.child_budget().child_budget().child_budget().max_depth,
            Some(0)
        );
    }

    #[test]
    fn summaries_are_clamped_only_when_a_ceiling_is_set() {
        let budget = Budget {
            max_summary_chars: Some(5),
            ..Default::default()
        };
        let (clamped, truncated) = budget.clamp_summary("abcdefgh");
        assert_eq!(clamped, "abcde");
        assert!(truncated);
        let (kept, truncated) = budget.clamp_summary("abc");
        assert_eq!(kept, "abc");
        assert!(!truncated);
        let (kept, truncated) = Budget::default().clamp_summary("unbounded");
        assert_eq!(kept, "unbounded");
        assert!(!truncated);
    }

    #[test]
    fn overrides_round_trip_through_budgets() {
        let override_input = BudgetOverride {
            max_steps: Some(10),
            ..Default::default()
        };
        assert!(override_input.as_budget().max_steps == Some(10));
        assert!(override_input.as_budget().max_depth.is_none());
        assert!(BudgetOverride::default().is_empty());
    }
