// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\swarm_benefit.rs
// original inline module name: tests

    use super::estimate_swarm_benefit;

    #[test]
    fn explicit_batches_report_measured_speedup_and_small_batch_refusal() {
        let items = vec!["a".into(), "b".into(), "c".into()];
        let eligible = estimate_swarm_benefit("process these", Some(&items));
        assert!(eligible.should_swarm);
        assert_eq!(eligible.mode, "map_reduce");
        assert_eq!(eligible.recommended_workers, 3);
        assert!(eligible.estimated_speedup > 1.0);

        let small = vec!["a".into(), "b".into()];
        let declined = estimate_swarm_benefit("process these", Some(&small));
        assert!(!declined.should_swarm);
        assert_eq!(declined.recommended_workers, 1);
        assert!(declined.reason.contains("below the 3-item floor"));
        assert!(declined.estimated_parallel_seconds < declined.estimated_serial_seconds);
    }

    #[test]
    fn goal_signals_select_worktree_research_numeric_batch_or_direct() {
        assert_eq!(
            estimate_swarm_benefit("Refactor the frontend and backend architecture", None).mode,
            "coding_worktree"
        );
        assert_eq!(
            estimate_swarm_benefit("Research pros and cons of Rust vs Go", None).mode,
            "scatter_gather"
        );
        assert_eq!(
            estimate_swarm_benefit("Audit 20 open source repositories", None).recommended_workers,
            12
        );
        let direct = estimate_swarm_benefit("Fix one typo", None);
        assert!(!direct.should_swarm);
        assert_eq!(direct.mode, "auto");
    }
