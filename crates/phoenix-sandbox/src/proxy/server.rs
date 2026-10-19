//! A small, default-deny forward proxy for sandboxed children.
//!
//! Supported today:
//!
//! * `CONNECT host:port` tunnels for TLS (policy-checked, `200` with an empty body).
//! * Absolute-form `METHOD http://host[:port]/path` requests, rewritten to origin-form upstream.
//! * Default deny with a host allowlist; denials are `403` with an `x-proxy-error` reason header
//!   and the Codex-shaped JSON or text body.
//! * A `503 network proxy is disabled` response when the proxy is configured but off.
//!
//! Not implemented yet (recorded as divergences): SOCKS5, limited-mode method policy, MITM
//! interception, Unix-socket proxying and DNS-result re-checking.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::matcher::{normalize_host, HostMatcher};

const MAX_HEAD_BYTES: usize = 16 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// Proxy behavior for one listener.
#[derive(Debug, Clone)]
pub struct ProxyConfig {
    /// When false every request is answered `503`.
    pub enabled: bool,
    /// Allowlisted destination hosts (default deny when empty).
    pub allowed_hosts: Vec<String>,
    /// Whether loopback/private destinations are reachable directly.
    pub allow_local_binding: bool,
}

impl ProxyConfig {
    /// A disabled proxy with no allowlist.
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            allowed_hosts: Vec::new(),
            allow_local_binding: false,
        }
    }
}

/// A bound proxy that has not started accepting yet.
pub struct ProxyServer {
    listener: TcpListener,
    config: ProxyConfig,
    matcher: HostMatcher,
}

/// A running proxy. Dropping the handle leaves the listener alive; call [`ProxyHandle::shutdown`]
/// for a clean stop.
pub struct ProxyHandle {
    pub http_url: String,
    pub addr: SocketAddr,
    shutdown: Option<tokio::sync::oneshot::Sender<()>>,
    task: tokio::task::JoinHandle<()>,
}

impl ProxyHandle {
    /// Stop accepting and wait for the accept loop to end.
    pub async fn shutdown(mut self) {
        if let Some(sender) = self.shutdown.take() {
            let _ = sender.send(());
        }
        let _ = self.task.await;
    }
}

impl ProxyServer {
    /// Bind `127.0.0.1:0` and compile the allowlist.
    pub async fn bind(config: ProxyConfig) -> Result<(Self, SocketAddr), std::io::Error> {
        let matcher = HostMatcher::new(&config.allowed_hosts)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, error))?;
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let addr = listener.local_addr()?;
        Ok((
            Self {
                listener,
                config,
                matcher,
            },
            addr,
        ))
    }

    /// Accept connections until the shutdown signal fires.
    pub async fn serve(self, mut shutdown: tokio::sync::oneshot::Receiver<()>) {
        loop {
            tokio::select! {
                _ = &mut shutdown => break,
                accepted = self.listener.accept() => {
                    let Ok((stream, _peer)) = accepted else { break };
                    let config = self.config.clone();
                    let matcher = self.matcher.clone();
                    tokio::spawn(async move {
                        if let Err(error) = handle_connection(stream, &config, &matcher).await {
                            tracing::debug!("proxy connection ended: {error}");
                        }
                    });
                }
            }
        }
    }
}

/// Bind and start a proxy on an ephemeral loopback port.
pub async fn start_proxy(config: ProxyConfig) -> Result<ProxyHandle, std::io::Error> {
    let (server, addr) = ProxyServer::bind(config).await?;
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let task = tokio::spawn(async move { server.serve(receiver).await });
    Ok(ProxyHandle {
        http_url: format!("http://{addr}"),
        addr,
        shutdown: Some(sender),
        task,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Denied {
    Allowlist,
    Local,
}

impl Denied {
    fn header(self) -> &'static str {
        match self {
            Denied::Allowlist => "blocked-by-allowlist",
            Denied::Local => "blocked-by-policy",
        }
    }

    fn reason(self) -> &'static str {
        match self {
            Denied::Allowlist => "not_allowed",
            Denied::Local => "not_allowed_local",
        }
    }

    fn text(self) -> &'static str {
        match self {
            Denied::Allowlist => "Domain not in allowlist.",
            Denied::Local => "Sandbox policy blocks local/private network addresses.",
        }
    }
}

async fn handle_connection(
    mut stream: TcpStream,
    config: &ProxyConfig,
    matcher: &HostMatcher,
) -> std::io::Result<()> {
    let Some((head, leftover)) = read_head(&mut stream).await? else {
        return Ok(());
    };
    if !config.enabled {
        respond_text(
            &mut stream,
            503,
            "SERVICE UNAVAILABLE",
            "blocked-by-policy",
            "network proxy is disabled",
            false,
        )
        .await?;
        return Ok(());
    }

    let head_text = String::from_utf8_lossy(&head).into_owned();
    let mut lines = head_text.split("\r\n");
    let request_line = lines.next().unwrap_or_default();
    let mut parts = request_line.split_whitespace();
    let (Some(method), Some(target)) = (parts.next(), parts.next()) else {
        respond_text(
            &mut stream,
            400,
            "BAD REQUEST",
            "blocked-by-policy",
            "missing authority",
            false,
        )
        .await?;
        return Ok(());
    };

    if method.eq_ignore_ascii_case("CONNECT") {
        let Some((host, port)) = split_authority(target) else {
            respond_text(
                &mut stream,
                400,
                "BAD REQUEST",
                "blocked-by-policy",
                "missing host",
                false,
            )
            .await?;
            return Ok(());
        };
        if let Err(denied) = authorize(&host, config, matcher) {
            return deny(&mut stream, &host, denied, accepts_json(&head_text)).await;
        }
        let mut upstream = match connect(&host, port).await {
            Ok(upstream) => upstream,
            Err(error) => {
                tracing::debug!("proxy upstream failure for {host}:{port}: {error}");
                respond_text(
                    &mut stream,
                    502,
                    "BAD GATEWAY",
                    "blocked-by-policy",
                    "upstream failure",
                    false,
                )
                .await?;
                return Ok(());
            }
        };
        stream
            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            .await?;
        if !leftover.is_empty() {
            upstream.write_all(&leftover).await?;
        }
        tokio::io::copy_bidirectional(&mut stream, &mut upstream).await?;
        return Ok(());
    }

    // Absolute-form request (`GET http://host/path HTTP/1.1`).
    let Some(rest) = target
        .strip_prefix("http://")
        .or_else(|| target.strip_prefix("HTTP://"))
    else {
        let message = if target.starts_with('/') {
            "missing authority"
        } else {
            "missing host"
        };
        respond_text(
            &mut stream,
            400,
            "BAD REQUEST",
            "blocked-by-policy",
            message,
            false,
        )
        .await?;
        return Ok(());
    };
    let (authority, path) = match rest.find('/') {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, "/"),
    };
    let (host, port) = split_authority(authority).unwrap_or((authority.to_string(), 80));
    if let Err(denied) = authorize(&host, config, matcher) {
        return deny(&mut stream, &host, denied, accepts_json(&head_text)).await;
    }
    let mut upstream = match connect(&host, port).await {
        Ok(upstream) => upstream,
        Err(_) => {
            respond_text(
                &mut stream,
                502,
                "BAD GATEWAY",
                "blocked-by-policy",
                "upstream failure",
                false,
            )
            .await?;
            return Ok(());
        }
    };
    // Rewrite the request line to origin-form and forward the raw head plus any leftover bytes.
    let (_, tail) = head_text
        .split_once("\r\n")
        .map(|(first, tail)| (first.to_string(), tail))
        .unwrap_or((request_line.to_string(), ""));
    let rewritten = format!("{method} {path} HTTP/1.1\r\n{tail}");
    upstream.write_all(rewritten.as_bytes()).await?;
    if !leftover.is_empty() {
        upstream.write_all(&leftover).await?;
    }
    tokio::io::copy_bidirectional(&mut stream, &mut upstream).await?;
    Ok(())
}

/// Decide whether `host` may be reached. `Ok(())` allows, `Err(denied)` denies.
fn authorize(host: &str, config: &ProxyConfig, matcher: &HostMatcher) -> Result<(), Denied> {
    let normalized = normalize_host(host);
    if let Ok(address) = normalized.parse::<IpAddr>() {
        if is_private(address) && !config.allow_local_binding && !matcher.allows(&normalized) {
            return Err(Denied::Local);
        }
    }
    if matcher.allows(&normalized) {
        Ok(())
    } else {
        Err(Denied::Allowlist)
    }
}

fn is_private(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

fn split_authority(authority: &str) -> Option<(String, u16)> {
    let authority = authority.trim();
    if authority.is_empty() {
        return None;
    }
    if let Some(rest) = authority.strip_prefix('[') {
        let (host, tail) = rest.split_once(']')?;
        let port = tail
            .strip_prefix(':')
            .and_then(|value| value.parse().ok())
            .unwrap_or(443);
        return Some((host.to_string(), port));
    }
    match authority.rsplit_once(':') {
        Some((host, port)) if !host.is_empty() => {
            let port = port.parse().unwrap_or(443);
            Some((host.to_string(), port))
        }
        _ => Some((authority.to_string(), 443)),
    }
}

async fn connect(host: &str, port: u16) -> std::io::Result<TcpStream> {
    let address = format!("{host}:{port}");
    tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(address))
        .await
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "upstream timed out"))?
}

fn accepts_json(head: &str) -> bool {
    head.split("\r\n")
        .filter_map(|line| line.split_once(':'))
        .any(|(name, value)| {
            name.eq_ignore_ascii_case("accept") && value.to_ascii_lowercase().contains("json")
        })
}

async fn deny(
    stream: &mut TcpStream,
    host: &str,
    denied: Denied,
    json: bool,
) -> std::io::Result<()> {
    respond_text(
        stream,
        403,
        "FORBIDDEN",
        denied.header(),
        denied.text(),
        json,
    )
    .await?;
    if json {
        // The text form already carried the reason; JSON clients get a structured body instead.
        let body = format!(
            "{{\"status\":\"blocked\",\"host\":\"{}\",\"reason\":\"{}\"}}",
            host.replace('"', ""),
            denied.reason()
        );
        let _ = stream.write_all(body.as_bytes()).await;
    }
    Ok(())
}

async fn respond_text(
    stream: &mut TcpStream,
    status: u16,
    status_text: &str,
    reason_header: &str,
    body: &str,
    json: bool,
) -> std::io::Result<()> {
    let content_type = if json {
        "application/json"
    } else {
        "text/plain; charset=utf-8"
    };
    let payload = if json {
        String::new()
    } else {
        body.to_string()
    };
    let response = format!(
        "HTTP/1.1 {status} {status_text}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nx-proxy-error: {reason_header}\r\nConnection: close\r\n\r\n{payload}",
        if json { 0 } else { payload.len() }
    );
    stream.write_all(response.as_bytes()).await?;
    stream.flush().await
}

async fn read_head(stream: &mut TcpStream) -> std::io::Result<Option<(Vec<u8>, Vec<u8>)>> {
    let mut buffer = Vec::with_capacity(1024);
    let mut chunk = [0u8; 512];
    loop {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            return Ok(None);
        }
        buffer.extend_from_slice(&chunk[..read]);
        if let Some(index) = find_head_end(&buffer) {
            let tail = buffer.split_off(index + 4);
            return Ok(Some((buffer, tail)));
        }
        if buffer.len() > MAX_HEAD_BYTES {
            return Ok(None);
        }
    }
}

fn find_head_end(buffer: &[u8]) -> Option<usize> {
    buffer.windows(4).position(|window| window == b"\r\n\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener as StdListener;

    fn request(addr: SocketAddr, raw: &str) -> String {
        let mut stream = std::net::TcpStream::connect(addr).unwrap();
        stream.write_all(raw.as_bytes()).unwrap();
        let mut response = String::new();
        let _ = stream.read_to_string(&mut response);
        response
    }

    #[tokio::test]
    async fn connect_denials_carry_the_codex_shape() {
        let handle = start_proxy(ProxyConfig {
            enabled: true,
            allowed_hosts: vec!["example.com".into()],
            allow_local_binding: false,
        })
        .await
        .unwrap();
        let addr = handle.addr;

        let response = tokio::task::spawn_blocking(move || {
            request(
                addr,
                "CONNECT blocked.example:443 HTTP/1.1\r\nHost: blocked.example:443\r\n\r\n",
            )
        })
        .await
        .unwrap();
        assert!(response.starts_with("HTTP/1.1 403 FORBIDDEN"), "{response}");
        assert!(response.contains("x-proxy-error: blocked-by-allowlist"));
        assert!(response.contains("Domain not in allowlist."));

        let response = tokio::task::spawn_blocking(move || {
            request(
                addr,
                "CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\n\r\n",
            )
        })
        .await
        .unwrap();
        // The allowlisted host passes the policy check and then fails upstream (no listener);
        // either a 502 or a tunnel attempt is acceptable, as long as it is not a policy denial.
        assert!(!response.contains("403 FORBIDDEN"), "{response}");
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn loopback_is_blocked_without_local_binding() {
        let handle = start_proxy(ProxyConfig {
            enabled: true,
            allowed_hosts: vec!["**".into()],
            allow_local_binding: false,
        })
        .await
        .unwrap();
        let addr = handle.addr;
        let response = tokio::task::spawn_blocking(move || {
            request(addr, "CONNECT 127.0.0.1:9 HTTP/1.1\r\n\r\n")
        })
        .await
        .unwrap();
        assert!(response.starts_with("HTTP/1.1 403 FORBIDDEN"), "{response}");
        assert!(
            response.contains("x-proxy-error: blocked-by-policy"),
            "{response}"
        );
        assert!(response.contains("local/private"), "{response}");
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn disabled_proxy_answers_503() {
        let handle = start_proxy(ProxyConfig::disabled()).await.unwrap();
        let addr = handle.addr;
        let response = tokio::task::spawn_blocking(move || {
            request(addr, "CONNECT example.com:443 HTTP/1.1\r\n\r\n")
        })
        .await
        .unwrap();
        assert!(
            response.starts_with("HTTP/1.1 503 SERVICE UNAVAILABLE"),
            "{response}"
        );
        assert!(response.contains("network proxy is disabled"));
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn tunnels_flow_when_allowed() {
        // A tiny upstream that greets and closes.
        let upstream = StdListener::bind(("127.0.0.1", 0)).unwrap();
        let upstream_addr = upstream.local_addr().unwrap();
        std::thread::spawn(move || {
            if let Ok((mut socket, _)) = upstream.accept() {
                let _ = socket.write_all(b"hello-from-upstream");
            }
        });

        let handle = start_proxy(ProxyConfig {
            enabled: true,
            allowed_hosts: vec!["127.0.0.1".into()],
            allow_local_binding: true,
        })
        .await
        .unwrap();
        let addr = handle.addr;
        let payload = tokio::task::spawn_blocking(move || {
            let mut stream = std::net::TcpStream::connect(addr).unwrap();
            stream
                .write_all(format!("CONNECT {upstream_addr} HTTP/1.1\r\n\r\n").as_bytes())
                .unwrap();
            let mut buffer = Vec::new();
            let mut chunk = [0u8; 256];
            loop {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        buffer.extend_from_slice(&chunk[..n]);
                        if buffer
                            .windows(b"hello-from-upstream".len())
                            .any(|w| w == b"hello-from-upstream")
                        {
                            break;
                        }
                    }
                }
            }
            String::from_utf8_lossy(&buffer).into_owned()
        })
        .await
        .unwrap();
        assert!(payload.contains("200 Connection Established"), "{payload}");
        assert!(payload.contains("hello-from-upstream"), "{payload}");
        handle.shutdown().await;
    }

    #[test]
    fn authority_parsing_handles_brackets_and_defaults() {
        assert_eq!(
            split_authority("example.com:8443"),
            Some(("example.com".into(), 8443))
        );
        assert_eq!(
            split_authority("example.com"),
            Some(("example.com".into(), 443))
        );
        assert_eq!(split_authority("[::1]:3128"), Some(("::1".into(), 3128)));
        assert_eq!(split_authority("[::1]"), Some(("::1".into(), 443)));
        assert_eq!(split_authority(""), None);
    }
}
