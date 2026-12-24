use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{EvolutionError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DatasetSource {
    Synthetic,
    Golden,
    SessionHistory,
}

impl DatasetSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            DatasetSource::Synthetic => "synthetic",
            DatasetSource::Golden => "golden",
            DatasetSource::SessionHistory => "session_history",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "synthetic" => Some(DatasetSource::Synthetic),
            "golden" => Some(DatasetSource::Golden),
            "session_history" | "sessiondb" => Some(DatasetSource::SessionHistory),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvalExample {
    pub id: String,
    pub task_input: String,
    pub expected_behavior: String,
    pub source: DatasetSource,
}

impl EvalExample {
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvalDataset {
    pub examples: Vec<EvalExample>,
    pub train: Vec<usize>,
    pub val: Vec<usize>,
    pub holdout: Vec<usize>,
}

impl EvalDataset {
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

    pub fn len(&self) -> usize {
        self.examples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.examples.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Split {
    Train,
    Val,
    Holdout,
    All,
}

pub struct SyntheticDatasetBuilder;

impl SyntheticDatasetBuilder {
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoldenDataset {
    pub examples: Vec<EvalExample>,
}

impl GoldenDataset {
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

    pub fn into_examples(self) -> Vec<EvalExample> {
        self.examples
    }
}

/// One caller-supplied session-history record.
///
/// History is usable for optimization only when it is attributable: every
/// record names the owner whose session it came from, so the whole dataset can
/// be checked against the authorized owner before any of it is evaluated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionHistoryEntry {
    /// Owner whose session produced this record.
    pub owner_id: String,
    /// Stable example id; defaults to `history-<index>` when omitted.
    #[serde(default)]
    pub id: String,
    /// The task the recorded session was given.
    pub task_input: String,
    /// What a good answer to that task does.
    pub expected_behavior: String,
}

/// Exported session history, one owner at a time.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionHistoryDataset {
    pub entries: Vec<SessionHistoryEntry>,
}

impl SessionHistoryDataset {
    /// Parse an exported history file: a JSON array of entries.
    pub fn from_json(text: &str) -> Result<Self> {
        let entries: Vec<SessionHistoryEntry> = serde_json::from_str(text).map_err(|error| {
            EvolutionError::InvalidCandidate(format!(
                "the session history is not valid JSON: {error}"
            ))
        })?;
        Ok(Self { entries })
    }

    /// Convert history attributed to `owner_id` into evaluation examples.
    ///
    /// Every entry must belong to the authorized owner: another owner's
    /// history is refused outright, never filtered out silently and never
    /// mixed into the dataset. Malformed entries and repeated ids are refused
    /// too, because the evaluation splits and the stored example rows are
    /// keyed by example id.
    pub fn into_examples_for_owner(self, owner_id: &str) -> Result<Vec<EvalExample>> {
        let owner_id = owner_id.trim();
        if owner_id.is_empty() {
            return Err(EvolutionError::PolicyViolation(
                "session history requires an authorized owner".into(),
            ));
        }
        let mut seen = std::collections::HashSet::with_capacity(self.entries.len());
        let mut examples = Vec::with_capacity(self.entries.len());
        for (index, entry) in self.entries.into_iter().enumerate() {
            let entry_owner = entry.owner_id.trim();
            if entry_owner != owner_id {
                return Err(EvolutionError::PolicyViolation(format!(
                    "the session history entry {index} belongs to `{entry_owner}`, not the \
                     authorized owner `{owner_id}`; another owner's history is never mixed into \
                     a dataset"
                )));
            }
            let task_input = entry.task_input.trim();
            let expected_behavior = entry.expected_behavior.trim();
            if task_input.is_empty() || expected_behavior.is_empty() {
                return Err(EvolutionError::InvalidCandidate(format!(
                    "the session history entry {index} is malformed: task_input and \
                     expected_behavior are required"
                )));
            }
            let id = match entry.id.trim() {
                "" => format!("history-{index}"),
                id => id.to_string(),
            };
            if !seen.insert(id.clone()) {
                return Err(EvolutionError::InvalidCandidate(format!(
                    "the session history entry id `{id}` is repeated"
                )));
            }
            examples.push(EvalExample::new(
                id,
                task_input,
                expected_behavior,
                DatasetSource::SessionHistory,
            ));
        }
        Ok(examples)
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
    fn session_history_is_attributed_and_converted_for_its_owner() {
        let history = r#"[
            {"owner_id": "local-user", "task_input": "cut a release", "expected_behavior": "tags first"},
            {"owner_id": "local-user", "id": "s-2", "task_input": "hotfix", "expected_behavior": "changelog included"}
        ]"#;
        let examples = SessionHistoryDataset::from_json(history)
            .unwrap()
            .into_examples_for_owner("local-user")
            .unwrap();
        assert_eq!(examples.len(), 2);
        assert_eq!(examples[0].id, "history-0");
        assert_eq!(examples[1].id, "s-2");
        assert!(examples
            .iter()
            .all(|example| example.source == DatasetSource::SessionHistory));
    }

    #[test]
    fn another_owners_history_is_refused_not_filtered() {
        let history = r#"[
            {"owner_id": "local-user", "task_input": "mine", "expected_behavior": "rubric"},
            {"owner_id": "someone-else", "task_input": "theirs", "expected_behavior": "rubric"}
        ]"#;
        let error = SessionHistoryDataset::from_json(history)
            .unwrap()
            .into_examples_for_owner("local-user")
            .unwrap_err();
        let message = error.to_string();
        assert!(message.contains("someone-else"), "{message}");
        assert!(message.contains("local-user"), "{message}");
    }

    #[test]
    fn history_without_an_authorized_owner_is_refused() {
        let history =
            r#"[{"owner_id": "local-user", "task_input": "t", "expected_behavior": "r"}]"#;
        assert!(SessionHistoryDataset::from_json(history)
            .unwrap()
            .into_examples_for_owner("  ")
            .is_err());
    }

    #[test]
    fn malformed_history_entries_are_refused() {
        for history in [
            "not json",
            "{}",
            r#"[{"task_input": "t", "expected_behavior": "r"}]"#,
            r#"[{"owner_id": "local-user", "expected_behavior": "r"}]"#,
            r#"[{"owner_id": "local-user", "task_input": "  ", "expected_behavior": "r"}]"#,
            r#"[{"owner_id": "local-user", "task_input": "t", "expected_behavior": ""}]"#,
        ] {
            let parsed = SessionHistoryDataset::from_json(history);
            match parsed {
                Err(_) => {}
                Ok(dataset) => assert!(
                    dataset.into_examples_for_owner("local-user").is_err(),
                    "{history} must be refused"
                ),
            }
        }
    }

    #[test]
    fn repeated_history_ids_are_refused() {
        let history = r#"[
            {"owner_id": "local-user", "id": "same", "task_input": "a", "expected_behavior": "r"},
            {"owner_id": "local-user", "id": "same", "task_input": "b", "expected_behavior": "r"}
        ]"#;
        let error = SessionHistoryDataset::from_json(history)
            .unwrap()
            .into_examples_for_owner("local-user")
            .unwrap_err();
        assert!(error.to_string().contains("same"), "{error}");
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
