// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evolution\src\dataset.rs
// original inline module name: tests

    use super::*;

    fn example(index: usize) -> EvalExample {
        EvalExample::new(
            format!("ex-{index}"),
            format!("task {index}"),
            format!("rubric {index}"),
            DatasetSource::Synthetic,
        )
    }

    #[test]
    fn the_split_is_deterministic_and_covers_every_example() {
        let examples: Vec<EvalExample> = (0..10).map(example).collect();
        let first = EvalDataset::new(examples.clone(), 0.5, 0.25);
        let second = EvalDataset::new(examples, 0.5, 0.25);
        assert_eq!(first.train, second.train);
        assert_eq!(first.val, second.val);
        assert_eq!(first.holdout, second.holdout);
        assert_eq!(
            first.train.len() + first.val.len() + first.holdout.len(),
            10
        );
    }

    #[test]
    fn the_holdout_is_never_in_the_training_set() {
        let examples: Vec<EvalExample> = (0..10).map(example).collect();
        let dataset = EvalDataset::new(examples, 0.5, 0.25);
        for index in &dataset.holdout {
            assert!(!dataset.train.contains(index));
            assert!(!dataset.val.contains(index));
        }
    }

    #[test]
    fn a_golden_dataset_is_parsed() {
        let json = r#"[
            {"id": "g1", "task_input": "cut a release", "expected_behavior": "tags first"},
            {"task_input": "hotfix", "expected_behavior": "changelog included"}
        ]"#;
        let dataset = GoldenDataset::from_json(json).unwrap();
        assert_eq!(dataset.examples.len(), 2);
        assert_eq!(dataset.examples[0].id, "g1");
        assert_eq!(dataset.examples[1].id, "golden-1");
    }

    #[test]
    fn a_malformed_golden_dataset_is_refused() {
        assert!(GoldenDataset::from_json("not json").is_err());
        assert!(GoldenDataset::from_json("{}").is_err());
        assert!(GoldenDataset::from_json(r#"[{"task_input": "x"}]"#).is_err());
    }

    #[test]
    fn a_generated_example_is_parsed() {
        let example = SyntheticDatasetBuilder::parse_generated(
            "task: cut a release\nexpected_behavior: tag first",
            0,
            DatasetSource::Synthetic,
        )
        .unwrap();
        assert_eq!(example.task_input, "cut a release");
        assert_eq!(example.expected_behavior, "tag first");
    }

    #[test]
    fn an_incomplete_generation_is_discarded() {
        assert!(SyntheticDatasetBuilder::parse_generated(
            "task: only a task",
            0,
            DatasetSource::Synthetic
        )
        .is_none());
    }

    #[test]
    fn the_deterministic_fallback_produces_a_usable_example() {
        let example = SyntheticDatasetBuilder::deterministic_example(
            "---\nname: release\ndescription: cut a release\n---\n\n## Tag\n\nTag the repository first.",
            0,
        );
        assert!(!example.task_input.is_empty());
        assert!(!example.expected_behavior.is_empty());
    }

    #[test]
    fn the_session_source_is_distinct_from_the_synthetic_one() {
        assert_ne!(
            DatasetSource::SessionHistory.as_str(),
            DatasetSource::Synthetic.as_str()
        );
        assert_eq!(
            DatasetSource::parse("sessiondb"),
            Some(DatasetSource::SessionHistory)
        );
    }
