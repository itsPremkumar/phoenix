use super::{stream_simple_mistral, API_MISTRAL_CONVERSATIONS};
use crate::types::{
    AssistantContent, AssistantMessage, Context, Model, SimpleStreamOptions, StopReason,
    StreamOptions,
};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

async fn stream_tool_call_deltas(
    deltas: Vec<Value>,
    finish_reason: &'static str,
) -> anyhow::Result<AssistantMessage> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await?;
        let mut request = Vec::new();
        let mut chunk = [0u8; 4096];
        let (body_start, content_length) = loop {
            let read = socket.read(&mut chunk).await?;
            if read == 0 {
                anyhow::bail!("request ended before its headers");
            }
            let bytes_read = chunk
                .get(..read)
                .ok_or_else(|| anyhow::anyhow!("socket read length exceeded the buffer"))?;
            request.extend_from_slice(bytes_read);
            if let Some(pos) = request.windows(4).position(|window| window == b"\r\n\r\n") {
                let headers = request
                    .get(..pos)
                    .ok_or_else(|| anyhow::anyhow!("header boundary exceeded the request"))?;
                let mut content_length = None;
                for line in String::from_utf8_lossy(headers).lines() {
                    if let Some((name, value)) = line.split_once(':') {
                        if name.eq_ignore_ascii_case("content-length") {
                            content_length = Some(value.trim().parse::<usize>()?);
                            break;
                        }
                    }
                }
                let content_length =
                    content_length.ok_or_else(|| anyhow::anyhow!("POST has no content length"))?;
                break (pos + 4, content_length);
            }
        };
        let body_end = body_start
            .checked_add(content_length)
            .ok_or_else(|| anyhow::anyhow!("request body length overflowed"))?;
        while request.len() < body_end {
            let read = socket.read(&mut chunk).await?;
            if read == 0 {
                anyhow::bail!("request ended before its body");
            }
            let bytes_read = chunk
                .get(..read)
                .ok_or_else(|| anyhow::anyhow!("socket read length exceeded the buffer"))?;
            request.extend_from_slice(bytes_read);
        }
        let mut response_body = String::new();
        for delta in deltas {
            let event = json!({"id": "response1", "choices": [{"index": 0, "delta": {"tool_calls": [delta]}}]});
            response_body.push_str("data: ");
            response_body.push_str(&event.to_string());
            response_body.push_str("\n\n");
        }
        let finish =
            json!({"choices": [{"index": 0, "delta": {}, "finish_reason": finish_reason}]});
        response_body.push_str("data: ");
        response_body.push_str(&finish.to_string());
        response_body.push_str("\n\ndata: [DONE]\n\n");
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response_body}",
            response_body.len(),
        );
        socket.write_all(response.as_bytes()).await?;
        Ok::<(), anyhow::Error>(())
    });
    let model: Model = serde_json::from_value(json!({
        "id": "zai-glm-5-3", "name": "GLM",
        "api": API_MISTRAL_CONVERSATIONS, "provider": "mistral",
        "baseUrl": format!("http://{addr}"), "reasoning": false,
        "input": ["text"],
        "cost": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0},
        "contextWindow": 128_000, "maxTokens": 128,
    }))?;
    let options = SimpleStreamOptions {
        base: StreamOptions {
            api_key: Some("test".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    let context = Context {
        system_prompt: None,
        messages: vec![],
        tools: None,
    };
    let result = stream_simple_mistral(&model, &context, Some(&options))
        .result()
        .await;
    server.await??;
    Ok(result)
}

fn tool_calls_as_json(message: &AssistantMessage) -> anyhow::Result<Vec<Value>> {
    message
        .content
        .iter()
        .map(|content| {
            let AssistantContent::ToolCall(call) = content else {
                anyhow::bail!("expected only tool calls, got {content:?}");
            };
            Ok(json!({"id": call.id, "name": call.name, "arguments": call.arguments}))
        })
        .collect()
}

#[tokio::test]
async fn streamed_tool_calls_keep_index_identity_and_complete_arguments() -> anyhow::Result<()> {
    let cases = [
        (
            vec![
                json!({"index": 0, "id": "python123", "function": {"name": "ipython", "arguments": "{\"code\":\""}}),
                json!({"index": 0, "function": {"arguments": "print(1)"}}),
                json!({"index": 0, "function": {"arguments": "\\nprint(2)\"}"}}),
            ],
            json!([{"id": "python123", "name": "ipython", "arguments": {"code": "print(1)\nprint(2)"}}]),
        ),
        (
            vec![
                json!({"index": 0, "id": "python123", "function": {"name": "ipython"}}),
                json!({"index": 1, "id": "other1234", "function": {"name": "edit", "arguments": "{\"path\":"}}),
                json!({"index": 0, "function": {"arguments": "{\"code\":\"print(1)\"}"}}),
                json!({"index": 1, "function": {"arguments": "\"file.txt\"}"}}),
            ],
            json!([
                {"id": "python123", "name": "ipython", "arguments": {"code": "print(1)"}},
                {"id": "other1234", "name": "edit", "arguments": {"path": "file.txt"}},
            ]),
        ),
        (
            vec![
                json!({"index": 0, "function": {"arguments": "{\"code\":"}}),
                json!({"index": 0, "id": "python123", "function": {"name": "ipython"}}),
                json!({"index": 0, "function": {"arguments": "\"print(1)\"}"}}),
            ],
            json!([{"id": "python123", "name": "ipython", "arguments": {"code": "print(1)"}}]),
        ),
        (
            vec![
                json!({"index": 0, "id": "python123", "function": {"name": "ipython", "arguments": "{\"code\":\"print(1)\"}"}}),
                json!({"index": 1, "function": {"arguments": "{\"code\":\"print(2)\"}"}}),
            ],
            json!([{"id": "python123", "name": "ipython", "arguments": {"code": "print(1)"}}]),
        ),
    ];
    for (deltas, expected) in cases {
        let result = stream_tool_call_deltas(deltas, "tool_calls").await?;
        assert_eq!(
            result.stop_reason,
            StopReason::ToolUse,
            "{:?}",
            result.error_message
        );
        assert_eq!(json!(tool_calls_as_json(&result)?), expected);
    }
    Ok(())
}

#[tokio::test]
async fn an_error_stop_keeps_the_named_call_arguments_beside_a_dropped_nameless_call(
) -> anyhow::Result<()> {
    let large = "x".repeat(16 * 1024);
    let deltas = vec![
        json!({"index": 0, "function": {"arguments": format!("{{\"code\":\"{large}")}}),
        json!({"index": 0, "function": {"arguments": "y\"}"}}),
        json!({"index": 1, "id": "python123", "function": {"name": "ipython", "arguments": "{\"code\":\"print(1)\"}"}}),
    ];
    let result = stream_tool_call_deltas(deltas, "error").await?;
    assert_eq!(result.stop_reason, StopReason::Error);
    assert_eq!(
        json!(tool_calls_as_json(&result)?),
        json!([{"id": "python123", "name": "ipython", "arguments": {"code": "print(1)"}}])
    );
    Ok(())
}
