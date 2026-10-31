// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cognition\src\agent_state\metamemory.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn brier_score_charges_confident_wrong_answers_most() {
        assert_eq!(calibration_brier(1.0, true), 0.0);
        assert_eq!(calibration_brier(0.0, false), 0.0);
        assert!((calibration_brier(0.8, true) - 0.04).abs() < 1e-9);
        assert!((calibration_brier(0.8, false) - 0.64).abs() < 1e-9);
        assert!((calibration_brier(0.5, true) - 0.25).abs() < 1e-9);
        // Symmetry: a wrong 0.8 and a right 0.2 cost the same.
        assert!((calibration_brier(0.8, false) - calibration_brier(0.2, true)).abs() < 1e-9);
    }

    #[test]
    fn brier_score_is_proper_for_hedged_answers() {
        // A hedge is never punished more than a confident miss.
        assert!(calibration_brier(0.6, false) < calibration_brier(0.9, false));
        assert!(calibration_brier(0.6, true) > calibration_brier(0.9, true));
    }

    fn empty_report() -> MemoryHealthReport {
        MemoryHealthReport::default()
    }

    #[test]
    fn render_health_is_compact_and_deterministic() {
        let rendered = render_health(&empty_report());
        assert!(rendered.contains("memory: 0 active items, avg retention 0.00"));
        assert!(rendered.contains("knowledge graph: 0 entities, 0 valid facts, 0 invalidated"));
        assert!(rendered.contains("reflections: 0; open known-unknowns: 0; communities: 0"));
        // Empty maps omit their lines entirely.
        assert!(!rendered.contains("memory by type:"));
        assert!(!rendered.contains("retrieval bandit:"));
    }

    #[test]
    fn render_health_orders_types_and_strategies_stably() {
        let mut report = empty_report();
        report.total_items = 42;
        report.avg_retention = 0.834;
        report.by_type.insert("semantic".into(), 20);
        report.by_type.insert("episodic".into(), 22);
        report.graph_nodes = 30;
        report.graph_edges = 48;
        report.invalidated_facts = 6;
        report.reflections = 3;
        report.unknowns_open = 2;
        report.communities = 4;
        report.strategy_pulls.insert("lexical".into(), 10);
        report.strategy_pulls.insert("vector".into(), 8);
        report.strategy_reward.insert("lexical".into(), 0.62);
        report.strategy_reward.insert("vector".into(), 0.75);
        let rendered = render_health(&report);
        assert!(rendered.contains("memory: 42 active items, avg retention 0.83"));
        // BTreeMap order: episodic before semantic, lexical before vector.
        let types_line = rendered
            .lines()
            .find(|line| line.starts_with("memory by type:"))
            .unwrap();
        assert_eq!(types_line, "memory by type: episodic 22, semantic 20");
        let bandit_line = rendered
            .lines()
            .find(|line| line.starts_with("retrieval bandit:"))
            .unwrap();
        assert_eq!(
            bandit_line,
            "retrieval bandit: lexical 10 pulls, reward 0.62; vector 8 pulls, reward 0.75"
        );
    }
