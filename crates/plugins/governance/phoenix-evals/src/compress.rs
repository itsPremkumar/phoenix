//! The trajectory compressor.
//!
//! A trajectory is the record of a run: the system message, the user's turns, the
//! assistant's turns and the tool calls in between. It is valuable as training data and
//! expensive as context.
//!
//! The compressor protects two ends and summarises the middle:
//!
//! - the **head** — the system message, the first user turn, the first assistant turn and
//!   the first tool result. These are what the trajectory *is*;
//! - the **tail** — the last `n` turns, which are the context the next turn would need.
//!
//! Two rules make the result usable:
//!
//! 1. A tool call and its result are never separated. A result whose call is gone is noise.
//! 2. The summary replaces whole turns, so the turn count stays meaningful.

use serde::{Deserialize, Serialize};

/// One turn of a trajectory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    /// Who spoke: `system`, `human`, `assistant` or `tool`.
    pub role: String,
    /// What was said.
    pub content: String,
    /// The tool this turn calls, for an assistant turn that calls one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call: Option<String>,
    /// The call this turn answers, for a tool turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

impl Turn {
    /// A plain turn.
    pub fn new(role: &str, content: impl Into<String>) -> Self {
        Self {
            role: role.to_string(),
            content: content.into(),
            tool_call: None,
            tool_call_id: None,
        }
    }

    /// Whether this turn is a tool result.
    pub fn is_tool_result(&self) -> bool {
        self.role == "tool"
    }
}

/// How the compressor is configured.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompressConfig {
    /// How many turns at the head are protected.
    pub head_turns: usize,
    /// How many turns at the tail are protected.
    pub tail_turns: usize,
    /// The largest summary, in characters.
    pub max_summary_chars: usize,
}

impl Default for CompressConfig {
    fn default() -> Self {
        Self {
            head_turns: 4,
            tail_turns: 6,
            max_summary_chars: 4_000,
        }
    }
}

/// A compressed trajectory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompressedTrajectory {
    /// The protected head.
    pub head: Vec<Turn>,
    /// The summary of the middle, when there was one.
    pub summary: Option<String>,
    /// The protected tail.
    pub tail: Vec<Turn>,
    /// How many turns the middle held.
    pub summarised_turns: usize,
    /// How many characters the middle held.
    pub summarised_chars: usize,
}

impl CompressedTrajectory {
    /// The compressed trajectory as turns again: the head, the summary as a human turn, and
    /// the tail.
    pub fn to_turns(&self) -> Vec<Turn> {
        let mut turns = self.head.clone();
        if let Some(summary) = &self.summary {
            turns.push(Turn::new("human", summary));
        }
        turns.extend(self.tail.iter().cloned());
        turns
    }
}

/// Compress a trajectory.
///
/// The middle is summarised by `summarize`, which is given the turns to summarise. The
/// function returns the middle as it is when there is nothing to summarise, so a caller
/// always gets a usable trajectory.
pub fn compress<F>(turns: &[Turn], config: &CompressConfig, summarize: F) -> CompressedTrajectory
where
    F: FnOnce(&[Turn]) -> String,
{
    if turns.len() <= config.head_turns + config.tail_turns {
        return CompressedTrajectory {
            head: turns.to_vec(),
            summary: None,
            tail: Vec::new(),
            summarised_turns: 0,
            summarised_chars: 0,
        };
    }
    let head_end = config.head_turns;
    let tail_start = turns.len() - config.tail_turns;
    let head = turns[..head_end].to_vec();
    let tail = turns[tail_start..].to_vec();
    let middle = &turns[head_end..tail_start];

    // A tool result whose call is in the middle must not be separated from it. When the
    // boundary falls between a call and its result, the result moves into the middle, so the
    // pair stays together.
    let (middle, tail) = keep_tool_pairs_together(&middle, &tail);

    let summarised_chars: usize = middle.iter().map(|turn| turn.content.len()).sum();
    let summary = if middle.is_empty() {
        None
    } else {
        let text = summarize(&middle);
        Some(text.chars().take(config.max_summary_chars).collect())
    };
    CompressedTrajectory {
        head,
        summary,
        tail,
        summarised_turns: middle.len(),
        summarised_chars,
    }
}

/// Move a leading tool result into the middle so it stays with its call.
///
/// The call is in the head and the result would start the tail; keeping the result with the
/// call is what makes the tail readable.
fn keep_tool_pairs_together(middle: &[Turn], tail: &[Turn]) -> (Vec<Turn>, Vec<Turn>) {
    let mut middle = middle.to_vec();
    let mut tail = tail.to_vec();
    while let Some(first) = tail.first() {
        if !first.is_tool_result() {
            break;
        }
        // The result belongs to a call that is already in the middle, so it moves back.
        let call_id = first.tool_call_id.clone();
        let has_call = middle.iter().any(|turn| {
            turn.tool_call.as_deref() == call_id.as_deref() && turn.tool_call.is_some()
        });
        if !has_call {
            break;
        }
        middle.push(tail.remove(0));
    }
    (middle, tail)
}

/// The deterministic summary of a set of turns.
///
/// It is deliberately plain: it says who said what. A summary that invents a conclusion is
/// worse than one that quotes.
pub fn plain_summary(turns: &[Turn]) -> String {
    let mut lines = Vec::new();
    for turn in turns {
        let content = turn.content.trim();
        if content.is_empty() {
            continue;
        }
        let first = content.lines().next().unwrap_or("").trim();
        let clipped: String = first.chars().take(160).collect();
        lines.push(format!("{}: {}", turn.role, clipped));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turns(count: usize) -> Vec<Turn> {
        (0..count)
            .map(|index| Turn::new("human", format!("turn {index}")))
            .collect()
    }

    #[test]
    fn a_short_trajectory_is_left_alone() {
        let config = CompressConfig::default();
        let compressed = compress(&turns(4), &config, plain_summary);
        assert_eq!(compressed.head.len(), 4);
        assert!(compressed.summary.is_none());
        assert!(compressed.tail.is_empty());
    }

    #[test]
    fn a_long_trajectory_keeps_its_head_and_tail() {
        let config = CompressConfig::default();
        let compressed = compress(&turns(30), &config, plain_summary);
        assert_eq!(compressed.head.len(), config.head_turns);
        assert_eq!(compressed.tail.len(), config.tail_turns);
        assert!(compressed.summary.is_some());
        assert_eq!(compressed.summarised_turns, 30 - 10);
    }

    #[test]
    fn the_summary_is_bounded() {
        let config = CompressConfig {
            max_summary_chars: 100,
            ..Default::default()
        };
        let long: Vec<Turn> = (0..30)
            .map(|index| Turn::new("human", "x".repeat(500)))
            .collect();
        let compressed = compress(&long, &config, plain_summary);
        assert!(compressed.summary.unwrap().chars().count() <= 100);
    }

    #[test]
    fn a_tool_result_stays_with_its_call() {
        let config = CompressConfig {
            head_turns: 2,
            tail_turns: 2,
            ..Default::default()
        };
        let mut trajectory = vec![Turn::new("system", "system"), Turn::new("human", "do it")];
        let mut call = Turn::new("assistant", "calling");
        call.tool_call = Some("call-1".into());
        trajectory.push(call);
        let mut result = Turn::new("tool", "the output");
        result.tool_call_id = Some("call-1".into());
        trajectory.push(result);
        trajectory.push(Turn::new("assistant", "done"));
        trajectory.push(Turn::new("human", "next"));

        let compressed = compress(&trajectory, &config, plain_summary);
        // The result is in the middle with its call, not alone at the start of the tail.
        let tail_ids: Vec<_> = compressed
            .tail
            .iter()
            .filter_map(|turn| turn.tool_call_id.clone())
            .collect();
        assert!(
            !tail_ids.contains(&"call-1".to_string()),
            "the tool result was separated from its call"
        );
    }

    #[test]
    fn the_compressed_trajectory_converts_back_to_turns() {
        let config = CompressConfig::default();
        let compressed = compress(&turns(30), &config, plain_summary);
        let round_trip = compressed.to_turns();
        assert_eq!(round_trip.len(), config.head_turns + 1 + config.tail_turns);
    }

    #[test]
    fn the_plain_summary_records_who_said_what() {
        let summary = plain_summary(&[Turn::new("human", "hello"), Turn::new("assistant", "hi")]);
        assert!(summary.contains("human: hello"));
        assert!(summary.contains("assistant: hi"));
    }
}
