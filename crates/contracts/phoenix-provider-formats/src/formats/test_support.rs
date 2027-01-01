//! Shared format CONTRACT tests: every `response_to_message` implementation
//! must satisfy the same conversion behavior. Each format's test module passes
//! its own converter; the assertions live exactly once here (W5c).

use crate::conversation::message::{Message, MessageContentBlock};
use rmcp::model::{
    CallToolRequestParams, CallToolResult, ContentBlock, ErrorCode, ErrorData, Role, Tool,
};
use rmcp::object;
use serde_json::{json, Value};

pub(crate) fn calculator_and_weather_tools() -> Vec<Tool> {
    vec![
        Tool::new(
            "calculator",
            "Calculate mathematical expressions",
            object!({
                "type": "object",
                "properties": {
                    "expression": {
                        "type": "string",
                        "description": "The mathematical expression to evaluate"
                    }
                }
            }),
        ),
        Tool::new(
            "weather",
            "Get weather information",
            object!({
                "type": "object",
                "properties": {
                    "location": {
                        "type": "string",
                        "description": "The location to get weather for"
                    }
                }
            }),
        ),
    ]
}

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

pub(crate) fn assert_user_document_file_part(
    format: &dyn Fn(&[Message]) -> Vec<Value>,
) -> anyhow::Result<()> {
    let spec = format(&[Message::user().with_document(
        "cGRmLWJ5dGVz",
        "application/pdf",
        Some("q3-report.pdf".to_string()),
    )]);

    assert_eq!(spec.len(), 1);
    let first = spec
        .first()
        .ok_or_else(|| anyhow::anyhow!("expected one formatted message"))?;
    let part = first
        .get("content")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .ok_or_else(|| anyhow::anyhow!("expected content array with document part"))?;
    assert_eq!(
        *part,
        json!({
            "type": "file",
            "file": {
                "filename": "q3-report.pdf",
                "file_data": "data:application/pdf;base64,cGRmLWJ5dGVz",
            }
        })
    );
    Ok(())
}

pub(crate) fn assert_assistant_document_text_part(
    format: &dyn Fn(&[Message]) -> Vec<Value>,
) -> anyhow::Result<()> {
    let spec = format(&[Message::assistant().with_document(
        "cGRmLWJ5dGVz",
        "application/pdf",
        Some("q3-report.pdf".to_string()),
    )]);

    assert_eq!(spec.len(), 1);
    let first = spec
        .first()
        .ok_or_else(|| anyhow::anyhow!("expected one formatted message"))?;
    assert_eq!(first.get("role").and_then(Value::as_str), Some("assistant"));
    let text = first
        .get("content")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("expected string content"))?;
    assert!(text.contains("q3-report.pdf"), "{text}");
    assert!(text.contains("user messages"), "{text}");
    assert!(!text.contains("cGRmLWJ5dGVz"), "{text}");
    Ok(())
}

pub(crate) fn assert_format_messages_complex(
    format: &dyn Fn(&[Message]) -> Vec<Value>,
) -> anyhow::Result<()> {
    let mut messages = vec![
        Message::assistant().with_text("Hello!"),
        Message::user().with_text("How are you?"),
        Message::assistant().with_tool_request(
            "tool1",
            Ok(CallToolRequestParams::new("example").with_arguments(object!({"param1": "value1"}))),
        ),
    ];

    let tool_id = messages
        .get(2)
        .and_then(|msg| msg.content.first())
        .and_then(|block| match block {
            MessageContentBlock::ToolRequest(request) => Some(request.id.clone()),
            _ => None,
        })
        .ok_or_else(|| anyhow::anyhow!("should be tool request"))?;

    messages.push(Message::user().with_tool_response(
        tool_id,
        Ok(CallToolResult::success(vec![ContentBlock::text("Result")])),
    ));

    let spec = format(&messages);
    assert_eq!(spec.len(), 4);
    let msg0 = spec
        .first()
        .ok_or_else(|| anyhow::anyhow!("missing msg 0"))?;
    let msg1 = spec
        .get(1)
        .ok_or_else(|| anyhow::anyhow!("missing msg 1"))?;
    let msg2 = spec
        .get(2)
        .ok_or_else(|| anyhow::anyhow!("missing msg 2"))?;
    let msg3 = spec
        .get(3)
        .ok_or_else(|| anyhow::anyhow!("missing msg 3"))?;
    assert_eq!(msg0.get("role"), Some(&json!("assistant")));
    assert_eq!(msg0.get("content"), Some(&json!("Hello!")));
    assert_eq!(msg1.get("role"), Some(&json!("user")));
    assert_eq!(msg1.get("content"), Some(&json!("How are you?")));
    assert_eq!(msg2.get("role"), Some(&json!("assistant")));
    assert!(msg2.get("tool_calls").is_some_and(Value::is_array));
    assert_eq!(msg3.get("role"), Some(&json!("tool")));
    assert_eq!(msg3.get("content"), Some(&json!("Result")));
    let call_id = msg2
        .get("tool_calls")
        .and_then(Value::as_array)
        .and_then(|calls| calls.first())
        .and_then(|call| call.get("id"));
    assert_eq!(msg3.get("tool_call_id"), call_id);
    Ok(())
}

pub(crate) fn assert_format_messages_multiple_content(
    format: &dyn Fn(&[Message]) -> Vec<Value>,
) -> anyhow::Result<()> {
    let mut messages = vec![Message::assistant().with_tool_request(
        "tool1",
        Ok(CallToolRequestParams::new("example").with_arguments(object!({"param1": "value1"}))),
    )];

    let tool_id = messages
        .first()
        .and_then(|msg| msg.content.first())
        .and_then(|block| match block {
            MessageContentBlock::ToolRequest(request) => Some(request.id.clone()),
            _ => None,
        })
        .ok_or_else(|| anyhow::anyhow!("should be tool request"))?;

    messages.push(Message::user().with_tool_response(
        tool_id,
        Ok(CallToolResult::success(vec![ContentBlock::text("Result")])),
    ));

    let spec = format(&messages);
    assert_eq!(spec.len(), 2);
    let msg0 = spec
        .first()
        .ok_or_else(|| anyhow::anyhow!("missing msg 0"))?;
    let msg1 = spec
        .get(1)
        .ok_or_else(|| anyhow::anyhow!("missing msg 1"))?;
    assert_eq!(msg0.get("role"), Some(&json!("assistant")));
    assert!(msg0.get("tool_calls").is_some_and(Value::is_array));
    assert_eq!(msg1.get("role"), Some(&json!("tool")));
    assert_eq!(msg1.get("content"), Some(&json!("Result")));
    let call_id = msg0
        .get("tool_calls")
        .and_then(Value::as_array)
        .and_then(|calls| calls.first())
        .and_then(|call| call.get("id"));
    assert_eq!(msg1.get("tool_call_id"), call_id);
    Ok(())
}

pub(crate) fn assert_format_tools_duplicate(
    format_tools: &dyn Fn(&[Tool]) -> anyhow::Result<Vec<Value>>,
) -> anyhow::Result<()> {
    let make_tool = || {
        Tool::new(
            "test_tool",
            "Test tool",
            object!({
                "type": "object",
                "properties": {
                    "input": {
                        "type": "string",
                        "description": "Test parameter"
                    }
                },
                "required": ["input"]
            }),
        )
    };

    let result = format_tools(&[make_tool(), make_tool()]);
    let err = match result {
        Err(err) => err,
        Ok(_) => anyhow::bail!("expected duplicate tool name error"),
    };
    assert!(err.to_string().contains("Duplicate tool name"));
    Ok(())
}

pub(crate) fn write_temp_test_png() -> anyhow::Result<(tempfile::TempDir, String)> {
    let temp_dir = tempfile::tempdir()?;
    let png_path = temp_dir.path().join("test.png");
    let png_data = [
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D,
    ];
    std::fs::write(&png_path, png_data)?;
    let png_path_str = png_path
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("non-utf8 temp png path"))?
        .to_string();
    Ok((temp_dir, png_path_str))
}

pub(crate) fn assert_user_image_path_formatted(
    spec: &[Value],
    png_path_str: &str,
) -> anyhow::Result<()> {
    assert_eq!(spec.len(), 1);
    let msg = spec
        .first()
        .ok_or_else(|| anyhow::anyhow!("expected formatted message"))?;
    assert_eq!(msg.get("role"), Some(&json!("user")));
    let content = msg
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow::anyhow!("expected content array"))?;
    assert_eq!(content.len(), 2);
    let text_part = content
        .first()
        .ok_or_else(|| anyhow::anyhow!("expected text part"))?;
    let image_part = content
        .get(1)
        .ok_or_else(|| anyhow::anyhow!("expected image part"))?;
    assert_eq!(text_part.get("type"), Some(&json!("text")));
    let text = text_part
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("expected text string"))?;
    assert!(text.contains(png_path_str));
    assert_eq!(image_part.get("type"), Some(&json!("image_url")));
    let url = image_part
        .get("image_url")
        .and_then(|img| img.get("url"))
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("expected image_url.url string"))?;
    assert!(url.starts_with("data:image/png;base64,"));
    Ok(())
}

pub(crate) fn assert_user_image_path_passthrough(
    spec: &[Value],
    png_path_str: &str,
) -> anyhow::Result<()> {
    assert_eq!(spec.len(), 1);
    let msg = spec
        .first()
        .ok_or_else(|| anyhow::anyhow!("expected formatted message"))?;
    assert_eq!(msg.get("role"), Some(&json!("user")));
    let content = msg
        .get("content")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("expected string content"))?;
    assert!(content.contains(png_path_str));
    assert!(!content.contains("image_url"));
    assert!(!content.contains("data:image"));
    Ok(())
}

pub(crate) fn assert_image_block_vision_gating(
    format: &dyn Fn(&[Message], bool) -> Vec<Value>,
) -> anyhow::Result<()> {
    let message = Message::user().with_image("aW1hZ2VkYXRh", "image/png");

    let spec = format(std::slice::from_ref(&message), false);
    assert_eq!(spec.len(), 1);
    let content = spec
        .first()
        .and_then(|msg| msg.get("content"))
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("expected string content when vision is disabled"))?;
    assert_eq!(content, "[image omitted: model does not support vision]");
    assert!(!content.contains("image_url"));
    assert!(!content.contains("data:image"));

    let spec = format(&[message], true);
    let content = spec
        .first()
        .and_then(|msg| msg.get("content"))
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow::anyhow!("expected content array when vision is enabled"))?;
    let image_part = content
        .first()
        .ok_or_else(|| anyhow::anyhow!("expected image part"))?;
    assert_eq!(image_part.get("type"), Some(&json!("image_url")));
    let url = image_part
        .get("image_url")
        .and_then(|img| img.get("url"))
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("expected image_url.url string"))?;
    assert!(url.starts_with("data:image/png;base64,"));
    Ok(())
}

pub(crate) fn assert_tool_response_image_vision_gating(
    format: &dyn Fn(&[Message], bool) -> Vec<Value>,
) -> anyhow::Result<()> {
    let tool_response = Message::user().with_tool_response(
        "tool1",
        Ok(CallToolResult::success(vec![ContentBlock::image(
            "aW1hZ2VkYXRh",
            "image/png",
        )])),
    );

    let serialized_no_vision =
        serde_json::to_value(format(std::slice::from_ref(&tool_response), false))?.to_string();
    assert!(!serialized_no_vision.contains("image_url"));
    assert!(serialized_no_vision.contains(
        "This tool result included an image that was omitted as the model does not support vision."
    ));

    let serialized_vision = serde_json::to_value(format(&[tool_response], true))?.to_string();
    assert!(serialized_vision.contains("image_url"));
    assert!(serialized_vision
        .contains("This tool result included an image that is uploaded in the next message."));
    Ok(())
}

pub(crate) fn assert_response_to_message_non_object_arguments(
    response_to_message: &dyn Fn(&Value) -> anyhow::Result<Message>,
) -> anyhow::Result<String> {
    let mut response: Value = serde_json::from_str(OPENAI_TOOL_USE_RESPONSE)?;
    if let Some(args) = response.pointer_mut("/choices/0/message/tool_calls/0/function/arguments") {
        *args = json!("[1, 2, 3]");
    }

    let message = response_to_message(&response)?;
    let Some(MessageContentBlock::ToolRequest(request)) = message.content.first() else {
        anyhow::bail!("Expected ToolRequest content");
    };
    match &request.tool_call {
        Err(ErrorData {
            code: ErrorCode::INVALID_PARAMS,
            message: msg,
            data: None,
        }) => {
            assert!(msg.contains("must be a JSON object"));
            assert!(
                msg.contains("example_fn"),
                "error must name the original tool so the model can retry it: {msg}"
            );
            Ok(msg.to_string())
        }
        _ => anyhow::bail!("Expected InvalidParameters error for non-object args"),
    }
}

pub(crate) fn assert_format_messages_tool_request_none_args(
    format: &dyn Fn(&[Message]) -> Vec<Value>,
) -> anyhow::Result<()> {
    let message = Message::assistant()
        .with_tool_request("tool1", Ok(CallToolRequestParams::new("test_tool")));

    let spec = format(&[message]);
    assert_eq!(spec.len(), 1);
    let msg = spec
        .first()
        .ok_or_else(|| anyhow::anyhow!("expected message"))?;
    assert_eq!(msg.get("role"), Some(&json!("assistant")));
    let tool_call = msg
        .get("tool_calls")
        .and_then(Value::as_array)
        .and_then(|calls| calls.first())
        .ok_or_else(|| anyhow::anyhow!("expected tool_call"))?;
    assert_eq!(tool_call.get("id"), Some(&json!("tool1")));
    assert_eq!(tool_call.get("type"), Some(&json!("function")));
    assert_eq!(
        tool_call.get("function").and_then(|f| f.get("name")),
        Some(&json!("test_tool"))
    );
    assert_eq!(
        tool_call.get("function").and_then(|f| f.get("arguments")),
        Some(&json!("{}"))
    );
    Ok(())
}

pub(crate) fn assert_format_messages_tool_request_some_args(
    format: &dyn Fn(&[Message]) -> Vec<Value>,
) -> anyhow::Result<()> {
    let message = Message::assistant().with_tool_request(
        "tool1",
        Ok(CallToolRequestParams::new("test_tool")
            .with_arguments(object!({"param": "value", "number": 42}))),
    );

    let spec = format(&[message]);
    assert_eq!(spec.len(), 1);
    let msg = spec
        .first()
        .ok_or_else(|| anyhow::anyhow!("expected message"))?;
    assert_eq!(msg.get("role"), Some(&json!("assistant")));
    let tool_call = msg
        .get("tool_calls")
        .and_then(Value::as_array)
        .and_then(|calls| calls.first())
        .ok_or_else(|| anyhow::anyhow!("expected tool_call"))?;
    assert_eq!(tool_call.get("id"), Some(&json!("tool1")));
    assert_eq!(tool_call.get("type"), Some(&json!("function")));
    assert_eq!(
        tool_call.get("function").and_then(|f| f.get("name")),
        Some(&json!("test_tool"))
    );
    let args_str = tool_call
        .get("function")
        .and_then(|f| f.get("arguments"))
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("expected arguments string"))?;
    let parsed_args: Value = serde_json::from_str(args_str)?;
    assert_eq!(parsed_args.get("param"), Some(&json!("value")));
    assert_eq!(parsed_args.get("number"), Some(&json!(42)));
    Ok(())
}

pub(crate) fn assert_post_parse_error_history_is_wellformed(
    format: &dyn Fn(&[Message]) -> Vec<Value>,
) {
    let err = ErrorData::new(
        ErrorCode::INVALID_PARAMS,
        "Tool arguments for id call_bad must be a JSON object".to_string(),
        None,
    );
    let request_msg = Message::assistant().with_tool_request("call_bad", Err(err.clone()));
    let mut final_resp = Message::user();
    final_resp.add_tool_response_with_metadata("call_bad", Err(err), None);
    let messages = vec![
        Message::user().with_text("do the thing"),
        request_msg,
        final_resp,
    ];

    let spec = format(&messages);
    let mut open = std::collections::HashSet::new();
    for msg in &spec {
        match msg.get("role").and_then(Value::as_str) {
            Some("assistant") => {
                for tc in msg
                    .get("tool_calls")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    if let Some(id) = tc.get("id").and_then(Value::as_str) {
                        open.insert(id.to_string());
                    }
                }
            }
            Some("tool") => {
                let id = msg
                    .get("tool_call_id")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                assert!(open.contains(id), "orphan role:tool message for id {id:?}");
            }
            _ => {}
        }
    }
}

pub(crate) fn assert_response_to_message_text_default(
    response_to_message: &dyn Fn(&Value) -> anyhow::Result<Message>,
) -> anyhow::Result<()> {
    let response = json!({
        "choices": [{
            "role": "assistant",
            "message": {
                "content": "Hello from John Cena!"
            }
        }],
        "usage": {
            "input_tokens": 10,
            "output_tokens": 25,
            "total_tokens": 35
        }
    });
    assert_response_to_message_text(&response, response_to_message)
}

pub(crate) fn assert_response_to_message_invalid_func_name(
    invalid_name: &str,
    response_to_message: &dyn Fn(&Value) -> anyhow::Result<Message>,
) -> anyhow::Result<()> {
    let mut response: Value = serde_json::from_str(OPENAI_TOOL_USE_RESPONSE)?;
    if let Some(name) = response.pointer_mut("/choices/0/message/tool_calls/0/function/name") {
        *name = json!(invalid_name);
    }

    let message = response_to_message(&response)?;
    let Some(MessageContentBlock::ToolRequest(request)) = message.content.first() else {
        anyhow::bail!("Expected ToolRequest content");
    };
    match &request.tool_call {
        Err(ErrorData {
            code: ErrorCode::INVALID_REQUEST,
            message: msg,
            data: None,
        }) => {
            assert!(msg.starts_with("The provided function name"));
            Ok(())
        }
        _ => anyhow::bail!("Expected INVALID_REQUEST error for function name {invalid_name:?}"),
    }
}
