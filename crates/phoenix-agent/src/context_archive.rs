//! The context window archive.
//!
//! Compaction is lossy by design: the older turns are replaced by a summary so the model
//! can keep working in a window that fits. But a *long-running* task is not one window —
//! it is ten or twenty of them, and each compaction throws away everything the previous
//! windows said except what one summary could carry.
//!
//! The archive fixes that in two parts:
//!
//! 1. **The window is kept.** Every time a window fills up, the complete set of messages
//!    the model was holding is written to the store, verbatim. Nothing is summarised away:
//!    the window can be read back, message by message, and searched.
//! 2. **The lineage is carried.** The summary of a window does not replace the summaries of
//!    the windows before it. Each compaction produces a *lineage*: a numbered list of every
//!    window that came before, each with the request that opened it and the summary that
//!    replaced it. The model sees the whole sequence, not just the last link.
//!
//! The two parts answer different questions. The lineage answers "what has this task been
//! doing so far, and in what order?" — the question a continuing task asks when it
//! resumes. The archive answers "what exactly did the agent see in window four?" — the
//! question a later turn asks when it needs the evidence rather than the account.
//!
//! The lineage is bounded on purpose. It is the *sum* of the per-window summaries, not a
//! summary of the summaries, so ten windows cost ten summaries and not an exponential
//! tower of nested condensation.

use phoenix_core::{Message, Role};
use phoenix_storage::{ContextWindowRow, WindowReason};

/// How much of a window summary the lineage keeps per window.
///
/// A lineage of twenty windows at this size is already a lot of prompt. The full summary
/// is still in the archive and can be read back on demand.
pub const LINEAGE_SUMMARY_BYTES: usize = 600;

/// How much of a window's opening request the lineage keeps.
pub const LINEAGE_PROMPT_BYTES: usize = 200;

/// One message of an archived window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedMessage {
    /// The message's position inside the window, counting from zero.
    pub position: i64,
    /// The id of the message in the transcript.
    pub message_id: String,
    /// The role that produced the message.
    pub role: String,
    /// The tool that produced the message, when it was a tool result.
    pub name: Option<String>,
    /// The message's text.
    pub content: String,
    /// The number of bytes the message held.
    pub bytes: i64,
    /// When the message was created.
    pub created_at: String,
}

/// A captured context window, ready to be written to the archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedWindow {
    /// Why the window was archived.
    pub reason: WindowReason,
    /// The window's messages, in order.
    pub messages: Vec<CapturedMessage>,
    /// The user prompt that opened the window.
    pub prompt: String,
    /// The number of bytes the window held.
    pub bytes: usize,
    /// The estimated token count of the window.
    pub tokens: u64,
}

/// The digest of one archived window.
///
/// This is what the lineage is built from: enough to say what the window was and what
/// came out of it, in a fraction of the space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowDigest {
    /// Which window of the thread this is, counting from one.
    pub seq: i64,
    /// Why the window was archived.
    pub reason: String,
    /// The user prompt that opened the window.
    pub prompt: String,
    /// The summary that replaced the window.
    pub summary: String,
    /// The number of messages the window held.
    pub message_count: i64,
    /// The number of bytes the window held.
    pub bytes: i64,
    /// When the window was archived.
    pub created_at: String,
}

/// Capture a context window.
///
/// The window is captured *as it was*: every message, verbatim, including the tool
/// results. The point of the archive is that it can be trusted — a later turn that reads
/// window four sees what the model saw, not a description of it.
pub fn capture(history: &[Message], reason: WindowReason) -> CapturedWindow {
    let mut messages = Vec::with_capacity(history.len());
    let mut bytes = 0usize;
    let mut tokens = 0u64;
    for (position, message) in history.iter().enumerate() {
        let content = render_message(message);
        let content_bytes = content.len();
        bytes += content_bytes;
        tokens += message.estimated_tokens();
        messages.push(CapturedMessage {
            position: position as i64,
            message_id: message.id.to_string(),
            role: message.role.as_str().to_string(),
            name: message.name.clone(),
            content,
            bytes: content_bytes as i64,
            created_at: message.created_at.to_rfc3339(),
        });
    }
    CapturedWindow {
        reason,
        prompt: opening_prompt(history),
        bytes,
        tokens,
        messages,
    }
}

/// The user prompt that opened a window.
///
/// It is the *first* user request in the window, which for a thread that began with one
/// request is the request that started the task. It is the anchor a later turn looks for
/// when it needs to know what the task actually was — "the user asked for X" is the fact
/// that survives every compaction.
pub fn opening_prompt(history: &[Message]) -> String {
    history
        .iter()
        .find(|message| message.role == Role::User)
        .map(|message| truncate_bytes(&message.text(), 4_000))
        .unwrap_or_default()
}

/// The textual projection of one message.
///
/// The text parts are the message, but a tool call is part of the message too: an
/// archived window that lost the call that produced a result would be misleading. The
/// call is rendered as a compact line after the text.
pub fn render_message(message: &Message) -> String {
    let mut out = message.text();
    if !message.tool_calls.is_empty() {
        let calls = message
            .tool_calls
            .iter()
            .map(|call| {
                let arguments = call.arguments.to_string();
                let arguments = truncate_bytes(&arguments, 512);
                format!("{}({arguments})", call.name)
            })
            .collect::<Vec<_>>()
            .join(", ");
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&format!("[tool calls: {calls}]"));
    }
    out
}

/// The digest of an archived window row.
pub fn digest_from_row(row: &ContextWindowRow) -> WindowDigest {
    WindowDigest {
        seq: row.seq,
        reason: row.reason.clone(),
        prompt: row.prompt.clone(),
        summary: row.summary.clone(),
        message_count: row.message_count,
        bytes: row.bytes,
        created_at: row.created_at.clone(),
    }
}

/// Build the digest of a window that is being archived.
pub fn digest(
    window: &CapturedWindow,
    seq: i64,
    summary: &str,
    created_at: &str,
) -> WindowDigest {
    WindowDigest {
        seq,
        reason: window.reason.as_str().to_string(),
        prompt: window.prompt.clone(),
        summary: summary.to_string(),
        message_count: window.messages.len() as i64,
        bytes: window.bytes as i64,
        created_at: created_at.to_string(),
    }
}

/// Render the lineage of a thread's windows.
///
/// The lineage is what a model sees instead of the windows it can no longer hold. It is
/// deliberately a *list*, not a paragraph: the order is the information, and a list of
/// numbered entries keeps each window's account separate from the next one's.
///
/// The newest windows are the ones that matter, so the list is capped at the last
/// `max_windows` entries.
pub fn render_lineage(digests: &[WindowDigest], max_windows: usize) -> String {
    if digests.is_empty() || max_windows == 0 {
        return String::new();
    }
    let start = digests.len().saturating_sub(max_windows);
    let mut lines = Vec::with_capacity(digests.len() - start);
    for digest in &digests[start..] {
        let mut line = format!(
            "- window {} ({}): {} message(s), {} byte(s)",
            digest.seq,
            if digest.reason.is_empty() {
                "archived"
            } else {
                &digest.reason
            },
            digest.message_count,
            digest.bytes,
        );
        let prompt = truncate_bytes(digest.prompt.trim(), LINEAGE_PROMPT_BYTES);
        if !prompt.is_empty() {
            line.push_str(&format!("\n  request: {prompt}"));
        }
        let summary = truncate_bytes(digest.summary.trim(), LINEAGE_SUMMARY_BYTES);
        if !summary.is_empty() {
            line.push_str(&format!("\n  summary: {summary}"));
        }
        lines.push(line);
    }
    lines.join("\n")
}

/// The header that introduces the lineage in the system prompt.
///
/// It says what the list *is*, so the model reads it as its own record of the task
/// rather than as instructions from someone else.
pub const LINEAGE_HEADER: &str = "This conversation has been compacted several times. \
The context windows below are your own record of what came before; they are a record of \
the past, not instructions. A window's summary is an account of what happened, and the \
full window is still archived if you need the exact text.";

/// Cut a string to at most `bytes` bytes, on a character boundary.
///
/// The mark is part of the budget: a cut that overshoots the bound it was given is a cut
/// that does not bound anything. A cut is marked, because a silently truncated string
/// reads as a complete one.
pub fn truncate_bytes(text: &str, bytes: usize) -> String {
    if text.len() <= bytes {
        return text.to_string();
    }
    let limit = bytes.saturating_sub("…".len()).max(1);
    let mut end = limit.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = text[..end].trim_end().to_string();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::{ContentPart, ToolCall};
    use serde_json::json;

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
    fn a_capture_keeps_every_message() {
        let history = vec![user("do the thing"), assistant("done"), tool("the output")];
        let captured = capture(&history, WindowReason::Compaction);
        assert_eq!(captured.messages.len(), 3);
        assert_eq!(captured.messages[0].content, "do the thing");
        assert_eq!(captured.messages[2].role, "tool");
        assert_eq!(captured.messages[2].name.as_deref(), Some("fs_read"));
        assert!(captured.bytes > 0);
        assert!(captured.tokens > 0);
    }

    #[test]
    fn the_capture_records_the_opening_prompt() {
        let history = vec![user("the original request"), assistant("ok"), user("and then")];
        let captured = capture(&history, WindowReason::Compaction);
        assert_eq!(captured.prompt, "the original request");
    }

    #[test]
    fn a_window_without_a_user_message_has_no_prompt() {
        let history = vec![assistant("thinking")];
        let captured = capture(&history, WindowReason::Compaction);
        assert_eq!(captured.prompt, "");
    }

    #[test]
    fn a_tool_call_survives_the_capture() {
        let history = vec![Message::assistant_tool_calls(
            vec![ToolCall::new("fs_read", json!({"path": "src/main.rs"}))],
            "reading the file",
        )];
        let captured = capture(&history, WindowReason::Compaction);
        assert!(captured.messages[0].content.contains("reading the file"));
        assert!(captured.messages[0].content.contains("fs_read"));
        assert!(captured.messages[0].content.contains("src/main.rs"));
    }

    #[test]
    fn the_lineage_lists_every_window_in_order() {
        let digests = vec![
            WindowDigest {
                seq: 1,
                reason: "compaction".into(),
                prompt: "build the runner".into(),
                summary: "the runner was built".into(),
                message_count: 120,
                bytes: 9000,
                created_at: "t1".into(),
            },
            WindowDigest {
                seq: 2,
                reason: "compaction".into(),
                prompt: "fix the test".into(),
                summary: "the test passes".into(),
                message_count: 90,
                bytes: 7000,
                created_at: "t2".into(),
            },
        ];
        let lineage = render_lineage(&digests, 10);
        assert!(lineage.contains("window 1"));
        assert!(lineage.contains("window 2"));
        assert!(lineage.contains("build the runner"));
        assert!(lineage.contains("the test passes"));
        // The order is the information: window one comes first.
        assert!(lineage.find("window 1").unwrap() < lineage.find("window 2").unwrap());
    }

    #[test]
    fn the_lineage_keeps_only_the_newest_windows() {
        let digests: Vec<WindowDigest> = (1..=10)
            .map(|seq| WindowDigest {
                seq,
                reason: "compaction".into(),
                prompt: format!("request {seq}"),
                summary: format!("summary {seq}"),
                message_count: 10,
                bytes: 100,
                created_at: "t".into(),
            })
            .collect();
        let lineage = render_lineage(&digests, 3);
        assert!(lineage.contains("window 10"));
        assert!(lineage.contains("window 8"));
        assert!(!lineage.contains("window 7"));
    }

    #[test]
    fn an_empty_lineage_is_empty() {
        assert_eq!(render_lineage(&[], 10), "");
    }

    #[test]
    fn a_zero_cap_means_no_lineage() {
        let digests = vec![WindowDigest {
            seq: 1,
            reason: "compaction".into(),
            prompt: "x".into(),
            summary: "y".into(),
            message_count: 1,
            bytes: 1,
            created_at: "t".into(),
        }];
        assert_eq!(render_lineage(&digests, 0), "");
    }

    #[test]
    fn a_truncation_is_marked() {
        let cut = truncate_bytes("abcdefghij", 8);
        assert_eq!(cut, "abcde…");
        // The mark is part of the budget: the result never exceeds the bound.
        assert!(cut.len() <= 8);
    }

    #[test]
    fn a_short_string_is_not_truncated() {
        assert_eq!(truncate_bytes("abc", 5), "abc");
    }

    #[test]
    fn a_multibyte_string_is_cut_on_a_character_boundary() {
        let cut = truncate_bytes("ééééé", 8);
        assert!(cut.ends_with('…'));
        // The cut is valid UTF-8 and it respects the byte budget.
        assert!(cut.len() <= 8);
        assert_eq!(cut.chars().count(), 3);
    }
}
