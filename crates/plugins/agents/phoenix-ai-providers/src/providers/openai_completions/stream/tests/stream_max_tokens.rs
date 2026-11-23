use super::*;
use std::sync::{Arc, Mutex};

fn glm_model(max_tokens: u64, explicit: bool) -> Value {
    json!({
        "id": "glm-5.2", "name": "GLM 5.2", "api": "openai-completions",
        "provider": "glm-h200", "reasoning": true, "input": ["text"],
        "cost": { "input": 0.0, "output": 0.0, "cacheRead": 0.0, "cacheWrite": 0.0 },
        "contextWindow": 393_216, "maxTokens": max_tokens,
        "compat": {
            "supportsDeveloperRole": false, "supportsReasoningEffort": false,
            "maxTokensField": "max_tokens", "thinkingFormat": "qwen-chat-template"
        },
        "maxTokensExplicit": explicit,
    })
}

async fn serve_sse_capturing(body: String) -> (SocketAddr, Arc<Mutex<Vec<u8>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let captured: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&captured);
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        let mut chunk = [0u8; 4096];
        let mut head_end = None;
        let mut content_length = 0usize;
        loop {
            let read = socket.read(&mut chunk).await.unwrap();
            if read == 0 {
                break;
            }
            request.extend_from_slice(&chunk[..read]);
            if head_end.is_none() {
                if let Some(pos) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                    head_end = Some(pos + 4);
                    let head = String::from_utf8_lossy(&request[..pos]).to_lowercase();
                    content_length = head
                        .lines()
                        .find_map(|line| {
                            line.strip_prefix("content-length:")
                                .and_then(|value| value.trim().parse().ok())
                        })
                        .unwrap_or(0);
                }
            }
            if let Some(end) = head_end {
                if request.len() >= end + content_length {
                    break;
                }
            }
        }
        *sink.lock().unwrap() = request;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        socket.write_all(response.as_bytes()).await.unwrap();
    });
    (addr, captured)
}

fn sse_body(chunks: &[Value]) -> String {
    use std::fmt::Write as _;
    let mut body = String::new();
    for chunk in chunks {
        let _ = write!(body, "data: {chunk}\n\n");
    }
    let _ = write!(body, "data: [DONE]\n\n");
    body
}

fn request_body_json(request: &[u8]) -> Value {
    let text = String::from_utf8_lossy(request);
    let (_, body) = text
        .split_once("\r\n\r\n")
        .expect("the captured request carries its head");
    serde_json::from_str(body).expect("the captured request body is JSON")
}

async fn wire_body_for(model: Value) -> Value {
    let body = sse_body(&[json!({
        "id": "m", "object": "chat.completion.chunk", "model": model["id"],
        "choices": [{ "index": 0, "delta": {}, "finish_reason": "stop" }],
        "usage": { "prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2 }
    })]);
    let (addr, captured) = serve_sse_capturing(body).await;
    let mut model = model;
    model["baseUrl"] = json!(format!("http://{addr}"));
    let model: Model = serde_json::from_value(model).unwrap();
    let simple = crate::types::SimpleStreamOptions {
        base: crate::types::StreamOptions {
            api_key: Some("test".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut reader = crate::providers::openai_completions::stream_simple_openai_completions(
        &model,
        &Context {
            system_prompt: None,
            messages: vec![],
            tools: None,
        },
        Some(&simple),
    );
    loop {
        match reader.next_event().await.unwrap() {
            AssistantMessageEvent::Done { .. } => break,
            AssistantMessageEvent::Error { error, .. } => {
                panic!("stream failed: {:?}", error.error_message)
            }
            _ => {}
        }
    }
    let request = captured.lock().unwrap().clone();
    request_body_json(&request)
}

#[tokio::test]
async fn an_explicitly_configured_max_tokens_reaches_the_wire_unchanged() {
    let body = wire_body_for(glm_model(131_072, true)).await;
    assert_eq!(body["max_tokens"], json!(131_072));
}

#[tokio::test]
async fn a_catalog_model_stays_capped_at_the_default_output_ceiling() {
    let body = wire_body_for(glm_model(131_072, false)).await;
    assert_eq!(body["max_tokens"], json!(32_000));
}

#[tokio::test]
async fn a_model_without_max_tokens_sends_no_output_budget() {
    let body = wire_body_for(glm_model(0, false)).await;
    assert!(body.get("max_tokens").is_none());
    assert!(body.get("max_completion_tokens").is_none());
}
