// extracted from crates\phoenix-cli\src\exec.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn stdin_context_appends_block_and_preserves_trailing_newline() {
        let combined = prompt_with_stdin_context("explain this", "let x = 1;");
        assert_eq!(combined, "explain this\n\n<stdin>\nlet x = 1;\n</stdin>");
        let combined = prompt_with_stdin_context("explain this", "let x = 1;\n");
        assert_eq!(combined, "explain this\n\n<stdin>\nlet x = 1;\n</stdin>");
    }

    #[test]
    fn thread_titles_are_bounded_single_lines() {
        assert_eq!(thread_title("fix the build"), "fix the build");
        assert_eq!(thread_title("first line\nsecond line"), "first line");
        assert_eq!(thread_title("   "), "exec session");
        let long = "x".repeat(200);
        assert_eq!(thread_title(&long).chars().count(), 80);
        assert_eq!(fork_title(Some("fix the build")), "fix the build (fork)");
        assert_eq!(fork_title(None), "exec session (fork)");
        assert!(fork_title(Some(&long)).chars().count() <= 80);
    }

    #[test]
    fn prompt_bytes_follow_codex_bom_handling() {
        assert_eq!(decode_prompt_bytes(b"hello").unwrap(), "hello");
        // UTF-16LE BOM + "hi"
        let utf16le = [0xFF, 0xFE, b'h', 0x00, b'i', 0x00];
        assert_eq!(decode_prompt_bytes(&utf16le).unwrap(), "hi");
        // UTF-16BE BOM + "hi"
        let utf16be = [0xFE, 0xFF, 0x00, b'h', 0x00, b'i'];
        assert_eq!(decode_prompt_bytes(&utf16be).unwrap(), "hi");
        assert!(decode_prompt_bytes(&[0xFF, 0xFE, 0x00, 0x00, 0x00]).is_err());
        assert!(decode_prompt_bytes(&[0xFF, 0xFE, b'h']).is_err());
        assert!(decode_prompt_bytes(&[0xC3, 0x28]).is_err());
    }

    #[test]
    fn exec_events_serialize_with_codex_field_names() {
        let started = serde_json::to_string(&ExecEvent::ThreadStarted {
            thread_id: "th_1".into(),
        })
        .unwrap();
        assert_eq!(started, r#"{"type":"thread.started","thread_id":"th_1"}"#);

        let turn = serde_json::to_string(&ExecEvent::TurnStarted {}).unwrap();
        assert_eq!(turn, r#"{"type":"turn.started"}"#);

        let item = serde_json::to_string(&ExecEvent::ItemCompleted {
            item: agent_message_item("msg_1", "done"),
        })
        .unwrap();
        assert_eq!(
            item,
            r#"{"type":"item.completed","item":{"id":"msg_1","type":"agent_message","text":"done"}}"#
        );

        let completed = serde_json::to_string(&ExecEvent::TurnCompleted {
            usage: ExecUsage::from(UsageTotals {
                requests: 1,
                failures: 0,
                input_tokens: 10,
                output_tokens: 4,
                cached_input_tokens: 2,
                reasoning_output_tokens: 3,
                cost_micros: 0,
                cost_unknown: false,
            }),
        })
        .unwrap();
        assert_eq!(
            completed,
            r#"{"type":"turn.completed","usage":{"input_tokens":10,"cached_input_tokens":2,"cache_write_input_tokens":0,"output_tokens":4,"reasoning_output_tokens":3}}"#
        );

        let failed = serde_json::to_string(&ExecEvent::TurnFailed {
            error: ExecErrorBody {
                message: "boom".into(),
            },
        })
        .unwrap();
        assert_eq!(
            failed,
            r#"{"type":"turn.failed","error":{"message":"boom"}}"#
        );
