// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent\src\compaction.rs
// original inline module name: tests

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
