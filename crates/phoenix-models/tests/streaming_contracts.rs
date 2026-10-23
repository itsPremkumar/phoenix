//! Offline HTTP contract tests: request shape, deltas, tool identities and final usage.

use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::{routing::post, Json, Router};
use futures_util::StreamExt;
use phoenix_config::WireApi;
use phoenix_core::{FinishReason, Message, ProviderKind, ToolCall};
use phoenix_models::{AdapterConfig, ChatProvider, ChatRequest, ProviderAdapter};
use serde_json::{json, Value};
use std::collections::HashMap;

async fn adapter(
    path: &str,
    response: String,
    wire: WireApi,
    kind: ProviderKind,
) -> (
    ProviderAdapter,
    tokio::sync::mpsc::Receiver<Value>,
    tokio::task::JoinHandle<()>,
) {
    let (tx, rx) = tokio::sync::mpsc::channel(4);
    let app = Router::new().route(
        path,
        post(move |Json(body): Json<Value>| {
            let tx = tx.clone();
            let response = response.clone();
            async move {
                let _ = tx.send(body).await;
                ([("content-type", "text/event-stream")], response).into_response()
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let adapter = ProviderAdapter::new(AdapterConfig::from_parts(
        "contract",
        kind,
        wire,
        base,
        phoenix_security::Secret::default(),
        10_000,
        0,
        HashMap::new(),
    ))
    .unwrap();
    (adapter, rx, server)
}

fn sse(value: Value) -> String {
    format!("data: {value}\n\n")
}

#[tokio::test]
async fn responses_stream_uses_input_and_preserves_function_results_and_usage() {
    let response = sse(json!({"type":"response.output_text.delta","delta":"hello"}))
        + &sse(
            json!({"type":"response.completed","response":{"status":"completed","output":[],"usage":{"input_tokens":19,"output_tokens":7,"input_tokens_details":{"cached_tokens":3}}}}),
        );
    let (adapter, mut requests, server) = adapter(
        "/v1/responses",
        response,
        WireApi::Responses,
        ProviderKind::OpenAiCompatible,
    )
    .await;
    let request = ChatRequest::new(
        "sol",
        vec![
            Message::user("hi"),
            Message::assistant_tool_calls(
                vec![ToolCall {
                    id: "call-1".into(),
                    name: "read".into(),
                    arguments: json!({"path":"file"}),
                }],
                "",
            ),
            Message::tool_result("call-1", "read", "data"),
        ],
    )
    .with_max_tokens(99);
    let chunks = adapter
        .stream(request)
        .await
        .unwrap()
        .collect::<Vec<_>>()
        .await;
    let body = requests.recv().await.unwrap();
    assert!(body.get("messages").is_none());
    assert_eq!(body["stream"], true);
    assert_eq!(body["max_output_tokens"], 99);
    assert_eq!(body["input"][1]["type"], "function_call");
    assert_eq!(body["input"][2]["type"], "function_call_output");
    assert_eq!(body["input"][2]["call_id"], "call-1");
    assert_eq!(chunks[0].as_ref().unwrap().delta_text, "hello");
    assert_eq!(
        chunks
            .last()
            .unwrap()
            .as_ref()
            .unwrap()
            .usage
            .unwrap()
            .input_tokens,
        19
    );
    assert_eq!(
        chunks.last().unwrap().as_ref().unwrap().finish_reason,
        Some(FinishReason::Stop)
    );
    server.abort();
}

#[tokio::test]
async fn responses_function_arguments_are_not_duplicated_by_done_events() {
    let response = sse(
        json!({"type":"response.output_item.added","output_index":0,"item":{"type":"function_call","call_id":"call","name":"read","arguments":""}}),
    ) + &sse(
        json!({"type":"response.function_call_arguments.delta","output_index":0,"delta":"{\"path\":"}),
    ) + &sse(
        json!({"type":"response.function_call_arguments.delta","output_index":0,"delta":"\"file\"}"}),
    ) + &sse(
        json!({"type":"response.output_item.done","output_index":0,"item":{"type":"function_call","call_id":"call","name":"read","arguments":"{\"path\":\"file\"}"}}),
    ) + &sse(
        json!({"type":"response.completed","response":{"status":"completed","usage":{"input_tokens":1,"output_tokens":1},"output":[{"type":"function_call","call_id":"call","name":"read","arguments":"{\"path\":\"file\"}"}]}}),
    );
    let (adapter, _, server) = adapter(
        "/v1/responses",
        response,
        WireApi::Responses,
        ProviderKind::OpenAiCompatible,
    )
    .await;
    let chunks = adapter
        .stream(ChatRequest::new("model", vec![]))
        .await
        .unwrap()
        .collect::<Vec<_>>()
        .await;
    let chunks = chunks
        .into_iter()
        .collect::<phoenix_core::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(
        chunks
            .iter()
            .filter_map(|chunk| chunk.tool_call_arguments_delta.as_deref())
            .collect::<String>(),
        "{\"path\":\"file\"}"
    );
    assert_eq!(
        chunks
            .iter()
            .filter_map(|chunk| chunk.tool_call_id.as_deref())
            .collect::<String>(),
        "call"
    );
    assert_eq!(
        chunks.last().unwrap().finish_reason,
        Some(FinishReason::ToolCalls)
    );
    server.abort();
}

#[tokio::test]
async fn responses_early_eof_is_an_error_not_an_empty_success() {
    let (adapter, _, server) = adapter(
        "/v1/responses",
        sse(json!({"type":"response.output_text.delta","delta":"partial"})),
        WireApi::Responses,
        ProviderKind::OpenAiCompatible,
    )
    .await;
    let chunks = adapter
        .stream(ChatRequest::new("model", vec![]))
        .await
        .unwrap()
        .collect::<Vec<_>>()
        .await;
    assert!(chunks.last().unwrap().is_err());
    server.abort();
}

#[tokio::test]
async fn chat_completions_keeps_two_tool_calls_in_one_delta() {
    let response = sse(json!({"choices":[{"delta":{"tool_calls":[
        {"index":0,"id":"first","function":{"name":"a","arguments":"{}"}},
        {"index":1,"id":"second","function":{"name":"b","arguments":"{}"}}
    ]},"finish_reason":"tool_calls"}]}))
        + "data: [DONE]\n\n";
    let (adapter, _, server) = adapter(
        "/v1/chat/completions",
        response,
        WireApi::ChatCompletions,
        ProviderKind::OpenAiCompatible,
    )
    .await;
    let chunks = adapter
        .stream(ChatRequest::new("model", vec![]))
        .await
        .unwrap()
        .collect::<Vec<_>>()
        .await;
    let ids = chunks
        .iter()
        .filter_map(|chunk| chunk.as_ref().ok()?.tool_call_id.as_deref())
        .collect::<Vec<_>>();
    assert_eq!(ids, ["first", "second"]);
    server.abort();
}

#[tokio::test]
async fn anthropic_stream_reports_input_and_final_output_usage() {
    let response="event: message_start\ndata: {\"message\":{\"usage\":{\"input_tokens\":30,\"output_tokens\":0}}}\n\nevent: message_delta\ndata: {\"usage\":{\"output_tokens\":9},\"delta\":{\"stop_reason\":\"end_turn\"}}\n\n".to_string();
    let (adapter, _, server) = adapter(
        "/v1/messages",
        response,
        WireApi::ChatCompletions,
        ProviderKind::Anthropic,
    )
    .await;
    let chunks = adapter
        .stream(ChatRequest::new("model", vec![Message::user("hi")]))
        .await
        .unwrap()
        .collect::<Vec<_>>()
        .await;
    let usage = chunks
        .iter()
        .filter_map(|chunk| chunk.as_ref().ok()?.usage)
        .last()
        .unwrap();
    assert_eq!((usage.input_tokens, usage.output_tokens), (30, 9));
    server.abort();
}

#[tokio::test]
async fn provider_http_quota_status_is_preserved_for_diagnostics() {
    let app = Router::new().route(
        "/v1/responses",
        post(|| async {
            (
                StatusCode::PAYMENT_REQUIRED,
                Json(json!({"error":{"message":"Budget pool quota has been exhausted"}})),
            )
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let adapter = ProviderAdapter::new(AdapterConfig::from_parts(
        "gateway",
        ProviderKind::OpenAiCompatible,
        WireApi::Responses,
        base,
        phoenix_security::Secret::default(),
        10_000,
        0,
        HashMap::new(),
    ))
    .unwrap();
    let error = match adapter.stream(ChatRequest::new("model", vec![])).await {
        Err(error) => error,
        Ok(_) => panic!("quota must fail"),
    };
    let diagnostic =
        phoenix_models::PublicDiagnostic::from_error(&error, &phoenix_security::Redactor::new());
    assert_eq!(diagnostic.code, "provider_pool_exhausted");
    assert_eq!(diagnostic.upstream_status, Some(402));
    server.abort();
}
