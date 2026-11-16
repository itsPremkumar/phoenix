use phoenix_core::{ContentPart, Message, Role};

pub const MICRO_PRUNED_PREFIX: &str = "[tool output omitted:";

pub const DEFAULT_KEEP_RECENT_TOOL_RESULTS: usize = 4;

pub const DEFAULT_MIN_TOOL_RESULT_BYTES: usize = 1_024;

#[derive(Debug, Clone, PartialEq)]
pub struct MicroCompactionPlan {
    pub messages: Vec<Message>,
    pub pruned: usize,
    pub saved_bytes: usize,
}

pub fn is_pruned(message: &Message) -> bool {
    message.role == Role::Tool && message.text().trim_start().starts_with(MICRO_PRUNED_PREFIX)
}

pub fn marker(message: &Message) -> String {
    let tool = message.name.as_deref().unwrap_or("tool");
    format!(
        "{MICRO_PRUNED_PREFIX} {tool}, {} bytes]",
        message.text().len()
    )
}

pub fn plan(
    history: &[Message],
    keep_recent: usize,
    min_bytes: usize,
) -> Option<MicroCompactionPlan> {
    let candidates: Vec<usize> = history
        .iter()
        .enumerate()
        .filter(|(_, message)| message.role == Role::Tool && !is_pruned(message))
        .map(|(index, _)| index)
        .collect();
    if candidates.len() <= keep_recent {
        return None;
    }
    let cutoff = candidates.len() - keep_recent;
    let mut messages = history.to_vec();
    let mut pruned = 0;
    let mut saved_bytes = 0;
    for &index in &candidates[..cutoff] {
        let message = &messages[index];
        let size = message.text().len();
        let replacement = marker(message);
        if size < min_bytes || size <= replacement.len() {
            continue;
        }
        saved_bytes += size - replacement.len();
        pruned += 1;
        messages[index] = Message {
            id: message.id,
            role: Role::Tool,
            parts: vec![ContentPart::text(replacement)],
            tool_calls: Vec::new(),
            tool_call_id: message.tool_call_id.clone(),
            name: message.name.clone(),
            created_at: message.created_at,
        };
    }
    (pruned > 0).then_some(MicroCompactionPlan {
        messages,
        pruned,
        saved_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::MessageId;

    fn tool(name: &str, text: &str) -> Message {
        Message {
            id: MessageId::new(),
            role: Role::Tool,
            parts: vec![ContentPart::text(text)],
            tool_calls: Vec::new(),
            tool_call_id: Some(format!("call-{name}")),
            name: Some(name.into()),
            created_at: chrono::Utc::now(),
        }
    }

    #[test]
    fn the_newest_tool_results_are_protected() {
        let history = vec![
            tool("fs_read", &"a".repeat(4_000)),
            tool("fs_grep", &"b".repeat(4_000)),
            tool("web_extract", &"c".repeat(4_000)),
        ];
        let plan = plan(&history, 2, 100).expect("the oldest result should be pruned");
        assert_eq!(plan.pruned, 1);
        assert!(is_pruned(&plan.messages[0]));
        assert_eq!(plan.messages[1].text(), "b".repeat(4_000));
        assert_eq!(plan.messages[2].text(), "c".repeat(4_000));
    }

    #[test]
    fn a_pruned_result_keeps_its_call_pairing() {
        let history = vec![
            tool("fs_read", &"x".repeat(4_000)),
            tool("fs_read", &"y".repeat(4_000)),
            tool("fs_read", &"z".repeat(4_000)),
        ];
        let plan = plan(&history, 1, 100).unwrap();
        assert_eq!(plan.pruned, 2);
        for index in 0..2 {
            assert_eq!(
                plan.messages[index].tool_call_id,
                history[index].tool_call_id
            );
            assert_eq!(plan.messages[index].name, history[index].name);
        }
    }

    #[test]
    fn a_small_result_is_kept() {
        let history = vec![
            tool("fs_read", "tiny"),
            tool("fs_read", &"y".repeat(4_000)),
            tool("fs_read", &"z".repeat(4_000)),
        ];
        assert!(plan(&history, 2, 1_024).is_none());
    }

    #[test]
    fn a_second_pass_is_a_no_op() {
        let history: Vec<Message> = (0..6)
            .map(|index| tool("fs_read", &format!("{index}{}", "x".repeat(4_000))))
            .collect();
        let first = plan(&history, 2, 100).unwrap();
        assert_eq!(first.pruned, 4);
        assert!(plan(&first.messages, 2, 100).is_none());
    }

    #[test]
    fn prose_is_never_touched() {
        let history = vec![
            Message::user("a question"),
            Message::assistant(&"x".repeat(10_000)),
            tool("fs_read", &"y".repeat(10_000)),
            tool("fs_read", &"z".repeat(10_000)),
        ];
        let plan = plan(&history, 1, 100).unwrap();
        assert_eq!(plan.messages[0].text(), "a question");
        assert_eq!(plan.messages[1].text(), "x".repeat(10_000));
        assert_eq!(plan.pruned, 1);
    }

    #[test]
    fn the_marker_names_the_tool_and_the_size() {
        let history = vec![
            tool("fs_grep", &"x".repeat(2_000)),
            tool("fs_read", &"y".repeat(2_000)),
        ];
        let plan = plan(&history, 1, 100).unwrap();
        let marker = plan.messages[0].text();
        assert!(marker.contains("fs_grep"));
        assert!(marker.contains("2000 bytes"));
    }

    #[test]
    fn saved_bytes_are_net_of_the_marker() {
        let history = vec![
            tool("fs_read", &"x".repeat(2_000)),
            tool("fs_read", &"y".repeat(2_000)),
        ];
        let plan = plan(&history, 1, 100).unwrap();
        assert_eq!(plan.saved_bytes, 2_000 - plan.messages[0].text().len());
    }

    #[test]
    fn a_history_without_tool_results_needs_no_plan() {
        let history = vec![Message::user("hello"), Message::assistant("hi")];
        assert!(plan(&history, 0, 0).is_none());
    }
}
