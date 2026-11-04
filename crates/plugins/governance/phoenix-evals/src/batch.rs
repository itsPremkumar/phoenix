//! The batch trajectory runner.
//!
//! A trajectory dataset is built by running the agent over many prompts. The runner reads a
//! JSONL file of prompts, runs them, and writes one trajectory per prompt.
//!
//! Two properties make the output usable as training data:
//!
//! 1. **The tool statistics are derived from the live registry**, not from a hard-coded
//!    list. A trajectory that claims a tool the agent does not have is a trajectory that
//!    teaches the model to hallucinate, so the tool names are filtered against the registry
//!    before the trajectory is written.
//! 2. **The run is resumable.** Each batch writes its own file, and a batch that is
//!    interrupted leaves the batches that finished intact.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// One prompt in a dataset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prompt {
    /// The prompt's text.
    pub prompt: String,
    /// The prompt's id, when the dataset carries one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Anything else the dataset carried.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

/// The statistics of one tool in a trajectory.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolStats {
    /// How many times the tool was called.
    pub count: u64,
    /// How many of the calls succeeded.
    pub success: u64,
    /// How many of the calls failed.
    pub failure: u64,
}

/// The statistics of every tool in a trajectory.
pub type ToolStatsTable = BTreeMap<String, ToolStats>;

/// One trajectory: a prompt, what the agent did, and how it ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trajectory {
    /// The prompt's id.
    pub id: String,
    /// The prompt's text.
    pub prompt: String,
    /// The turns of the trajectory.
    pub turns: Vec<Turn>,
    /// How many assistant turns the trajectory holds.
    pub assistant_turns: u64,
    /// How many assistant turns carried reasoning.
    pub turns_with_reasoning: u64,
    /// The statistics of every tool the trajectory called.
    pub tool_stats: ToolStatsTable,
    /// Whether the run finished cleanly.
    pub ok: bool,
    /// Why the run failed, when it did.
    pub error: Option<String>,
}

/// One turn of a trajectory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    /// Who spoke.
    pub role: String,
    /// What was said.
    pub content: String,
    /// The tool this turn calls.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    /// Whether the call failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<bool>,
}

/// A runner failure.
#[derive(Debug, Error)]
pub enum BatchError {
    #[error("the dataset could not be read: {0}")]
    Unreadable(String),
    #[error("the dataset line {0} is not valid: {1}")]
    Malformed(usize, String),
    #[error("the batch could not be written: {0}")]
    Unwritable(String),
}

/// Read a JSONL prompt dataset.
///
/// A line that is not valid is reported with its number, not skipped: a dataset with a
/// broken line is a dataset the operator needs to know about.
pub fn read_dataset(path: &Path) -> Result<Vec<Prompt>, BatchError> {
    let contents =
        std::fs::read_to_string(path).map_err(|error| BatchError::Unreadable(error.to_string()))?;
    let mut prompts = Vec::new();
    for (index, line) in contents.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let prompt: Prompt = serde_json::from_str(trimmed)
            .map_err(|error| BatchError::Malformed(index + 1, error.to_string()))?;
        prompts.push(prompt);
    }
    Ok(prompts)
}

/// Write a batch of trajectories as JSONL.
pub fn write_batch(path: &Path, trajectories: &[Trajectory]) -> Result<(), BatchError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| BatchError::Unwritable(error.to_string()))?;
    }
    let mut body = String::new();
    for trajectory in trajectories {
        let line = serde_json::to_string(trajectory)
            .map_err(|error| BatchError::Unwritable(error.to_string()))?;
        body.push_str(&line);
        body.push('\n');
    }
    std::fs::write(path, body).map_err(|error| BatchError::Unwritable(error.to_string()))
}

/// The batch file a run writes for a chunk of prompts.
pub fn batch_path(output: &Path, index: usize) -> PathBuf {
    output.join(format!("batch_{index}.jsonl"))
}

/// The statistics of the tools a trajectory used.
///
/// The names are filtered against the live registry: a trajectory that names a tool the
/// agent does not have is a trajectory that teaches the model to hallucinate.
pub fn tool_stats(turns: &[Turn], known_tools: &[String]) -> ToolStatsTable {
    let mut stats: ToolStatsTable = BTreeMap::new();
    for turn in turns {
        let Some(tool) = &turn.tool else {
            continue;
        };
        if !known_tools.iter().any(|known| known == tool) {
            continue;
        }
        let entry = stats.entry(tool.clone()).or_default();
        entry.count += 1;
        if turn.failed == Some(true) {
            entry.failure += 1;
        } else {
            entry.success += 1;
        }
    }
    stats
}

/// Build a trajectory from the turns a run produced.
pub fn build_trajectory(
    id: &str,
    prompt: &str,
    turns: Vec<Turn>,
    known_tools: &[String],
    error: Option<String>,
) -> Trajectory {
    let assistant_turns = turns.iter().filter(|turn| turn.role == "assistant").count() as u64;
    let turns_with_reasoning = turns
        .iter()
        .filter(|turn| turn.role == "assistant" && !turn.content.trim().is_empty())
        .count() as u64;
    Trajectory {
        id: id.to_string(),
        prompt: prompt.to_string(),
        tool_stats: tool_stats(&turns, known_tools),
        turns,
        assistant_turns,
        turns_with_reasoning,
        ok: error.is_none(),
        error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dataset_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prompts.jsonl");
        std::fs::write(
            &path,
            "{\"prompt\":\"one\"}\n{\"prompt\":\"two\",\"id\":\"b\"}\n",
        )
        .unwrap();
        let prompts = read_dataset(&path).unwrap();
        assert_eq!(prompts.len(), 2);
        assert_eq!(prompts[0].prompt, "one");
        assert_eq!(prompts[1].id.as_deref(), Some("b"));
    }

    #[test]
    fn a_broken_line_is_reported_with_its_number() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prompts.jsonl");
        std::fs::write(&path, "{\"prompt\":\"one\"}\nnot json\n").unwrap();
        let error = read_dataset(&path).unwrap_err();
        assert!(matches!(error, BatchError::Malformed(2, _)));
    }

    #[test]
    fn a_blank_line_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prompts.jsonl");
        std::fs::write(&path, "{\"prompt\":\"one\"}\n\n{\"prompt\":\"two\"}\n").unwrap();
        assert_eq!(read_dataset(&path).unwrap().len(), 2);
    }

    #[test]
    fn a_batch_is_written_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out").join("batch_0.jsonl");
        let trajectories = vec![build_trajectory(
            "a",
            "do it",
            vec![Turn {
                role: "assistant".into(),
                content: "done".into(),
                tool: None,
                failed: None,
            }],
            &[],
            None,
        )];
        write_batch(&path, &trajectories).unwrap();
        let contents = std::fs::read_to_string(&path).unwrap();
        assert_eq!(contents.lines().count(), 1);
        let parsed: Trajectory = serde_json::from_str(contents.lines().next().unwrap()).unwrap();
        assert_eq!(parsed.id, "a");
        assert!(parsed.ok);
    }

    #[test]
    fn the_tool_statistics_count_successes_and_failures() {
        let turns = vec![
            Turn {
                role: "assistant".into(),
                content: String::new(),
                tool: Some("fs_read".into()),
                failed: Some(false),
            },
            Turn {
                role: "assistant".into(),
                content: String::new(),
                tool: Some("fs_read".into()),
                failed: Some(true),
            },
            Turn {
                role: "assistant".into(),
                content: String::new(),
                tool: Some("fs_write".into()),
                failed: Some(false),
            },
        ];
        let stats = tool_stats(&turns, &["fs_read".into(), "fs_write".into()]);
        assert_eq!(stats["fs_read"].count, 2);
        assert_eq!(stats["fs_read"].success, 1);
        assert_eq!(stats["fs_read"].failure, 1);
        assert_eq!(stats["fs_write"].count, 1);
    }

    #[test]
    fn a_tool_the_agent_does_not_have_is_left_out() {
        // A trajectory that names a tool the agent does not have teaches the model to
        // hallucinate, so it is filtered out.
        let turns = vec![Turn {
            role: "assistant".into(),
            content: String::new(),
            tool: Some("imaginary_tool".into()),
            failed: None,
        }];
        let stats = tool_stats(&turns, &["fs_read".into()]);
        assert!(stats.is_empty());
    }

    #[test]
    fn a_failed_run_is_recorded_as_such() {
        let trajectory = build_trajectory("a", "do it", Vec::new(), &[], Some("it broke".into()));
        assert!(!trajectory.ok);
        assert_eq!(trajectory.error.as_deref(), Some("it broke"));
    }

    #[test]
    fn the_batch_path_is_derived_from_the_index() {
        let path = batch_path(Path::new("out"), 3);
        assert!(path.to_string_lossy().ends_with("batch_3.jsonl"));
    }
}
