// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evolution\src\evaluator.rs
// original inline module name: tests

    use super::*;
    use crate::dataset::{DatasetSource, EvalDataset};

    fn example(index: usize) -> EvalExample {
        EvalExample::new(
            format!("ex-{index}"),
            format!("task {index}"),
            format!("rubric {index}"),
            DatasetSource::Synthetic,
        )
    }

    #[tokio::test]
    async fn an_evaluation_scores_every_example() {
        let engine = EvaluationEngine::deterministic();
        let examples = vec![example(0), example(1)];
        let refs: Vec<&EvalExample> = examples.iter().collect();
        let report = engine
            .evaluate(
                "release",
                "the skill body mentions rubric 0 and rubric 1",
                &refs,
                None,
                true,
            )
            .await
            .unwrap();
        assert_eq!(report.examples, 2);
        assert_eq!(report.metrics.attempts, 2);
        assert!(report.metrics.score > 0.0);
        assert_eq!(report.traces.len(), 2);
    }

    #[tokio::test]
    async fn an_empty_evaluation_set_is_refused() {
        let engine = EvaluationEngine::deterministic();
        assert!(engine
            .evaluate("release", "body", &[], None, false)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn the_metrics_report_a_success_rate() {
        let engine = EvaluationEngine::deterministic();
        let examples = vec![example(0)];
        let refs: Vec<&EvalExample> = examples.iter().collect();
        let report = engine
            .evaluate("release", "rubric 0", &refs, None, false)
            .await
            .unwrap();
        assert_eq!(report.metrics.success_rate(), 1.0);
    }

    #[tokio::test]
    async fn a_length_penalty_is_applied() {
        let engine = EvaluationEngine::deterministic();
        let examples = vec![example(0)];
        let refs: Vec<&EvalExample> = examples.iter().collect();
        let long = "x".repeat(2_000);
        let report = engine
            .evaluate("release", &long, &refs, Some(1_000), false)
            .await
            .unwrap();
        assert!(report.metrics.length_penalty > 0.0);
    }

    #[test]
    fn the_split_names_are_stable() {
        assert_eq!(Split::Holdout.as_str(), "holdout");
        assert_eq!(Split::Train.as_str(), "train");
    }

    #[test]
    fn a_dataset_split_returns_its_examples() {
        let examples: Vec<EvalExample> = (0..8).map(example).collect();
        let dataset = EvalDataset::new(examples, 0.5, 0.25);
        assert_eq!(dataset.split(Split::Train).len(), 4);
        assert_eq!(dataset.split(Split::Val).len(), 2);
        assert_eq!(dataset.split(Split::Holdout).len(), 2);
        assert_eq!(dataset.split(Split::All).len(), 8);
    }
