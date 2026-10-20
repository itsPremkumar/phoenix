//! Evaluation datasets: the fixed examples a candidate is measured against.
//!
//! The reference implementation supports three sources — synthetic generation, curated golden
//! sets, and mined session history — and splits every dataset into train, validation and
//! holdout parts so the final comparison happens on examples the optimiser never saw.
//!
//! The same three sources exist here, with one difference: session history is **off** unless
//! the operator explicitly allows it, because private conversation history must not be used
//! for optimization without authorization.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{EvolutionError, Result};

/// Where an example came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DatasetSource {
    /// Generated from the artifact itself.
    Synthetic,
    /// A curated set the operator supplied.
    Golden,
    /// Mined from historical sessions. Requires explicit authorization.
    SessionHistory,
}

impl DatasetSource {
    /// The stable wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            DatasetSource::Synthetic => "synthetic",
            DatasetSource::Golden => "golden",
            DatasetSource::SessionHistory => "session_history",
        }
    }

    /// Parse a source name.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "synthetic" => Some(DatasetSource::Synthetic),
            "golden" => Some(DatasetSource::Golden),
            "session_history" | "sessiondb" => Some(DatasetSource::SessionHistory),
            _ => None,
        }
    }
}

/// One evaluation example.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvalExample {
    /// A stable identifier within the dataset.
    pub id: String,
    /// The task the agent is given.
    pub task_input: String,
    /// The rubric describing a good answer.
    pub expected_behavior: String,
    /// Where the example came from.
    pub source: DatasetSource,
}

impl EvalExample {
    /// Build an example.
    pub fn new(
        id: impl Into<String>,
        task_input: impl Into<String>,
        expected_behavior: impl Into<String>,
        source: DatasetSource,
    ) -> Self {
        Self {
            id: id.into(),
            task_input: task_input.into(),
            expected_behavior: expected_behavior.into(),
            source,
        }
    }
}

/// A dataset, split into training, validation and holdout parts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvalDataset {
    /// Every example.
    pub examples: Vec<EvalExample>,
    /// The indices of the training examples.
    pub train: Vec<usize>,
    /// The indices of the validation examples.
    pub val: Vec<usize>,
    /// The indices of the holdout examples.
    pub holdout: Vec<usize>,
}

impl EvalDataset {
    /// Build a dataset and split it.
    ///
    /// The split is deterministic: the same dataset always produces the same partition, so a
    /// benchmark is reproducible.
    pub fn new(examples: Vec<EvalExample>, train_ratio: f64, val_ratio: f64) -> Self {
        let total = examples.len();
        let train_len = (total as f64 * train_ratio).round() as usize;
        let val_len = (total as f64 * val_ratio).round() as usize;
        let mut dataset = Self {
            examples,
            train: Vec::new(),
            val: Vec::new(),
            holdout: Vec::new(),
        };
        for index in 0..dataset.examples.len() {
            if index < train_len {
                dataset.train.push(index);
            } else if index < train_len + val_len {
                dataset.val.push(index);
            } else {
                dataset.holdout.push(index);
            }
        }
        dataset
    }

    /// The examples in a split.
    pub fn split(&self, split: Split) -> Vec<&EvalExample> {
        let indices = match split {
            Split::Train => &self.train,
            Split::Val => &self.val,
            Split::Holdout => &self.holdout,
            Split::All => {
                return self.examples.iter().collect();
            }
        };
        indices
            .iter()
            .filter_map(|index| self.examples.get(*index))
            .collect()
    }

    /// How many examples the dataset holds.
    pub fn len(&self) -> usize {
        self.examples.len()
    }

    /// Whether the dataset is empty.
    pub fn is_empty(&self) -> bool {
        self.examples.is_empty()
    }
}

/// A dataset split.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Split {
    /// The examples the optimiser may learn from.
    Train,
    /// The examples used to choose between candidates.
    Val,
    /// The examples reserved for the final comparison.
    Holdout,
    /// Every example.
    All,
}

/// Builds synthetic examples from an artifact.
///
/// The reference implementation asks a model to invent task/rubric pairs that exercise the
/// artifact. This does the same through Phoenix's provider layer, with a deterministic
/// fallback so a run can proceed when the provider is unavailable.
pub struct SyntheticDatasetBuilder;

impl SyntheticDatasetBuilder {
    /// The prompt used to generate one example.
    pub fn generation_prompt(artifact_text: &str, index: usize) -> String {
        format!(
            "You are building an evaluation set for an AI agent skill.\n\
             \nSkill under test:\n{artifact_text}\n\
             \nProduce evaluation example {index}. Choose a realistic task that exercises a \
             specific part of the skill, and describe what a good answer looks like.\n\
             \n\
             Reply with exactly two lines:\n\
             task: <the task to give the agent>\n\
             expected_behavior: <the rubric>"
        )
    }

    /// Parse a generated example.
    pub fn parse_generated(text: &str, index: usize, source: DatasetSource) -> Option<EvalExample> {
        let mut task = String::new();
        let mut expected = String::new();
        for line in text.lines() {
            let line = line.trim();
            if let Some(value) = line.strip_prefix("task:") {
                task = value.trim().to_string();
            } else if let Some(value) = line.strip_prefix("expected_behavior:") {
                expected = value.trim().to_string();
            }
        }
        if task.is_empty() || expected.is_empty() {
            return None;
        }
        Some(EvalExample::new(
            format!("ex-{index}"),
            task,
            expected,
            source,
        ))
    }

    /// Build a deterministic example from an artifact.
    ///
    /// This is the fallback used when the provider is unavailable. It exercises the artifact's
    /// own headings and keywords, so it is a real (if narrow) probe of the artifact.
    pub fn deterministic_example(artifact_text: &str, index: usize) -> EvalExample {
        let heading = artifact_text
            .lines()
            .map(str::trim)
            .find(|line| line.starts_with('#'))
            .map(|line| line.trim_start_matches('#').trim().to_string());
        let keywords: Vec<String> = artifact_text
            .split_whitespace()
            .filter(|word| word.len() > 4 && word.chars().all(|c| c.is_alphabetic()))
            .map(|word| word.to_lowercase())
            .take(12)
            .collect();
        let task = match &heading {
            Some(heading) => format!("Follow the `{heading}` procedure of this skill."),
            None => format!("Apply this skill (example {index})."),
        };
        let expected = if keywords.is_empty() {
            "The answer follows the skill's stated procedure and names its steps.".to_string()
        } else {
            format!(
                "The answer follows the skill's procedure and refers to: {}.",
                keywords.join(", ")
            )
        };
        EvalExample::new(
            format!("ex-{index}"),
            task,
            expected,
            DatasetSource::Synthetic,
        )
    }
}

/// A curated dataset the operator supplied.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoldenDataset {
    /// The examples.
    pub examples: Vec<EvalExample>,
}

impl GoldenDataset {
    /// Parse a JSON array of examples.
    ///
    /// Each entry needs a `task_input` and an `expected_behavior`; the `id` and `source` are
    /// optional.
    pub fn from_json(text: &str) -> Result<Self> {
        let parsed: serde_json::Value = serde_json::from_str(text).map_err(|error| {
            EvolutionError::InvalidCandidate(format!(
                "the golden dataset is not valid JSON: {error}"
            ))
        })?;
        let entries = parsed.as_array().ok_or_else(|| {
            EvolutionError::InvalidCandidate("the golden dataset must be a JSON array".into())
        })?;
        let mut examples = Vec::with_capacity(entries.len());
        for (index, entry) in entries.iter().enumerate() {
            let task_input = entry
                .get("task_input")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    EvolutionError::InvalidCandidate(format!(
                        "the golden example {index} has no task_input"
                    ))
                })?;
            let expected_behavior = entry
                .get("expected_behavior")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    EvolutionError::InvalidCandidate(format!(
                        "the golden example {index} has no expected_behavior"
                    ))
                })?;
            let id = entry
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("golden-{index}"));
            examples.push(EvalExample::new(
                id,
                task_input,
                expected_behavior,
                DatasetSource::Golden,
            ));
        }
        Ok(Self { examples })
    }

    /// The dataset's examples.
    pub fn into_examples(self) -> Vec<EvalExample> {
        self.examples
    }
}

#[cfg(test)]
mod tests {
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
}
