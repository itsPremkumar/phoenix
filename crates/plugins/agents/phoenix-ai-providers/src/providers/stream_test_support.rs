//! Shared local HTTP fixtures for provider wire-header tests.

use std::net::SocketAddr;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::oneshot;

pub(super) async fn serve_sse_capturing_head(
    body: String,
    include_connection_close: bool,
) -> anyhow::Result<(
    SocketAddr,
    oneshot::Receiver<String>,
    tokio::task::JoinHandle<anyhow::Result<()>>,
)> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let (head_tx, head_rx) = oneshot::channel::<String>();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await?;
        let mut captured = String::new();
        let mut buffer = [0u8; 4096];
        loop {
            let read = socket.read(&mut buffer).await?;
            if read == 0 {
                break;
            }
            let read_buffer = buffer
                .get(..read)
                .ok_or_else(|| anyhow::anyhow!("socket read length exceeded the buffer"))?;
            captured.push_str(&String::from_utf8_lossy(read_buffer));
            if captured.contains("\r\n\r\n") {
                break;
            }
        }
        head_tx.send(captured).map_err(|captured| {
            anyhow::anyhow!(
                "request-head receiver closed before capture ({} bytes)",
                captured.len()
            )
        })?;
        let connection_header = if include_connection_close {
            "Connection: close\r\n"
        } else {
            ""
        };
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\n{connection_header}\r\n{body}",
            body.len()
        );
        socket.write_all(response.as_bytes()).await?;
        Ok(())
    });
    Ok((addr, head_rx, server))
}

pub(super) fn request_head_from_capture(captured: String) -> String {
    captured
        .split("\r\n\r\n")
        .next()
        .unwrap_or(&captured)
        .to_string()
}
