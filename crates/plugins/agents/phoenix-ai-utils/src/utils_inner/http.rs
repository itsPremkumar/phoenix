use std::sync::OnceLock;

use tokio_util::sync::CancellationToken;

use crate::utils::stream_failure::{
    ConnectionErrorKind, ConnectionErrorProfile, ProviderConnectionError, ProviderError,
    ProviderHttpError,
};

static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
static H2_ALPN_CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();

fn client() -> Result<&'static reqwest::Client, String> {
    match CLIENT.get_or_init(|| {
        crate::utils_inner::tls::http_client_builder()?
            .http1_only()
            .pool_idle_timeout(std::time::Duration::from_secs(90))
            .build()
            .map_err(|error| error.to_string())
    }) {
        Ok(client) => Ok(client),
        Err(error) => Err(error.clone()),
    }
}

fn h2_alpn_client() -> Result<&'static reqwest::Client, String> {
    match H2_ALPN_CLIENT.get_or_init(|| {
        crate::utils_inner::tls::http_client_builder()?
            .pool_idle_timeout(std::time::Duration::from_secs(90))
            .build()
            .map_err(|error| error.to_string())
    }) {
        Ok(client) => Ok(client),
        Err(error) => Err(error.clone()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    Http1,
    H2Alpn,
}

pub struct HttpResponse {
    pub status: u16,
    pub headers: std::collections::HashMap<String, String>,
    body: reqwest::Response,
    signal: Option<CancellationToken>,
    utf8_tail: Vec<u8>,
    pub connection: ConnectionErrorProfile,
}

impl HttpResponse {
    pub async fn next_text(&mut self) -> Result<Option<String>, ProviderError> {
        loop {
            if self
                .signal
                .as_ref()
                .is_some_and(tokio_util::sync::CancellationToken::is_cancelled)
            {
                return Err(ProviderError::Aborted);
            }
            let signal = self.signal.clone();
            let chunk = match signal {
                Some(signal) => {
                    let next = self.body.chunk();
                    tokio::select! {
                        () = signal.cancelled() => return Err(ProviderError::Aborted),
                        result = next => result,
                    }
                }
                None => self.body.chunk().await,
            };
            let text = match chunk {
                Ok(Some(bytes)) => {
                    self.utf8_tail.extend_from_slice(&bytes);
                    match std::str::from_utf8(&self.utf8_tail) {
                        Ok(text) => {
                            let text = text.to_string();
                            self.utf8_tail.clear();
                            text
                        }
                        Err(error) if error.error_len().is_none() => {
                            let valid_up_to = error.valid_up_to();
                            let valid_prefix =
                                self.utf8_tail.get(..valid_up_to).ok_or_else(|| {
                                    ProviderError::Message(
                                        "UTF-8 validation returned an invalid prefix length".into(),
                                    )
                                })?;
                            let text = String::from_utf8_lossy(valid_prefix).to_string();
                            self.utf8_tail.drain(..valid_up_to);
                            text
                        }
                        Err(_) => {
                            let text = String::from_utf8_lossy(&self.utf8_tail).to_string();
                            self.utf8_tail.clear();
                            text
                        }
                    }
                }
                Ok(None) if self.utf8_tail.is_empty() => return Ok(None),
                Ok(None) => {
                    let text = String::from_utf8_lossy(&self.utf8_tail).to_string();
                    self.utf8_tail.clear();
                    text
                }
                Err(error) => return Err(self.body_error(&error)),
            };
            if !text.is_empty() {
                return Ok(Some(text));
            }
        }
    }

    pub async fn next_bytes(&mut self) -> Result<Option<Vec<u8>>, ProviderError> {
        if self
            .signal
            .as_ref()
            .is_some_and(tokio_util::sync::CancellationToken::is_cancelled)
        {
            return Err(ProviderError::Aborted);
        }
        let signal = self.signal.clone();
        let chunk = match signal {
            Some(signal) => {
                let next = self.body.chunk();
                tokio::select! {
                    () = signal.cancelled() => return Err(ProviderError::Aborted),
                    result = next => result,
                }
            }
            None => self.body.chunk().await,
        };
        match chunk {
            Ok(Some(bytes)) => Ok(Some(bytes.to_vec())),
            Ok(None) => Ok(None),
            Err(error) => Err(self.body_error(&error)),
        }
    }

    fn body_error(&self, error: &reqwest::Error) -> ProviderError {
        if let ConnectionErrorProfile::AwsHttp2 { .. } = self.connection {
            let failure = crate::utils_inner::h2_classify::classify_reqwest_error(error);
            return ProviderError::Connection(ProviderConnectionError {
                kind: ConnectionErrorKind::H2MidStream(failure),
                profile: self.connection.clone(),
                cause: error.to_string(),
            });
        }
        ProviderError::Http(Box::new(ProviderHttpError {
            message: format!("Failed to read provider response body: {error}"),
            status: Some(self.status),
            body: None,
            headers: self.headers.clone(),
            request_id: None,
            sdk_name: None,
            retry_after_ms: None,
            provider_error_type: None,
        }))
    }

    pub async fn read_all_text(&mut self) -> Result<String, ProviderError> {
        let mut out = String::new();
        while let Some(chunk) = self.next_text().await? {
            out.push_str(&chunk);
        }
        Ok(out)
    }
}

pub struct RequestOptions {
    pub method: reqwest::Method,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub signal: Option<CancellationToken>,
    pub timeout_ms: Option<u64>,
    pub connection: ConnectionErrorProfile,
    pub transport: Transport,
}

impl RequestOptions {
    pub fn new(method: reqwest::Method, url: String) -> Self {
        Self {
            method,
            url,
            headers: Vec::new(),
            body: None,
            signal: None,
            timeout_ms: None,
            connection: ConnectionErrorProfile::Sdk,
            transport: Transport::Http1,
        }
    }
}

pub async fn send(request: RequestOptions) -> Result<HttpResponse, ProviderError> {
    let signal = request.signal.clone();
    if signal
        .as_ref()
        .is_some_and(tokio_util::sync::CancellationToken::is_cancelled)
    {
        return Err(ProviderError::Aborted);
    }

    let client = match request.transport {
        Transport::Http1 => client(),
        Transport::H2Alpn => h2_alpn_client(),
    }
    .map_err(|error| {
        ProviderError::Message(format!(
            "could not initialize provider HTTP client: {error}"
        ))
    })?;
    let mut builder = client.request(request.method, &request.url);
    for (name, value) in &request.headers {
        builder = builder.header(name, value);
    }
    if request.body.is_some()
        && !request
            .headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("content-type"))
    {
        builder = builder.header("content-type", "application/json");
    }
    if let Some(body) = &request.body {
        builder = builder.body(body.clone());
    }

    let send_future = builder.send();
    let response = match (&signal, request.timeout_ms) {
        (Some(signal), _) => {
            tokio::select! {
                () = signal.cancelled() => return Err(ProviderError::Aborted),
                result = send_future => result,
            }
        }
        (None, Some(timeout_ms)) => {
            match tokio::time::timeout(std::time::Duration::from_millis(timeout_ms), send_future)
                .await
            {
                Ok(result) => result,
                Err(_) => {
                    return Err(ProviderError::Connection(ProviderConnectionError {
                        kind: ConnectionErrorKind::Timeout,
                        profile: request.connection.clone(),
                        cause: format!("request exceeded the {timeout_ms}ms timeout"),
                    }))
                }
            }
        }
        (None, None) => send_future.await,
    };

    let response = response.map_err(|error| {
        let kind = if error.is_timeout() {
            ConnectionErrorKind::Timeout
        } else if error.is_connect() {
            ConnectionErrorKind::Connect
        } else if matches!(request.connection, ConnectionErrorProfile::AwsHttp2 { .. }) {
            ConnectionErrorKind::H2Request(crate::utils_inner::h2_classify::classify_reqwest_error(
                &error,
            ))
        } else {
            ConnectionErrorKind::Reset
        };
        ProviderError::Connection(ProviderConnectionError {
            kind,
            profile: request.connection.clone(),
            cause: error.to_string(),
        })
    })?;

    let status = response.status().as_u16();
    let mut headers = std::collections::HashMap::new();
    for (name, value) in response.headers() {
        if let Ok(value) = value.to_str() {
            headers.insert(name.as_str().to_ascii_lowercase(), value.to_string());
        }
    }

    Ok(HttpResponse {
        status,
        headers,
        body: response,
        signal,
        utf8_tail: Vec::new(),
        connection: request.connection,
    })
}

pub async fn post_json(
    url: &str,
    headers: Vec<(String, String)>,
    body: serde_json::Value,
    signal: Option<CancellationToken>,
) -> Result<(u16, serde_json::Value), ProviderError> {
    let mut response = send(RequestOptions {
        headers,
        body: Some(body.to_string()),
        signal,
        timeout_ms: Some(30_000),
        ..RequestOptions::new(reqwest::Method::POST, url.to_string())
    })
    .await?;
    let status = response.status;
    let text = response.read_all_text().await?;
    let parsed = if text.trim().is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_str(&text)
            .map_err(|error| ProviderError::Message(format!("Invalid JSON response: {error}")))?
    };
    Ok((status, parsed))
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

    #[test]
    fn http_clients_are_reused_after_initialization() -> Result<(), ProviderError> {
        let first = client().map_err(ProviderError::Message)?;
        let second = client().map_err(ProviderError::Message)?;
        let first_h2 = h2_alpn_client().map_err(ProviderError::Message)?;
        let second_h2 = h2_alpn_client().map_err(ProviderError::Message)?;

        assert!(std::ptr::eq(first, second));
        assert!(std::ptr::eq(first_h2, second_h2));
        Ok(())
    }

    async fn serve_split_body(
        first: Vec<u8>,
        second: Vec<u8>,
        hold: tokio::sync::oneshot::Receiver<()>,
    ) -> TestResult<(
        std::net::SocketAddr,
        tokio::task::JoinHandle<std::io::Result<()>>,
    )> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let server = tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let (mut socket, _) = listener.accept().await?;
            let mut head = String::new();
            let mut buffer = [0u8; 4096];
            loop {
                let read = socket.read(&mut buffer).await?;
                if read == 0 {
                    return Ok(());
                }
                let request_bytes = buffer.get(..read).ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "HTTP fixture read exceeded its buffer",
                    )
                })?;
                head.push_str(&String::from_utf8_lossy(request_bytes));
                if head.contains("\r\n\r\n") {
                    break;
                }
            }
            let content_length = first.len() + second.len();
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {content_length}\r\nConnection: close\r\n\r\n"
            );
            socket.write_all(head.as_bytes()).await?;
            socket.write_all(&first).await?;
            hold.await.map_err(std::io::Error::other)?;
            socket.write_all(&second).await?;
            Ok(())
        });
        Ok((addr, server))
    }

    async fn serve_truncated_body() -> TestResult<(
        std::net::SocketAddr,
        tokio::task::JoinHandle<std::io::Result<()>>,
    )> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let server = tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let (mut socket, _) = listener.accept().await?;
            let mut request = Vec::new();
            let mut buffer = [0u8; 1024];
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                let read = socket.read(&mut buffer).await?;
                if read == 0 {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::UnexpectedEof,
                        "HTTP fixture request ended before its headers",
                    ));
                }
                let request_bytes = buffer.get(..read).ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "HTTP fixture read exceeded its buffer",
                    )
                })?;
                request.extend_from_slice(request_bytes);
            }
            socket
                .write_all(
                    b"HTTP/1.1 400 Bad Request\r\nContent-Length: 32\r\nConnection: close\r\n\r\nshort",
                )
                .await?;
            socket.shutdown().await?;
            Ok(())
        });
        Ok((addr, server))
    }

    #[tokio::test]
    async fn next_text_rejoins_a_multi_byte_character_split_across_body_chunks() -> TestResult<()> {
        let (hold_tx, hold_rx) = tokio::sync::oneshot::channel();
        let (addr, server) =
            serve_split_body(b"hi \xE4".to_vec(), b"\xBD\xA0!".to_vec(), hold_rx).await?;
        let mut response = send(RequestOptions::new(
            reqwest::Method::GET,
            format!("http://{addr}/"),
        ))
        .await
        .map_err(std::io::Error::other)?;
        let mut text = String::new();
        if let Some(chunk) = response.next_text().await.map_err(std::io::Error::other)? {
            text.push_str(&chunk);
            hold_tx
                .send(())
                .map_err(|_| std::io::Error::other("split-body fixture stopped early"))?;
        }
        while let Some(chunk) = response.next_text().await.map_err(std::io::Error::other)? {
            text.push_str(&chunk);
        }
        server.await??;
        assert_eq!(text, "hi 你!");
        Ok(())
    }

    #[tokio::test]
    async fn next_text_ends_a_torn_body_with_one_replacement_character() -> TestResult<()> {
        let (hold_tx, hold_rx) = tokio::sync::oneshot::channel();
        let (addr, server) =
            serve_split_body(b"cut \xE4".to_vec(), b"\xBD".to_vec(), hold_rx).await?;
        let mut response = send(RequestOptions::new(
            reqwest::Method::GET,
            format!("http://{addr}/"),
        ))
        .await
        .map_err(std::io::Error::other)?;
        let mut text = String::new();
        if let Some(chunk) = response.next_text().await.map_err(std::io::Error::other)? {
            text.push_str(&chunk);
            hold_tx
                .send(())
                .map_err(|_| std::io::Error::other("split-body fixture stopped early"))?;
        }
        while let Some(chunk) = response.next_text().await.map_err(std::io::Error::other)? {
            text.push_str(&chunk);
        }
        server.await??;
        assert_eq!(text, "cut \u{FFFD}");
        Ok(())
    }

    #[tokio::test]
    async fn read_all_text_preserves_a_truncated_response_body_error() -> TestResult<()> {
        let (addr, server) = serve_truncated_body().await?;
        let mut request = RequestOptions::new(reqwest::Method::GET, format!("http://{addr}/"));
        request.timeout_ms = Some(1_000);
        let mut response = send(request).await.map_err(std::io::Error::other)?;
        let read_result = response.read_all_text().await;
        server.await??;
        let error = read_result
            .err()
            .ok_or_else(|| std::io::Error::other("expected truncated response body error"))?;

        assert!(error
            .to_string()
            .contains("Failed to read provider response body"));
        Ok(())
    }
}
