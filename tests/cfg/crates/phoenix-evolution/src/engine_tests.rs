// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evolution\src\engine.rs
// original inline module name: tests

    use super::*;
    use crate::config::TargetKind;
    use crate::generator::OfflineGenerator;

    fn config() -> EvolutionConfig {
        EvolutionConfig {
            iterations: 2,
            population_size: 2,
            eval_dataset_size: 4,
            ..Default::default()
        }
    }

    /// A configuration that runs a single iteration, so one candidate is produced.
    fn single_iteration_config() -> EvolutionConfig {
        EvolutionConfig {
            iterations: 1,
            population_size: 2,
            eval_dataset_size: 4,
            // The growth limit has its own dedicated test; here the candidate only needs to beat
            // the baseline.
            max_growth: 0.5,
            ..Default::default()
        }
    }

    fn dataset() -> EvalDataset {
        let examples: Vec<EvalExample> = (0..6)
            .map(|index| {
                EvalExample::new(
                    format!("ex-{index}"),
                    format!("task {index}"),
                    format!("rubric {index}"),
                    DatasetSource::Synthetic,
                )
            })
            .collect();
        EvalDataset::new(examples, 0.34, 0.33)
