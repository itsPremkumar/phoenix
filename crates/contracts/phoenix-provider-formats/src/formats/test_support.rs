//! Shared format CONTRACT tests: every `response_to_message` implementation
//! must satisfy the same conversion behavior. Each format's test module passes
//! its own converter; the assertions live exactly once here (W5c).

use crate::conversation::message::{Message, MessageContentBlock};
use rmcp::model::Role;
use serde_json::{Value, json};

pub(crate) fn assert_response_to_message_text(
    response: &Value,
    response_to_message: &dyn Fn(&Value) -> anyhow::Result<Message>,
) -> anyhow::Result<()> {
    let message = response_to_message(response)?;
    assert_eq!(message.content.len(), 1);
    if let MessageContentBlock::Text(text) = &message.content[0] {
        assert_eq!(text.text, "Hello from John Cena!");
    } else {
        panic!("Expected Text content");
    }
    assert!(matches!(message.role, Role::Assistant));
    Ok(())
}

pub(crate) fn assert_response_to_message_valid_toolrequest(
    response: &Value,
    response_to_message: &dyn Fn(&Value) -> anyhow::Result<Message>,
) -> anyhow::Result<()> {
    let message = response_to_message(response)?;
    assert_eq!(message.content.len(), 1);
    if let MessageContentBlock::ToolRequest(request) = &message.content[0] {
        let tool_call = request.tool_call.as_ref().unwrap();
        assert_eq!(tool_call.name, "example_fn");
        assert_eq!(
            tool_call.arguments,
            Some(json!({"param": "value"}).as_object().unwrap().clone())
        );
    } else {
        panic!("Expected ToolRequest content");
    }
    Ok(())
}
