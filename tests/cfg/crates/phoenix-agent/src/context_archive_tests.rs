// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent\src\context_archive.rs
// original inline module name: tests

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
        let history = vec![
            user("the original request"),
            assistant("ok"),
            user("and then"),
        ];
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
                original_message_count: 120,
                truncated: false,
                bytes: 9000,
                created_at: "t1".into(),
            },
            WindowDigest {
                seq: 2,
                reason: "compaction".into(),
                prompt: "fix the test".into(),
                summary: "the test passes".into(),
                message_count: 90,
                original_message_count: 90,
                truncated: false,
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
                original_message_count: 10,
                truncated: false,
                bytes: 100,
                created_at: "t".into(),
            })
            .collect();
        let lineage = render_lineage(&digests, 3);
        assert!(lineage.contains("window 10"));
        assert!(lineage.contains("window 8"));
        assert!(!lineage.contains("window 7"));
