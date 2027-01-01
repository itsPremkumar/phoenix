use std::net::SocketAddr;

use serde_json::{json, Map};

use crate::event_stream::AssistantMessageEventExt;
use crate::providers::anthropic::{stream_anthropic, AnthropicOptions};
use crate::providers::stream_test_support::{request_head_from_capture, serve_sse_capturing_head};
use crate::test_support::wire_header_values;
use crate::types::{
    AssistantContent, AssistantMessageEvent, Context, Model, StopReason, StreamOptions,
    ThinkingContent, ToolCall,
};

fn anthropic_snapshot_sse() -> String {
    [
        r#"event: message_start
data: {"type":"message_start","message":{"id":"msg_1","usage":{"input_tokens":1,"output_tokens":2}}}"#,
        r#"event: content_block_start
data: {"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}"#,
        r#"event: content_block_delta
data: {"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"think"}}"#,
        r#"event: content_block_delta
data: {"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig"}}"#,
        r#"event: content_block_stop
data: {"type":"content_block_stop","index":0}"#,
        r#"event: content_block_start
data: {"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"t1","name":"lookup","input":{}}}"#,
        r#"event: content_block_delta
data: {"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"a\":1}"}}"#,
        r#"event: content_block_stop
data: {"type":"content_block_stop","index":1}"#,
        r#"event: message_delta
data: {"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":5}}"#,
        r#"event: message_stop
data: {"type":"message_stop"}"#,
    ]
    .join("\n\n")
        + "\n\n"
}

fn anthropic_test_model(addr: SocketAddr) -> anyhow::Result<Model> {
    serde_json::from_value(json!({
        "id": "claude-test", "name": "Claude Test", "api": "anthropic-messages",
        "provider": "anthropic", "baseUrl": format!("http://{addr}"), "reasoning": false,
        "input": ["text"],
        "cost": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0},
        "contextWindow": 128_000, "maxTokens": 8192
    }))
    .map_err(Into::into)
}

fn anthropic_test_options(
    headers: Option<std::collections::HashMap<String, String>>,
) -> AnthropicOptions {
    AnthropicOptions::from_base(StreamOptions {
        api_key: Some("sk-ant-api-test".into()),
        headers,
        ..Default::default()
    })
}

async fn collect_anthropic_events(
    model: &Model,
    options: &AnthropicOptions,
) -> Vec<AssistantMessageEvent> {
    let mut reader = stream_anthropic(
        model,
        &Context {
            system_prompt: None,
            messages: vec![],
            tools: None,
        },
        Some(options),
    );
    let mut events = Vec::new();
    while let Some(event) = reader.next_event().await {
        events.push(event);
    }
    events
}

fn expected_snapshot_events() -> Vec<(&'static str, Vec<AssistantContent>)> {
    let thinking_base = ThinkingContent {
        thinking: String::new(),
        thinking_signature: Some(String::new()),
        redacted: None,
        rest: Map::default(),
    };
    let thinking_delta = AssistantContent::Thinking(ThinkingContent {
        thinking: "think".into(),
        ..thinking_base.clone()
    });
    let thinking_signed = AssistantContent::Thinking(ThinkingContent {
        thinking: "think".into(),
        thinking_signature: Some("sig".into()),
        ..thinking_base.clone()
    });
    let tool_call_base = ToolCall {
        id: "t1".into(),
        name: "lookup".into(),
        arguments: Map::default(),
        thought_signature: None,
        rest: Map::default(),
    };
    let mut arguments = Map::new();
    arguments.insert("a".into(), json!(1));
    let tool_call_args = AssistantContent::ToolCall(ToolCall {
        arguments,
        ..tool_call_base.clone()
    });

    vec![
        ("start", vec![]),
        (
            "thinking_start",
            vec![AssistantContent::Thinking(thinking_base)],
        ),
        ("thinking_delta", vec![thinking_delta]),
        ("thinking_end", vec![thinking_signed.clone()]),
        (
            "toolcall_start",
            vec![
                thinking_signed.clone(),
                AssistantContent::ToolCall(tool_call_base),
            ],
        ),
        (
            "toolcall_delta",
            vec![thinking_signed.clone(), tool_call_args.clone()],
        ),
        (
            "toolcall_end",
            vec![thinking_signed.clone(), tool_call_args.clone()],
        ),
        ("done", vec![thinking_signed, tool_call_args]),
    ]
}

#[tokio::test]
async fn stream_events_snapshot_current_content() -> anyhow::Result<()> {
    let (addr, head_rx, server) = serve_sse_capturing_head(anthropic_snapshot_sse(), false).await?;
    let model = anthropic_test_model(addr)?;
    let options = anthropic_test_options(None);
    let events = collect_anthropic_events(&model, &options).await;
    let _captured_head = head_rx.await?;
    server.await??;

    let actual = events
        .iter()
        .map(|event| (event.event_type(), event.partial().content.clone()))
        .collect::<Vec<_>>();
    assert_eq!(actual, expected_snapshot_events());
    let last_event = events
        .last()
        .ok_or_else(|| anyhow::anyhow!("Anthropic stream did not produce events"))?;
    assert_eq!(last_event.partial().stop_reason, StopReason::ToolUse);
    Ok(())
}

async fn stream_capture_head(
    options_headers: Option<std::collections::HashMap<String, String>>,
) -> anyhow::Result<String> {
    let (addr, head_rx, server) = serve_sse_capturing_head(anthropic_snapshot_sse(), false).await?;
    let model = anthropic_test_model(addr)?;
    let options = anthropic_test_options(options_headers);
    let _events = collect_anthropic_events(&model, &options).await;
    let captured = head_rx.await?;
    server.await??;
    Ok(request_head_from_capture(captured))
}

#[tokio::test]
async fn wire_carries_one_content_type_application_json() -> anyhow::Result<()> {
    let head = stream_capture_head(None).await?;
    assert_eq!(
        wire_header_values(&head, "content-type"),
        vec!["application/json"],
        "the wire head: {head}"
    );
    Ok(())
}

#[tokio::test]
async fn wire_caller_content_type_override_wins() -> anyhow::Result<()> {
    let headers = std::collections::HashMap::from([(
        "Content-Type".to_string(),
        "application/vnd.anthropic+json".to_string(),
    )]);
    let head = stream_capture_head(Some(headers)).await?;
    assert_eq!(
        wire_header_values(&head, "content-type"),
        vec!["application/vnd.anthropic+json"],
        "the wire head: {head}"
    );
    Ok(())
}
