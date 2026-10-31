// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-skill-evolution\src\pipeline.rs
// original inline module name: tests

    use super::*;
    #[test]
    fn pareto_keeps_quality_cost_tradeoffs_and_drops_dominated() {
        let c = vec![
            (
                "a".into(),
                String::new(),
                MetricScore {
                    quality: 0.8,
                    tokens: 100,
                    ..Default::default()
                },
                MetricScore::default(),
                String::new(),
            ),
            (
                "b".into(),
                String::new(),
                MetricScore {
                    quality: 0.9,
                    tokens: 90,
                    ..Default::default()
                },
                MetricScore::default(),
                String::new(),
            ),
            (
                "c".into(),
                String::new(),
                MetricScore {
                    quality: 0.7,
                    tokens: 120,
                    ..Default::default()
                },
                MetricScore::default(),
                String::new(),
            ),
        ];
        assert_eq!(pareto_indices(&c), vec![1]);
    }
    #[test]
    fn judge_json_extraction_rejects_absent_object() {
        assert!(extract_json("no score").is_none());
    }
