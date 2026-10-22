//! The newline-delimited JSON-RPC transport.
//!
//! ACP over stdio is one JSON-RPC message per line. The transport therefore reads lines,
//! hands them to the server, and writes whatever the server produces back out — responses,
//! notifications and server-initiated requests all share the same stream.
//!
//! The reader and the writer are separate tasks so a long-running prompt can keep
//! streaming updates while the client is still sending messages.

use std::sync::Arc;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

use crate::rpc::Outbound;
use crate::server::AcpServer;

/// The maximum size of one incoming message, in bytes.
pub const MAX_MESSAGE_BYTES: usize = 8 * 1024 * 1024;

/// Read messages from `input` and write results to `output` until the input ends.
pub async fn serve<B, R, W>(server: Arc<AcpServer<B>>, input: R, output: W)
where
    B: crate::server::AcpBackend,
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
    W: tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let (tx, mut rx) = mpsc::unbounded_channel::<Outbound>();
    // The server writes into a fresh channel; the writer task owns the other end. The
    // state — the backend, the pending permission round-trips — is shared.
    let inner = server.with_outbound(tx.clone());
    // The channel is never closed by dropping a sender, because the caller still holds
    // one, so the writer is stopped with an explicit signal.
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let writer = tokio::spawn(async move {
        let mut output = output;
        let mut shutdown_rx = shutdown_rx;
        loop {
            tokio::select! {
                // `biased` makes the message branch win when both are ready, so a response
                // written just before the shutdown is never dropped.
                biased;
                message = rx.recv() => {
                    let Some(message) = message else {
                        break;
                    };
                    let mut line = match serde_json::to_string(&message) {
                        Ok(line) => line,
                        Err(error) => {
                            tracing::warn!(%error, "an outbound message could not be serialized");
                            continue;
                        }
                    };
                    line.push('\n');
                    if output.write_all(line.as_bytes()).await.is_err() {
                        break;
                    }
                    let _ = output.flush().await;
                }
                _ = &mut shutdown_rx => {
                    // Drain whatever is still queued before the writer stops.
                    while let Ok(message) = rx.try_recv() {
                        let mut line = match serde_json::to_string(&message) {
                            Ok(line) => line,
                            Err(error) => {
                                tracing::warn!(%error, "an outbound message could not be serialized");
                                continue;
                            }
                        };
                        line.push('\n');
                        if output.write_all(line.as_bytes()).await.is_err() {
                            break;
                        }
                    }
                    let _ = output.flush().await;
                    break;
                }
            }
        }
    });

    let mut lines = BufReader::new(input).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line.len() > MAX_MESSAGE_BYTES {
            tracing::warn!(
                bytes = line.len(),
                "an incoming message exceeded the size limit and was dropped"
            );
            continue;
        }
        crate::server::handle_line(&inner, line).await;
    }
    // Stopping the writer releases the output half.
    drop(inner);
    let _ = shutdown_tx.send(());
    let _ = writer.await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::AcpError;
    use crate::protocol::{
        ContentBlock, ReadTextFileRequest, SessionListResponse, SessionRequest, SessionResponse,
        StopReason, Usage,
    };
    use crate::server::{AcpBackend, AcpEvent, AcpEventStream};
    use async_trait::async_trait;
    use futures_util::stream;
    use std::pin::Pin;

    struct Echo;

    #[async_trait]
    impl AcpBackend for Echo {
        async fn create_session(
            &self,
            _request: &SessionRequest,
        ) -> Result<SessionResponse, AcpError> {
            Ok(SessionResponse {
                session_id: "s1".into(),
                modes: None,
                config_options: None,
            })
        }

        async fn load_session(
            &self,
            session_id: &str,
            _request: &SessionRequest,
        ) -> Result<SessionResponse, AcpError> {
            Ok(SessionResponse {
                session_id: session_id.to_string(),
                modes: None,
                config_options: None,
            })
        }

        async fn list_sessions(&self) -> Result<SessionListResponse, AcpError> {
            Ok(SessionListResponse {
                sessions: Vec::new(),
                next_cursor: None,
            })
        }

        async fn delete_session(&self, _session_id: &str) -> Result<(), AcpError> {
            Ok(())
        }

        async fn fork_session(&self, _session_id: &str) -> Result<String, AcpError> {
            Ok("s2".into())
        }

        async fn close_session(&self, _session_id: &str) -> Result<(), AcpError> {
            Ok(())
        }

        async fn prompt(
            &self,
            _session_id: &str,
            _blocks: Vec<ContentBlock>,
        ) -> Result<AcpEventStream, AcpError> {
            let events = vec![AcpEvent::Completed {
                stop_reason: StopReason::EndTurn,
                usage: Some(Usage::default()),
            }];
            Ok(Box::pin(stream::iter(events)))
        }

        async fn cancel(&self, _session_id: &str) -> Result<(), AcpError> {
            Ok(())
        }

        async fn read_text_file(&self, _request: &ReadTextFileRequest) -> Result<String, AcpError> {
            Ok("x".into())
        }

        async fn write_text_file(&self, _path: &str, _content: &str) -> Result<(), AcpError> {
            Ok(())
        }
    }

    /// A writer that collects everything into a shared buffer, for the tests.
    #[derive(Clone, Default)]
    struct SharedBuffer(Arc<std::sync::Mutex<Vec<u8>>>);

    impl SharedBuffer {
        fn contents(&self) -> String {
            String::from_utf8(self.0.lock().expect("the lock is not poisoned").clone())
                .expect("utf8")
        }
    }

    impl tokio::io::AsyncWrite for SharedBuffer {
        fn poll_write(
            self: Pin<&mut Self>,
            _context: &mut std::task::Context<'_>,
            buf: &[u8],
        ) -> std::task::Poll<std::io::Result<usize>> {
            self.0
                .lock()
                .expect("the lock is not poisoned")
                .extend_from_slice(buf);
            std::task::Poll::Ready(Ok(buf.len()))
        }

        fn poll_flush(
            self: Pin<&mut Self>,
            _context: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }

        fn poll_shutdown(
            self: Pin<&mut Self>,
            _context: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
    }

    #[tokio::test]
    async fn a_round_trip_produces_a_response_line() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let server = Arc::new(AcpServer::new(Arc::new(Echo), tx));
        let input = tokio::io::BufReader::new(
            &b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n"[..],
        );
        let output = SharedBuffer::default();
        serve(server, input, output.clone()).await;
        let text = output.contents();
        let line = text.lines().next().expect("a line");
        let value: serde_json::Value = serde_json::from_str(line).expect("json");
        assert_eq!(value["id"], 1);
        assert_eq!(value["result"]["protocolVersion"], 1);
        // The channel is closed once the input ends.
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn a_blank_line_is_ignored() {
        let (tx, _rx) = mpsc::unbounded_channel();
        let server = Arc::new(AcpServer::new(Arc::new(Echo), tx));
        let input = tokio::io::BufReader::new(&b"\n\n"[..]);
        let output = SharedBuffer::default();
        serve(server, input, output.clone()).await;
        assert!(output.contents().is_empty());
    }
}
