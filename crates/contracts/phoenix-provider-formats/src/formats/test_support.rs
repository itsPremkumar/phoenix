//! Shared format CONTRACT tests: every `response_to_message` implementation
//! must satisfy the same conversion behavior. Each format's test module passes
//! its own converter; the assertions live exactly once here (W5c).

use crate::conversation::message::{Message, MessageContentBlock};
use rmcp::model::{ErrorCode, ErrorData, Role};
use rmcp::object;
use serde_json::{json, Value};

/// Tool-use response shared by the format contract tests.
pub(crate) const OPENAI_TOOL_USE_RESPONSE: &str = r#"{
        "choices": [{
            "role": "assistant",
            "message": {
                "tool_calls": [{
                    "id": "1",
                    "function": {
                        "name": "example_fn",
                        "arguments": "{\"param\": \"value\"}"
                    }
                }]
            }
        }],
        "usage": {
            "input_tokens": 10,
            "output_tokens": 25,
            "total_tokens": 35
        }
    }"#;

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

pub(crate) fn assert_response_to_message_json_decode_error(
    response_to_message: &dyn Fn(&Value) -> anyhow::Result<Message>,
) -> anyhow::Result<()> {
    let mut response: Value = serde_json::from_str(OPENAI_TOOL_USE_RESPONSE)?;
    response["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"] =
        json!("invalid json {");

    let message = response_to_message(&response)?;

    if let MessageContentBlock::ToolRequest(request) = &message.content[0] {
        match &request.tool_call {
            Err(ErrorData {
                code: ErrorCode::INVALID_PARAMS,
                message: msg,
                data: None,
            }) => {
                assert!(msg.contains("tool arguments") || msg.contains("truncated"));
            }
            _ => panic!("Expected InvalidParameters error"),
        }
    } else {
        panic!("Expected ToolRequest content");
    }

    Ok(())
}

pub(crate) fn assert_response_to_message_empty_argument(
    response_to_message: &dyn Fn(&Value) -> anyhow::Result<Message>,
) -> anyhow::Result<()> {
    let mut response: Value = serde_json::from_str(OPENAI_TOOL_USE_RESPONSE)?;
    response["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"] =
        serde_json::Value::String("".to_string());

    let message = response_to_message(&response)?;

    if let MessageContentBlock::ToolRequest(request) = &message.content[0] {
        let tool_call = request.tool_call.as_ref().unwrap();
        assert_eq!(tool_call.name, "example_fn");
        assert_eq!(tool_call.arguments, Some(object!({})));
    } else {
        panic!("Expected ToolRequest content");
    }

    Ok(())
}
