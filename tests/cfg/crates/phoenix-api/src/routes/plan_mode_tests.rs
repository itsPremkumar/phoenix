// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\routes\plan_mode.rs
// original inline module name: tests

    use super::*;

    fn items(count: usize) -> Vec<String> {
        (0..count).map(|index| format!("item {index}")).collect()
    }

    #[test]
    fn a_focused_goal_is_not_swarmed() {
        let decision = estimate_swarm("summarise this paragraph", &[], 8, false, 1);
        assert!(!decision.should_swarm);
        assert_eq!(decision.recommended_workers, 1);
        assert_eq!(decision.estimated_speedup, 1.0);
    }

    #[test]
    fn a_batch_of_three_or_more_is_swarmed() {
        let decision = estimate_swarm("process these", &items(5), 8, false, 1);
        assert!(decision.should_swarm);
        assert_eq!(decision.mode, "map_reduce");
        assert_eq!(decision.recommended_workers, 5);
    }

    #[test]
    fn a_two_item_batch_is_refused_on_the_floor_and_says_so() {
        let decision = estimate_swarm("process these", &items(2), 8, false, 1);
        assert!(!decision.should_swarm);
        assert!(decision.reason.contains("below the 3-item floor"));
        // The refusal must not deny the saving its own arithmetic measured.
        assert!(!decision.reason.contains("below the 10s net-benefit floor"));
    }

    #[test]
    fn a_full_stack_objective_routes_to_the_coding_worktree() {
        let decision = estimate_swarm(
            "build the frontend and backend for billing",
            &[],
            8,
            false,
            1,
        );
        assert!(decision.should_swarm);
        assert_eq!(decision.mode, "coding_worktree");
    }

    #[test]
    fn a_counted_goal_is_extracted() {
        assert_eq!(
            count_batch_entities("research 20 companies in europe"),
            Some(20)
        );
        assert_eq!(count_batch_entities("read the file"), None);
    }

    #[test]
    fn risky_plans_are_blocked_before_dispatch() {
        let plan = evaluate_and_plan("drop table users", &[], 8);
        assert_eq!(plan.decision.risk_tier, "R5");
        assert_eq!(plan.status, "blocked");
    }

    #[test]
    fn a_coding_objective_routes_to_the_developer_profile() {
        let plan = evaluate_and_plan("implement a retry helper", &[], 8);
        assert_eq!(plan.decision.paradigm, "bot_profile");
        assert_eq!(plan.decision.risk_tier, "R3");
        assert_eq!(plan.execution_waves.len(), 1);
    }

    #[test]
    fn the_plan_is_deterministic_apart_from_its_identifier() {
        let first = evaluate_and_plan("compare three databases", &[], 8);
        let second = evaluate_and_plan("compare three databases", &[], 8);
        assert_eq!(first.decision.paradigm, second.decision.paradigm);
        assert_eq!(
            first.markdown_report.replace(&first.plan_id, ""),
            second.markdown_report.replace(&second.plan_id, "")
        );
    }

    #[test]
    fn the_hash_ignores_key_order_but_not_content() {
        let left = json!({"objective": "x", "steps": [{"b": 2, "a": 1}], "risks": []});
        let right = json!({"risks": [], "objective": "x", "steps": [{"a": 1, "b": 2}]});
        assert_eq!(plan_hash(&left), plan_hash(&right));
        let changed = json!({"objective": "y", "steps": [{"b": 2, "a": 1}], "risks": []});
        assert_ne!(plan_hash(&left), plan_hash(&changed));
