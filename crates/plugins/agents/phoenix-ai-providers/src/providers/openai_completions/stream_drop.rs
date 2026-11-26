use super::*;
use crate::event_stream::AssistantMessageEventExt;
use serde_json::Value;
use std::net::SocketAddr;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

async fn serve_sse(body: String) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = vec![0u8; 8192];
        let _ = socket.read(&mut request).await.unwrap();
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        socket.write_all(response.as_bytes()).await.unwrap();
    });
    addr
}

async fn stream_events(body: String) -> (Vec<&'static str>, AssistantMessageEvent) {
    let addr = serve_sse(body).await;
    let model: Model = serde_json::from_value(json!({
        "id": "glm-test", "name": "GLM test", "api": "openai-completions",
        "provider": "phoenix-inference", "baseUrl": format!("http://{addr}"),
        "reasoning": true, "input": ["text"],
        "cost": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0},
        "contextWindow": 131_072, "maxTokens": 8192,
    }))
    .expect("test model");
    let options = OpenAICompletionsOptions::from_base(crate::types::StreamOptions {
        api_key: Some("test".into()),
        ..Default::default()
    });
    let mut reader = stream_openai_completions(
        &model,
        &Context {
            system_prompt: None,
            messages: vec![],
            tools: None,
        },
        Some(&options),
    );
    let mut event_types = Vec::new();
    loop {
        let Some(event) = reader.next_event().await else {
            panic!("stream ended without a terminal event");
        };
        if event.is_terminal() {
            return (event_types, event);
        }
        event_types.push(event.event_type());
    }
}

fn failure_kind(message: &AssistantMessage) -> Option<String> {
    message
        .diagnostics
        .as_ref()?
        .iter()
        .find(|diagnostic| diagnostic.type_ == "provider_stream_failure")
        .and_then(|diagnostic| diagnostic.details.as_ref())
        .and_then(|details| details.get("kind"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn thinking_text(message: &AssistantMessage) -> Option<String> {
    match message.content.first() {
        Some(AssistantContent::Thinking(ThinkingContent { thinking, .. })) => {
            Some(thinking.clone())
        }
        _ => None,
    }
}

const THINKING_DELTA: &str = "data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"model\":\"glm-test\",\"choices\":[{\"index\":0,\"delta\":{\"reasoning_content\":\"Let me work through this step by step. First I\"},\"finish_reason\":null}]}\n\n";

const TEXT_DELTA: &str = "data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"model\":\"glm-test\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"Here is the first half of\"},\"finish_reason\":null}]}\n\n";

const FINISH: &str = "data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"model\":\"glm-test\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n";

const DONE: &str = "data: [DONE]\n\n";

#[tokio::test]
async fn a_stream_dropped_mid_thinking_classifies_as_stream_drop() {
    let (event_types, terminal) = stream_events(THINKING_DELTA.to_string()).await;
    let AssistantMessageEvent::Error { error, .. } = terminal else {
        panic!("a dropped stream must terminate with an error event");
    };
    assert_eq!(
        error.stop_reason,
        StopReason::Error,
        "events: {event_types:?}"
    );
    let error_message = error.error_message.as_deref().unwrap_or_default();
    assert!(error_message.contains("stream_drop"), "{error_message}");
    assert!(error_message.contains("thinking block"), "{error_message}");
    assert_eq!(failure_kind(&error).as_deref(), Some("stream_drop"));
    assert_eq!(
        thinking_text(&error).as_deref(),
        Some("Let me work through this step by step. First I"),
        "the partial thinking block rides the failure"
    );
}

#[tokio::test]
async fn a_stream_dropped_mid_text_classifies_as_stream_drop() {
    let (_, terminal) = stream_events(TEXT_DELTA.to_string()).await;
    let AssistantMessageEvent::Error { error, .. } = terminal else {
        panic!("a dropped stream must terminate with an error event");
    };
    assert_eq!(error.stop_reason, StopReason::Error);
    assert!(error
        .error_message
        .as_deref()
        .unwrap_or_default()
        .contains("text block"));
    assert_eq!(failure_kind(&error).as_deref(), Some("stream_drop"));
}

#[tokio::test]
async fn an_empty_body_is_a_stream_drop_not_an_empty_turn() {
    let (_, terminal) = stream_events(String::new()).await;
    let AssistantMessageEvent::Error { error, .. } = terminal else {
        panic!("an empty body must terminate with an error event");
    };
    assert_eq!(error.stop_reason, StopReason::Error);
    assert!(error
        .error_message
        .as_deref()
        .unwrap_or_default()
        .contains("before any response content"));
    assert_eq!(failure_kind(&error).as_deref(), Some("stream_drop"));
}

#[tokio::test]
async fn a_healthy_stream_completes_without_a_drop() {
    let body = format!("{THINKING_DELTA}{FINISH}{DONE}");
    let (event_types, terminal) = stream_events(body).await;
    let AssistantMessageEvent::Done { message, .. } = terminal else {
        panic!("a healthy stream must complete: {event_types:?}");
    };
    assert_eq!(message.stop_reason, StopReason::Stop);
    assert_eq!(message.error_message, None);
    assert!(message.diagnostics.is_none());
    assert_eq!(
        thinking_text(&message).as_deref(),
        Some("Let me work through this step by step. First I")
    );
}

#[tokio::test]
async fn a_finish_reason_without_done_marker_completes() {
    let body = format!("{TEXT_DELTA}{FINISH}");
    let (_, terminal) = stream_events(body).await;
    let AssistantMessageEvent::Done { message, .. } = terminal else {
        panic!("a finish_reason alone must complete the stream");
    };
    assert_eq!(message.stop_reason, StopReason::Stop);
    assert_eq!(message.error_message, None);
}

#[tokio::test]
async fn a_done_marker_without_finish_reason_completes() {
    let body = format!("{TEXT_DELTA}{DONE}");
    let (_, terminal) = stream_events(body).await;
    let AssistantMessageEvent::Done { message, .. } = terminal else {
        panic!("a [DONE] alone must complete the stream");
    };
    assert_eq!(message.stop_reason, StopReason::Stop);
    assert_eq!(message.error_message, None);
}

async fn serve_sse_hold_open(body: String) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let mut socket = socket;
        let mut request = vec![0u8; 8192];
        let _ = socket.read(&mut request).await.unwrap();
        let response = format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n{body}");
        socket.write_all(response.as_bytes()).await.unwrap();
        socket.flush().await.unwrap();
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
    });
    addr
}

const TOOLCALL_DELTA: &str = r#"data: {"id":"c1","object":"chat.completion.chunk","model":"glm-test","choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"ipython","arguments":"{\"code\": \"print(17*23)\"}"}}]},"finish_reason":null}]}

"#;

const TOOLCALLS_FINISH: &str = "data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"model\":\"glm-test\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n";

#[tokio::test]
async fn the_done_marker_ends_a_stream_whose_body_stays_open() {
    let body = format!("{TEXT_DELTA}{TOOLCALL_DELTA}{TOOLCALLS_FINISH}{DONE}");
    let addr = serve_sse_hold_open(body).await;
    let model: Model = serde_json::from_value(json!({
        "id": "glm-test", "name": "GLM test", "api": "openai-completions",
        "provider": "phoenix-inference", "baseUrl": format!("http://{addr}"),
        "reasoning": true, "input": ["text"],
        "cost": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0},
        "contextWindow": 131_072, "maxTokens": 8192,
    }))
    .expect("test model");
    let options = OpenAICompletionsOptions::from_base(crate::types::StreamOptions {
        api_key: Some("test".into()),
        ..Default::default()
    });
    let mut reader = stream_openai_completions(
        &model,
        &Context {
            system_prompt: None,
            messages: vec![],
            tools: None,
        },
        Some(&options),
    );
    let terminal = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let event = reader
                .next_event()
                .await
                .expect("stream events while the body is held open");
            if event.is_terminal() {
                return event;
            }
        }
    })
    .await
    .expect("the [DONE] marker ends the stream; body EOF never arrives");
    let AssistantMessageEvent::Done { message, .. } = terminal else {
        panic!("a marker-terminated stream must complete, not error");
    };
    assert_eq!(message.stop_reason, StopReason::ToolUse);
    assert_eq!(message.error_message, None);
    assert!(message
        .content
        .iter()
        .any(|block| matches!(block, AssistantContent::ToolCall(call) if call.name == "ipython")));
}
