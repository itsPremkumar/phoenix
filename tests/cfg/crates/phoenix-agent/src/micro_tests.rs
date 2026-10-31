// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent\src\micro.rs
// original inline module name: tests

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
