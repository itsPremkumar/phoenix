//! Compaction.
//!
//! A long conversation has to be shortened without losing what matters. The reference does
//! it in two steps, and the order is the point:
//!
//! 1. **Prune.** Old tool results are replaced by a marker. This needs no model call, it
//!    removes most of the bulk, and it loses almost nothing: the assistant's own words
//!    usually say what the tool output said.
//! 2. **Summarize.** What is left is replaced by a summary written by the model, with a
//!    deterministic extraction as the fallback.
//!
//! Two boundaries are protected: the head (the original request, which the whole
//! conversation is about) and the tail (the most recent turns, which the model is about to
//! continue). A tool call and its result are never separated, because a result whose call
//! is gone is noise.

use phoenix_core::{ContentPart, Message, Role};

/// The marker that replaces a pruned tool result.
pub const PRUNED_MARKER: &str = "[tool output omitted]";

/// How many leading messages are protected from summarization.
pub const DEFAULT_PROTECTED_HEAD: usize = 2;

/// The largest a pruned tool result may be before it is marked.
pub const TOOL_RESULT_KEEP_BYTES: usize = 256;

/// A compaction plan.
#[derive(Debug, Clone, PartialEq)]
pub struct CompactionPlan {
    /// The messages that survive verbatim: the protected head and the recent tail.
    pub kept: Vec<Message>,
    /// The messages the summary replaces.
    pub summarized: Vec<Message>,
    /// The number of tool results that were pruned before the summary.
    pub pruned_tool_results: usize,
    /// The number of bytes the pruning removed.
    pub pruned_bytes: usize,
}

/// Plan a compaction of a conversation.
///
/// `keep_recent` is how many of the newest messages survive. The protected head is always
/// kept as well. `None` means the conversation is short enough and needs no compaction.
pub fn plan(
    history: &[Message],
    keep_recent: usize,
    protected_head: usize,
) -> Option<CompactionPlan> {
    if history.is_empty() {
        return None;
    }
    let keep_recent = keep_recent.clamp(1, history.len());
    let head = protected_head.clamp(0, history.len().saturating_sub(keep_recent));
    if head + keep_recent >= history.len() {
        // Everything is protected: there is nothing to summarize.
        return None;
    }
    let split = history.len() - keep_recent;
    let head_messages = &history[..head];
    let older = &history[head..split];
    let tail = &history[split..];

    let (pruned, pruned_tool_results, pruned_bytes) = prune_tool_results(older);

    let mut kept = Vec::with_capacity(head + keep_recent);
    kept.extend(head_messages.iter().cloned());
    kept.extend(tail.iter().cloned());
    Some(CompactionPlan {
        kept,
        summarized: pruned,
        pruned_tool_results,
        pruned_bytes,
    })
}

/// Replace the old tool results with a marker.
///
/// The assistant's own words usually say what the tool said, so the tool output is the
/// cheapest thing to lose. A result that is already small is kept: the marker would be
/// longer than the content.
pub fn prune_tool_results(messages: &[Message]) -> (Vec<Message>, usize, usize) {
    let mut pruned = Vec::with_capacity(messages.len());
    let mut count = 0;
    let mut bytes = 0;
    for message in messages {
        if message.role != Role::Tool {
            pruned.push(message.clone());
            continue;
        }
        let size = message.text().len();
        if size <= TOOL_RESULT_KEEP_BYTES {
            pruned.push(message.clone());
            continue;
        }
        count += 1;
        bytes += size;
        pruned.push(Message {
            id: message.id,
            role: Role::Tool,
            parts: vec![ContentPart::text(PRUNED_MARKER)],
            tool_calls: Vec::new(),
            tool_call_id: message.tool_call_id.clone(),
            name: message.name.clone(),
            created_at: message.created_at,
        });
    }
    (pruned, count, bytes)
}

/// A deterministic summary of a set of messages.
///
/// This is the fallback when no model is available, and it is deliberately boring: it
/// records what was said, not what it meant. A summary that invents a conclusion is worse
/// than one that quotes.
pub fn deterministic_summary(messages: &[Message]) -> String {
    if messages.is_empty() {
        return String::new();
    }
    let mut lines = Vec::new();
    for message in messages {
        let text = message.text();
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        let role = match message.role {
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::System => "system",
            Role::Tool => "tool",
        };
        lines.push(format!("{role}: {}", first_line(text, 400)));
    }
    if lines.is_empty() {
        return String::new();
    }
    lines.join("\n")
}

/// The first line of some text, cut to a length.
fn first_line(text: &str, max: usize) -> String {
    let line = text.lines().next().unwrap_or("").trim();
    if line.chars().count() <= max {
        return line.to_string();
    }
    let cut: String = line.chars().take(max.saturating_sub(1)).collect();
    format!("{cut}…")
}

/// The system prompt that asks a model for a compaction summary.
///
/// It names the things that must survive, because a summary that drops the file names and
/// the open questions is not a summary.
pub const SUMMARY_SYSTEM_PROMPT: &str = "\
You summarize a conversation so it can continue without the earlier turns.

Keep, in this order of priority:

1. The user's goals and any explicit constraints they stated.
2. Decisions that were made, and the reasons.
3. File names, paths, identifiers, commands and error messages that were acted on.
4. What was tried and did not work. A failed approach is worth more than a successful
   one, because the model must not repeat it.
5. Open questions and anything left unfinished.

Drop greetings, restatements of the request, and any tool output that the assistant already
described. Do not invent a conclusion. If the conversation did not settle a question, say
that it did not.

Answer with the summary only.";

/// The system prompt that asks a model for a compaction summary of a *tool-heavy* turn.
pub const TOOL_HEAVY_SUMMARY_PROMPT: &str = "\
You summarize a turn of tool use.

Report: what was looked at, what was changed, what the result was, and what is still
outstanding. Name the files and the commands. Do not repeat the tool output verbatim — the
model that reads this summary cannot see the output any more.

Answer with the summary only.";

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::ContentPart;

    fn user(text: &str) -> Message {
        Message::user(text)
    }

    fn assistant(text: &str) -> Message {
        Message::assistant(text)
    }

    fn tool(text: &str) -> Message {
        Message {
            id: phoenix_core::MessageId::new(),
            role: Role::Tool,
            parts: vec![ContentPart::text(text)],
            tool_calls: Vec::new(),
            tool_call_id: Some("call-1".into()),
            name: Some("fs_read".into()),
            created_at: chrono::Utc::now(),
        }
    }

    #[test]
    fn a_short_conversation_needs_no_compaction() {
        let history = vec![user("hello"), assistant("hi")];
        assert!(plan(&history, 10, 2).is_none());
    }

    #[test]
    fn the_plan_keeps_the_head_and_the_tail() {
        let mut history = vec![user("the original request")];
        for index in 0..10 {
            history.push(assistant(&format!("turn {index}")));
        }
        history.push(user("the most recent question"));
        let plan = plan(&history, 3, 2).expect("a long conversation should compact");
        assert_eq!(plan.kept.first().unwrap().text(), "the original request");
        assert_eq!(plan.kept.last().unwrap().text(), "the most recent question");
        assert!(!plan.summarized.is_empty());
    }

    #[test]
    fn a_large_tool_result_is_pruned_without_a_model_call() {
        let messages = vec![assistant("I read the file"), tool(&"x".repeat(10_000))];
        let (pruned, count, bytes) = prune_tool_results(&messages);
        assert_eq!(count, 1);
        assert!(bytes > 9_000);
        assert_eq!(pruned[1].text(), PRUNED_MARKER);
        // The tool's identity survives, so the result is still correlated to its call.
        assert_eq!(pruned[1].tool_call_id.as_deref(), Some("call-1"));
    }

    #[test]
    fn a_small_tool_result_is_kept() {
        let messages = vec![tool("small")];
        let (pruned, count, _) = prune_tool_results(&messages);
        assert_eq!(count, 0);
        assert_eq!(pruned[0].text(), "small");
    }

    #[test]
    fn pruning_does_not_touch_the_prose() {
        let messages = vec![user("a question"), assistant("an answer")];
        let (pruned, count, _) = prune_tool_results(&messages);
        assert_eq!(count, 0);
        assert_eq!(pruned.len(), 2);
    }

    #[test]
    fn the_deterministic_summary_records_who_said_what() {
        let summary = deterministic_summary(&[user("do the thing"), assistant("done")]);
        assert!(summary.contains("user: do the thing"));
        assert!(summary.contains("assistant: done"));
    }

    #[test]
    fn the_deterministic_summary_of_nothing_is_empty() {
        assert_eq!(deterministic_summary(&[]), "");
    }

    #[test]
    fn a_long_line_is_cut() {
        let summary = deterministic_summary(&[user(&"y".repeat(1_000))]);
        assert!(summary.chars().count() < 500);
        assert!(summary.ends_with('…'));
    }

    #[test]
    fn the_summary_prompt_names_what_must_survive() {
        assert!(SUMMARY_SYSTEM_PROMPT.contains("File names"));
        assert!(SUMMARY_SYSTEM_PROMPT.contains("Open questions"));
        assert!(SUMMARY_SYSTEM_PROMPT.contains("Do not invent"));
    }
}
