use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    pub role: String,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

impl Turn {
    pub fn new(role: &str, content: impl Into<String>) -> Self {
        Self {
            role: role.to_string(),
            content: content.into(),
            tool_call: None,
            tool_call_id: None,
        }
    }

    pub fn is_tool_result(&self) -> bool {
        self.role == "tool"
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompressConfig {
    pub head_turns: usize,
    pub tail_turns: usize,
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompressedTrajectory {
    pub head: Vec<Turn>,
    pub summary: Option<String>,
    pub tail: Vec<Turn>,
    pub summarised_turns: usize,
    pub summarised_chars: usize,
}

impl CompressedTrajectory {
    pub fn to_turns(&self) -> Vec<Turn> {
        let mut turns = self.head.clone();
        if let Some(summary) = &self.summary {
            turns.push(Turn::new("human", summary));
        }
        turns.extend(self.tail.iter().cloned());
        turns
    }
}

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

fn keep_tool_pairs_together(middle: &[Turn], tail: &[Turn]) -> (Vec<Turn>, Vec<Turn>) {
    let mut middle = middle.to_vec();
    let mut tail = tail.to_vec();
    while let Some(first) = tail.first() {
        if !first.is_tool_result() {
            break;
        }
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
            .map(|_index| Turn::new("human", "x".repeat(500)))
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
