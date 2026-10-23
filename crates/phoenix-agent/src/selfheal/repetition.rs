//! The repetition detectors.
//!
//! Two different failures look similar and need different responses:
//!
//! * **Text repetition.** The model's output loops on itself — the same paragraph over
//!   and over. The fix is to cancel the stream and retry once, because the retry will
//!   usually produce a different answer.
//! * **Tool repetition.** The model calls the same tool with the same arguments over and
//!   over. The fix is to break the loop and report why, because retrying the same call
//!   will produce the same result.
//!
//! Both are bounded. A detector that fires forever is worse than the failure it detects.

use std::collections::HashMap;

use super::{SelfHealAction, SelfHealContext, SelfHealDetector};

/// The smallest n-gram the text repetition detector looks at.
const NGRAM: usize = 8;

/// The share of repeated n-grams that counts as a loop.
const REPETITION_THRESHOLD: f64 = 0.6;

/// The detector for text that repeats itself.
#[derive(Debug, Clone)]
pub struct TextRepetitionDetector {
    /// The share of repeated n-grams that counts as a loop.
    pub threshold: f64,
    /// The shortest text the detector will judge. A short answer has too few n-grams for
    /// the ratio to mean anything.
    pub min_chars: usize,
}

impl Default for TextRepetitionDetector {
    fn default() -> Self {
        Self {
            threshold: REPETITION_THRESHOLD,
            min_chars: 200,
        }
    }
}

impl TextRepetitionDetector {
    /// The share of the text's n-grams that are repeats.
    pub fn repetition_ratio(text: &str) -> f64 {
        let cleaned: String = text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        let chars: Vec<char> = cleaned.chars().collect();
        if chars.len() < NGRAM * 2 {
            return 0.0;
        }
        let mut counts: HashMap<&[char], usize> = HashMap::new();
        let mut total = 0usize;
        for window in chars.windows(NGRAM) {
            *counts.entry(window).or_insert(0) += 1;
            total += 1;
        }
        if total == 0 {
            return 0.0;
        }
        let repeated: usize = counts.values().map(|count| count.saturating_sub(1)).sum();
        repeated as f64 / total as f64
    }
}

impl SelfHealDetector for TextRepetitionDetector {
    fn name(&self) -> &'static str {
        "text_repetition"
    }

    fn inspect(&self, context: &SelfHealContext<'_>) -> Option<SelfHealAction> {
        if context.text.len() < self.min_chars {
            return None;
        }
        let ratio = TextRepetitionDetector::repetition_ratio(context.text);
        if ratio < self.threshold {
            return None;
        }
        Some(SelfHealAction::Retry {
            reason: format!("the response repeated itself ({:.0}% repeated)", ratio * 100.0),
            inject: Some(
                "Your previous response repeated itself. Answer once, concisely, and stop.".to_string(),
            ),
        })
    }
}

/// The detector for a tool called with the same arguments over and over.
#[derive(Debug, Clone)]
pub struct ToolLoopDetector {
    /// How many identical calls end the loop.
    pub max_repeats: usize,
}

impl Default for ToolLoopDetector {
    fn default() -> Self {
        Self { max_repeats: 4 }
    }
}

impl ToolLoopDetector {
    /// The detector with a custom repeat budget.
    pub fn new(max_repeats: usize) -> Self {
        Self {
            max_repeats: max_repeats.clamp(2, 32),
        }
    }
}

impl SelfHealDetector for ToolLoopDetector {
    fn name(&self) -> &'static str {
        "tool_loop"
    }

    fn inspect(&self, context: &SelfHealContext<'_>) -> Option<SelfHealAction> {
        let Some(current) = context.current_tool_key else {
            return None;
        };
        let repeats = context
            .previous_tool_keys
            .iter()
            .filter(|key| key.as_str() == current)
            .count();
        if repeats + 1 < self.max_repeats {
            return None;
        }
        Some(SelfHealAction::Break {
            reason: format!(
                "the same call was repeated {} time(s); the loop was broken",
                repeats + 1
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ordinary_answer_is_not_repetitive() {
        let text = "The configuration sets the port to 8181 and binds to 127.0.0.1. \
                    The database lives in phoenix.db next to the configuration file. \
                    Memory is pruned at startup according to the retention setting.";
        assert!(TextRepetitionDetector::repetition_ratio(text) < 0.6);
    }

    #[test]
    fn a_looping_answer_is_detected() {
        let text = "I will now read the file and report its contents. ".repeat(20);
        assert!(TextRepetitionDetector::repetition_ratio(&text) > 0.6);
        let detector = TextRepetitionDetector::default();
        let context = SelfHealContext::text_only(&text, 0);
        match detector.inspect(&context) {
            Some(SelfHealAction::Retry { reason, .. }) => {
                assert!(reason.contains("repeated"));
            }
            other => panic!("expected a retry, got {other:?}"),
        }
    }

    #[test]
    fn a_short_answer_is_not_judged() {
        let detector = TextRepetitionDetector::default();
        // The text is long enough to loop but too short to judge: a short answer has too
        // few n-grams for the ratio to mean anything.
        let text = "ok ".repeat(60);
        assert!(text.len() < detector.min_chars);
        let context = SelfHealContext::text_only(&text, 0);
        assert!(detector.inspect(&context).is_none());
    }

    #[test]
    fn the_tool_loop_breaks_after_the_repeat_budget() {
        let detector = ToolLoopDetector::new(4);
        // Three identical calls have already happened; the fourth breaks the loop.
        let keys = vec![
            "fs_read:a".to_string(),
            "fs_read:a".to_string(),
            "fs_read:a".to_string(),
            "other".to_string(),
        ];
        let context = SelfHealContext {
            text: "",
            tool_calls: &[],
            iteration: 0,
            previous_tool_keys: &keys,
            current_tool_key: Some("fs_read:a"),
        };
        match detector.inspect(&context) {
            Some(SelfHealAction::Break { reason }) => {
                assert!(reason.contains("repeated"));
            }
            other => panic!("expected a break, got {other:?}"),
        }
    }

    #[test]
    fn a_different_call_does_not_break_the_loop() {
        let detector = ToolLoopDetector::new(4);
        let keys = vec!["fs_read:a".to_string(), "fs_read:a".to_string()];
        let context = SelfHealContext {
            text: "",
            tool_calls: &[],
            iteration: 0,
            previous_tool_keys: &keys,
            current_tool_key: Some("fs_grep:b"),
        };
        assert!(detector.inspect(&context).is_none());
    }
}
