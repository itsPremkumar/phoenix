// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-core\src\message.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn text_joins_text_parts_only() {
        let mut msg = Message::user("hello");
        msg.parts.push(ContentPart::Image {
            media_type: "image/png".into(),
            url: Some("https://example.com/a.png".into()),
            data_base64: None,
        });
        msg.parts.push(ContentPart::text("world"));
        assert_eq!(msg.text(), "hello\nworld");
        assert!(msg.has_images());
    }

    #[test]
    fn tool_call_ids_are_unique_and_prefixed() {
        let a = ToolCall::new("fs_read", serde_json::json!({}));
        let b = ToolCall::new("fs_read", serde_json::json!({}));
        assert_ne!(a.id, b.id);
        assert!(a.id.starts_with("call_"));
    }

    #[test]
    fn token_estimate_scales_with_content() {
        let small = Message::user("hi").estimated_tokens();
        let large = Message::user("x".repeat(4_000)).estimated_tokens();
        assert!(large > small);
        assert!(large >= 1_000);
    }

    #[test]
    fn message_round_trips_through_json() {
        let msg = Message::assistant_tool_calls(
            vec![ToolCall::new(
                "shell_exec",
                serde_json::json!({"argv": ["echo", "hi"]}),
            )],
            "",
        );
        let json = serde_json::to_string(&msg).unwrap();
        let back: Message = serde_json::from_str(&json).unwrap();
        assert_eq!(msg, back);
    }
