use std::sync::Arc;

use futures_util::StreamExt;
use tokio::io::AsyncWriteExt;
use tokio::sync::{mpsc, Semaphore};
use tokio::task::JoinSet;
use tokio_util::codec::{Decoder, FramedRead, LinesCodec, LinesCodecError};

use crate::error::AcpError;
use crate::protocol::method;
use crate::rpc::{Incoming, Outbound};
use crate::server::{AcpServer, TRANSPORT_OUTBOUND_QUEUE_CAPACITY};

pub const MAX_MESSAGE_BYTES: usize = 8 * 1024 * 1024;

fn outbound_channel() -> (mpsc::Sender<Outbound>, mpsc::Receiver<Outbound>) {
    mpsc::channel(TRANSPORT_OUTBOUND_QUEUE_CAPACITY)
}

#[derive(Debug, PartialEq, Eq)]
enum InputFrame {
    Line(String),
    Oversized,
}

struct BoundedLinesCodec {
    lines: LinesCodec,
}

impl BoundedLinesCodec {
    fn new(max_length: usize) -> Self {
        Self {
            lines: LinesCodec::new_with_max_length(max_length),
        }
    }

    fn frame(
        result: Result<Option<String>, LinesCodecError>,
    ) -> Result<Option<InputFrame>, std::io::Error> {
        match result {
            Ok(Some(line)) => Ok(Some(InputFrame::Line(line))),
            Ok(None) => Ok(None),
            Err(LinesCodecError::MaxLineLengthExceeded) => Ok(Some(InputFrame::Oversized)),
            Err(LinesCodecError::Io(error)) => Err(error),
        }
    }
}

impl Decoder for BoundedLinesCodec {
    type Item = InputFrame;
    type Error = std::io::Error;

    fn decode(
        &mut self,
        source: &mut tokio_util::bytes::BytesMut,
    ) -> Result<Option<Self::Item>, Self::Error> {
        Self::frame(self.lines.decode(source))
    }

    fn decode_eof(
        &mut self,
        source: &mut tokio_util::bytes::BytesMut,
    ) -> Result<Option<Self::Item>, Self::Error> {
        Self::frame(self.lines.decode_eof(source))
    }
}

pub async fn serve<B, R, W>(server: Arc<AcpServer<B>>, input: R, output: W)
where
    B: crate::server::AcpBackend,
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
    W: tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    if let Err(error) = serve_with_prompt_limit(server, input, output, 1).await {
        tracing::error!(%error, "ACP serving could not start");
    }
}

/// Serve ACP over a byte stream with a caller-configured bound on active prompts.
///
/// The limit should come from the host's typed concurrency configuration so the
/// transport and managed agent admission use the same resource budget.
pub async fn serve_with_prompt_limit<B, R, W>(
    server: Arc<AcpServer<B>>,
    input: R,
    output: W,
    max_concurrent_prompts: usize,
) -> Result<(), AcpError>
where
    B: crate::server::AcpBackend,
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
    W: tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    if max_concurrent_prompts == 0 {
        return Err(AcpError::invalid_params(
            "the ACP prompt concurrency limit must be greater than zero",
        ));
    }

    let (tx, mut rx) = outbound_channel();
    let inner = Arc::new(server.with_bounded_outbound(tx.clone()));
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let mut writer = tokio::spawn(async move {
        let mut output = output;
        let mut shutdown_rx = shutdown_rx;
        loop {
            tokio::select! {
                biased;
                message = rx.recv() => {
                    let Some(message) = message else {
                        break;
                    };
                    let mut line = serde_json::to_string(&message)
                        .map_err(std::io::Error::other)?;
                    line.push('\n');
                    output.write_all(line.as_bytes()).await?;
                    output.flush().await?;
                }
                _ = &mut shutdown_rx => {
                    while let Ok(message) = rx.try_recv() {
                        let mut line = serde_json::to_string(&message)
                            .map_err(std::io::Error::other)?;
                        line.push('\n');
                        output.write_all(line.as_bytes()).await?;
                    }
                    output.flush().await?;
                    break;
                }
            }
        }
        Ok::<(), std::io::Error>(())
    });

    let prompt_slots = Arc::new(Semaphore::new(max_concurrent_prompts));
    let mut prompt_tasks = JoinSet::new();
    let mut lines = FramedRead::new(input, BoundedLinesCodec::new(MAX_MESSAGE_BYTES));
    let mut writer_finished = false;
    let mut writer_failure = None;
    loop {
        tokio::select! {
            biased;
            result = &mut writer => {
                writer_finished = true;
                writer_failure = Some(match result {
                    Ok(Ok(())) => AcpError::internal(
                        "the ACP output task stopped before transport shutdown",
                    ),
                    Ok(Err(error)) => {
                        AcpError::internal(format!("the ACP output stream failed: {error}"))
                    }
                    Err(error) => {
                        AcpError::internal(format!("the ACP output task failed: {error}"))
                    }
                });
                break;
            }
            task_result = prompt_tasks.join_next(), if !prompt_tasks.is_empty() => {
                if let Some(Err(error)) = task_result {
                    tracing::error!(%error, "an ACP prompt task failed");
                }
            }
            frame = lines.next() => {
                let line = match frame {
                    Some(Ok(InputFrame::Line(line))) => line,
                    Some(Ok(InputFrame::Oversized)) => {
                        tracing::warn!(
                            max_bytes = MAX_MESSAGE_BYTES,
                            "an ACP input frame exceeded the size limit and was discarded"
                        );
                        continue;
                    }
                    Some(Err(error)) => {
                        tracing::warn!(%error, "ACP input framing failed");
                        break;
                    }
                    None => break,
                };
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                handle_incoming_frame(&inner, &prompt_slots, &mut prompt_tasks, line).await;
            }
        }
    }

    prompt_tasks.shutdown().await;
    drop(inner);
    drop(tx);
    if shutdown_tx.send(()).is_err() {
        tracing::debug!("ACP output task stopped before shutdown was signalled");
    }
    if !writer_finished {
        writer_failure = match writer.await {
            Ok(Ok(())) => None,
            Ok(Err(error)) => Some(AcpError::internal(format!(
                "the ACP output stream failed during shutdown: {error}"
            ))),
            Err(error) => Some(AcpError::internal(format!(
                "the ACP output task failed during shutdown: {error}"
            ))),
        };
    }
    if let Some(error) = writer_failure {
        return Err(error);
    }
    Ok(())
}

async fn handle_incoming_frame<B: crate::server::AcpBackend>(
    server: &Arc<AcpServer<B>>,
    prompt_slots: &Arc<Semaphore>,
    prompt_tasks: &mut JoinSet<()>,
    line: &str,
) {
    match crate::rpc::parse_message(line) {
        Ok(Incoming::Request(request)) if request.method == method::SESSION_PROMPT => {
            match Arc::clone(prompt_slots).try_acquire_owned() {
                Ok(permit) => {
                    let prompt_server = Arc::clone(server);
                    if let Some(session_id) = request
                        .params
                        .get("sessionId")
                        .and_then(serde_json::Value::as_str)
                    {
                        match prompt_server.register_prompt(session_id) {
                            Ok(registration) => {
                                prompt_tasks.spawn(async move {
                                    let _permit = permit;
                                    prompt_server
                                        .handle_reserved_prompt(request, registration)
                                        .await;
                                });
                            }
                            Err(error) => prompt_server.reject_request(request, error).await,
                        }
                    } else {
                        prompt_tasks.spawn(async move {
                            let _permit = permit;
                            prompt_server.handle(request).await;
                        });
                    }
                }
                Err(_) => {
                    server
                        .reject_request(
                            request,
                            AcpError::refused(
                                "the configured ACP prompt concurrency limit has been reached",
                            ),
                        )
                        .await
                }
            }
        }
        Ok(Incoming::Request(request)) => server.handle(request).await,
        Ok(Incoming::Response { id, result, error }) => {
            if let Some(id) = id.as_i64() {
                server.handle_response(id, result, error);
            }
        }
        Err(_) => crate::server::handle_line(server, line).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::AcpError;
    use crate::protocol::{
        ContentBlock, PermissionOutcome, ReadTextFileRequest, SessionListResponse, SessionRequest,
        SessionResponse, StopReason, Usage,
    };
    use crate::server::{default_permission_options, AcpBackend, AcpEvent, AcpEventStream};
    use async_trait::async_trait;
    use futures_util::stream;
    use std::pin::Pin;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn outbound_queue_backpressures_a_producer_until_the_writer_drains_it(
    ) -> Result<(), String> {
        let (tx, mut rx) = outbound_channel();
        for sequence in 0..TRANSPORT_OUTBOUND_QUEUE_CAPACITY {
            tx.send(Outbound::notify(
                "test/update",
                serde_json::json!({"sequence": sequence}),
            ))
            .await
            .map_err(|error| error.to_string())?;
        }

        let producer = tokio::spawn(async move {
            tx.send(Outbound::notify(
                "test/update",
                serde_json::json!({"sequence": "last"}),
            ))
            .await
        });
        tokio::task::yield_now().await;
        if producer.is_finished() {
            return Err("the producer bypassed the configured outbound queue bound".into());
        }
        if rx.recv().await.is_none() {
            return Err("the output queue closed before the writer drained it".into());
        }

        let sent = tokio::time::timeout(std::time::Duration::from_secs(1), producer)
            .await
            .map_err(|_| "the producer stayed blocked after the writer drained a slot".to_string())?
            .map_err(|error| error.to_string())?;
        sent.map_err(|error| error.to_string())
    }

    #[derive(Default)]
    struct Echo {
        request_permission: bool,
    }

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
            session_id: &str,
            _blocks: Vec<ContentBlock>,
        ) -> Result<AcpEventStream, AcpError> {
            if self.request_permission {
                let (respond, response) = tokio::sync::oneshot::channel();
                let request = crate::protocol::RequestPermissionRequest {
                    session_id: session_id.to_string(),
                    tool_call: crate::server::tool_call_status(
                        "tool-1",
                        crate::protocol::ToolCallStatus::Pending,
                    ),
                    options: default_permission_options(),
                };
                let permission = stream::iter([AcpEvent::Permission { request, respond }]);
                let completion = stream::once(async move {
                    match response.await {
                        Ok(PermissionOutcome::Selected { .. }) => AcpEvent::Completed {
                            stop_reason: StopReason::EndTurn,
                            usage: Some(Usage::default()),
                        },
                        Ok(PermissionOutcome::Cancelled) | Err(_) => {
                            AcpEvent::Failed("permission did not complete".into())
                        }
                    }
                });
                return Ok(Box::pin(permission.chain(completion)));
            }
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
        let server = Arc::new(AcpServer::new(Arc::new(Echo::default()), tx));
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
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn a_blank_line_is_ignored() {
        let (tx, _rx) = mpsc::unbounded_channel();
        let server = Arc::new(AcpServer::new(Arc::new(Echo::default()), tx));
        let input = tokio::io::BufReader::new(&b"\n\n"[..]);
        let output = SharedBuffer::default();
        serve(server, input, output.clone()).await;
        assert!(output.contents().is_empty());
    }

    struct FailingWriter;

    impl tokio::io::AsyncWrite for FailingWriter {
        fn poll_write(
            self: Pin<&mut Self>,
            _context: &mut std::task::Context<'_>,
            _buffer: &[u8],
        ) -> std::task::Poll<std::io::Result<usize>> {
            std::task::Poll::Ready(Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "the ACP output fixture is closed",
            )))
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
    async fn a_failed_output_write_stops_the_transport_while_input_remains_open(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (server_stream, client_stream) = tokio::io::duplex(4096);
        let (server_input, _server_output) = tokio::io::split(server_stream);
        let (_client_input, mut client_output) = tokio::io::split(client_stream);
        let (tx, _rx) = mpsc::unbounded_channel();
        let server = Arc::new(AcpServer::new(Arc::new(Echo::default()), tx));
        let mut serving = tokio::spawn(serve_with_prompt_limit(
            server,
            server_input,
            FailingWriter,
            1,
        ));

        client_output
            .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n")
            .await?;

        match tokio::time::timeout(std::time::Duration::from_secs(1), &mut serving).await {
            Ok(joined) => {
                let result = joined.map_err(std::io::Error::other)?;
                assert!(result.is_err(), "the output failure must reach the caller");
            }
            Err(_) => {
                client_output.shutdown().await?;
                let shutdown = serving.await.map_err(std::io::Error::other)?;
                if shutdown.is_err() {
                    return Err(std::io::Error::other(
                        "transport cleanup failed after the output timeout",
                    )
                    .into());
                }
                return Err(std::io::Error::other(
                    "the transport kept reading after its output writer failed",
                )
                .into());
            }
        }
        Ok(())
    }

    #[tokio::test]
    async fn input_frame_limit_is_enforced_before_a_complete_line_is_buffered() {
        let input = &b"12345\nok\n"[..];
        let mut lines = FramedRead::new(input, BoundedLinesCodec::new(4));

        assert!(matches!(
            lines.next().await,
            Some(Ok(InputFrame::Oversized))
        ));
        assert!(matches!(
            lines.next().await,
            Some(Ok(InputFrame::Line(line))) if line == "ok"
        ));
    }

    #[tokio::test]
    async fn permission_response_is_read_while_the_prompt_waits_for_it() {
        let (server_stream, client_stream) = tokio::io::duplex(4096);
        let (server_input, server_output) = tokio::io::split(server_stream);
        let (client_input, mut client_output) = tokio::io::split(client_stream);
        let (tx, _rx) = mpsc::unbounded_channel();
        let server = Arc::new(AcpServer::new(
            Arc::new(Echo {
                request_permission: true,
            }),
            tx,
        ));
        let serving = tokio::spawn(serve_with_prompt_limit(
            server,
            server_input,
            server_output,
            1,
        ));
        let mut client_input = tokio::io::BufReader::new(client_input);
        let prompt = concat!(
            r#"{"id":10,"method":"session/prompt","params":{"sessionId":"s1","prompt":[{"type":"text","text":"read"}]}}"#,
            "\n"
        );

        assert!(client_output.write_all(prompt.as_bytes()).await.is_ok());

        let mut line = String::new();
        let read = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            client_input.read_line(&mut line),
        )
        .await;
        assert!(matches!(read, Ok(Ok(count)) if count > 0));
        let parsed_permission_request = serde_json::from_str::<serde_json::Value>(&line);
        assert!(
            parsed_permission_request.is_ok(),
            "ACP permission request was not valid JSON: {parsed_permission_request:?}"
        );
        let permission_id = match parsed_permission_request {
            Ok(message) => message.get("id").and_then(serde_json::Value::as_i64),
            Err(_) => None,
        };
        assert!(permission_id.is_some());
        let Some(permission_id) = permission_id else {
            return;
        };

        let second_prompt = concat!(
            r#"{"id":11,"method":"session/prompt","params":{"sessionId":"s2","prompt":[{"type":"text","text":"read"}]}}"#,
            "\n"
        );
        assert!(client_output
            .write_all(second_prompt.as_bytes())
            .await
            .is_ok());
        line.clear();
        let read = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            client_input.read_line(&mut line),
        )
        .await;
        assert!(matches!(read, Ok(Ok(count)) if count > 0));
        let overloaded: Result<serde_json::Value, _> = serde_json::from_str(&line);
        assert!(matches!(
            overloaded,
            Ok(value)
                if value["id"] == 11
                    && value["error"]["code"] == crate::error::code::REQUEST_REFUSED
        ));

        let response = serde_json::json!({
            "id": permission_id,
            "result": { "outcome": { "outcome": "selected", "optionId": "allow_once" } }
        });
        let response_line = format!("{response}\n");
        assert!(client_output
            .write_all(response_line.as_bytes())
            .await
            .is_ok());

        line.clear();
        let read = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            client_input.read_line(&mut line),
        )
        .await;
        assert!(matches!(read, Ok(Ok(count)) if count > 0));
        let prompt_response: Result<serde_json::Value, _> = serde_json::from_str(&line);
        assert!(matches!(
            prompt_response,
            Ok(value) if value["id"] == 10 && value["result"]["stopReason"] == "end_turn"
        ));

        assert!(client_output.shutdown().await.is_ok());
        let completed = tokio::time::timeout(std::time::Duration::from_secs(1), serving).await;
        assert!(matches!(completed, Ok(Ok(Ok(())))));
    }

    #[tokio::test]
    async fn session_cancel_finishes_a_prompt_waiting_for_permission() {
        let (server_stream, client_stream) = tokio::io::duplex(4096);
        let (server_input, server_output) = tokio::io::split(server_stream);
        let (client_input, mut client_output) = tokio::io::split(client_stream);
        let (tx, _rx) = mpsc::unbounded_channel();
        let server = Arc::new(AcpServer::new(
            Arc::new(Echo {
                request_permission: true,
            }),
            tx,
        ));
        let serving = tokio::spawn(serve_with_prompt_limit(
            server,
            server_input,
            server_output,
            1,
        ));
        let mut client_input = tokio::io::BufReader::new(client_input);
        let prompt = concat!(
            r#"{"id":20,"method":"session/prompt","params":{"sessionId":"s1","prompt":[{"type":"text","text":"read"}]}}"#,
            "\n"
        );
        assert!(client_output.write_all(prompt.as_bytes()).await.is_ok());

        let mut line = String::new();
        let read = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            client_input.read_line(&mut line),
        )
        .await;
        assert!(matches!(read, Ok(Ok(count)) if count > 0));
        let permission_request: Result<serde_json::Value, _> = serde_json::from_str(&line);
        assert!(matches!(
            permission_request,
            Ok(value) if value["method"] == method::SESSION_REQUEST_PERMISSION
        ));

        assert!(client_output
            .write_all(br#"{"method":"session/cancel","params":{"sessionId":"s1"}}"#)
            .await
            .is_ok());
        assert!(client_output.write_all(b"\n").await.is_ok());
        line.clear();
        let read = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            client_input.read_line(&mut line),
        )
        .await;
        assert!(matches!(read, Ok(Ok(count)) if count > 0));
        let prompt_response: Result<serde_json::Value, _> = serde_json::from_str(&line);
        assert!(matches!(
            prompt_response,
            Ok(value) if value["id"] == 20 && value["result"]["stopReason"] == "cancelled"
        ));

        assert!(client_output.shutdown().await.is_ok());
        let completed = tokio::time::timeout(std::time::Duration::from_secs(1), serving).await;
        assert!(matches!(completed, Ok(Ok(Ok(())))));
    }

    #[tokio::test]
    async fn immediate_session_cancel_is_registered_before_the_prompt_task_runs() {
        let (server_stream, client_stream) = tokio::io::duplex(4096);
        let (server_input, server_output) = tokio::io::split(server_stream);
        let (client_input, mut client_output) = tokio::io::split(client_stream);
        let (tx, _rx) = mpsc::unbounded_channel();
        let server = Arc::new(AcpServer::new(
            Arc::new(Echo {
                request_permission: true,
            }),
            tx,
        ));
        let serving = tokio::spawn(serve_with_prompt_limit(
            server,
            server_input,
            server_output,
            1,
        ));
        let mut client_input = tokio::io::BufReader::new(client_input);
        let requests = concat!(
            r#"{"id":30,"method":"session/prompt","params":{"sessionId":"s1","prompt":[{"type":"text","text":"read"}]}}"#,
            "\n",
            r#"{"method":"session/cancel","params":{"sessionId":"s1"}}"#,
            "\n"
        );
        assert!(client_output.write_all(requests.as_bytes()).await.is_ok());

        let mut line = String::new();
        let read = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            client_input.read_line(&mut line),
        )
        .await;
        assert!(matches!(read, Ok(Ok(count)) if count > 0));
        let prompt_response: Result<serde_json::Value, _> = serde_json::from_str(&line);
        assert!(matches!(
            prompt_response,
            Ok(value) if value["id"] == 30 && value["result"]["stopReason"] == "cancelled"
        ));

        assert!(client_output.shutdown().await.is_ok());
        let completed = tokio::time::timeout(std::time::Duration::from_secs(1), serving).await;
        assert!(matches!(completed, Ok(Ok(Ok(())))));
    }

    #[tokio::test]
    async fn zero_prompt_limit_is_rejected_without_starting_the_transport() {
        let (tx, _rx) = mpsc::unbounded_channel();
        let server = Arc::new(AcpServer::new(Arc::new(Echo::default()), tx));
        let result = serve_with_prompt_limit(server, &b""[..], tokio::io::sink(), 0).await;

        assert!(matches!(result, Err(error) if error.message.contains("greater than zero")));
    }
}
