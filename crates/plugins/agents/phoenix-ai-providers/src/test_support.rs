//! Test-only helpers shared across provider test modules.

use std::net::SocketAddr;

use serde_json::{Map, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::types::{Message, UserMessage, UserMessageContent};

/// Serve one SSE response over a loopback listener and return its address.
pub(crate) async fn serve_sse(body: String) -> SocketAddr {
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

/// Build an SSE body from JSON chunks followed by the `[DONE]` marker.
pub(crate) fn sse_body(chunks: &[Value]) -> String {
    use std::fmt::Write as _;
    let mut body = String::new();
    for chunk in chunks {
        let _ = write!(body, "data: {chunk}\n\n");
    }
    let _ = write!(body, "data: [DONE]\n\n");
    body
}

/// All values of one HTTP header in a raw request head.
pub(crate) fn wire_header_values(head: &str, name: &str) -> Vec<String> {
    head.lines()
        .skip(1)
        .filter_map(|line| line.split_once(':'))
        .filter(|(key, _)| key.trim().eq_ignore_ascii_case(name))
        .map(|(_, value)| value.trim().to_string())
        .collect()
}

/// Assert response items carry no empty `id`/`call_id`.
pub(crate) fn assert_no_empty_ids(items: &[Value]) {
    for item in items {
        for key in ["id", "call_id"] {
            if let Some(Value::String(id)) = item.get(key) {
                assert!(!id.is_empty(), "empty {key} in item: {item}");
            }
        }
    }
}

/// A plain user text message.
pub(crate) fn user_message(text: &str) -> Message {
    Message::User(UserMessage {
        content: UserMessageContent::Text(text.to_string()),
        timestamp: 0,
        rest: Map::default(),
    })
}
