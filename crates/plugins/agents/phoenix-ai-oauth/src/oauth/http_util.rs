//! Shared OAuth callback-server and provider plumbing (W2 dedup).
//! These helpers were previously duplicated byte-for-byte between
//! oauth/callback.rs and oauth/anthropic_callback.rs (and the copilot/xai
//! login loops). Signatures unchanged; call sites delegate.

use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::types::OAuthLoginUi;

pub(crate) const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(250);

/// Parses `code`/`state` out of an authorization callback input that may be a
/// full URL, a `code#state` fragment, or a raw `code=...&state=...` query.
pub(crate) fn parse_authorization_input(input: &str) -> (Option<String>, Option<String>) {
    let value = input.trim();
    if value.is_empty() {
        return (None, None);
    }
    let non_empty = |value: Option<String>| value.filter(|value| !value.is_empty());
    if let Ok(url) = url::Url::parse(value) {
        let get = |name: &str| {
            non_empty(
                url.query_pairs()
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| value.to_string()),
            )
        };
        return (get("code"), get("state"));
    }
    if value.contains('#') {
        let mut parts = value.splitn(2, '#');
        let code = parts.next().unwrap_or_default();
        let state = parts.next().unwrap_or_default();
        return (
            non_empty(Some(code.to_string())),
            non_empty(Some(state.to_string())),
        );
    }
    if value.contains("code=") {
        let get = |name: &str| {
            non_empty(
                url::form_urlencoded::parse(value.as_bytes())
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| value.to_string()),
            )
        };
        return (get("code"), get("state"));
    }
    (non_empty(Some(value.to_string())), None)
}

/// Cancel-aware sleep used by every OAuth login loop: polls the UI's
/// cancellation flag every `CANCEL_POLL_INTERVAL` until `total` elapses.
pub(crate) async fn cancel_aware_sleep(
    ui: &dyn OAuthLoginUi,
    total: Duration,
    cancelled_message: &str,
) -> Result<(), String> {
    let deadline = std::time::Instant::now() + total;
    loop {
        if ui.is_cancelled() {
            return Err(cancelled_message.to_string());
        }
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            return Ok(());
        }
        tokio::time::sleep(remaining.min(CANCEL_POLL_INTERVAL)).await;
    }
}

/// Three-state callback slot: still waiting, or settled with a payload.
#[derive(Debug, Default)]
pub(crate) enum CallbackOutcome<T> {
    #[default]
    Pending,
    Settled(T),
}

/// Mutex/notify pair backing the OAuth callback servers.
#[derive(Debug, Default)]
pub(crate) struct CallbackShared<T> {
    pub(crate) result: tokio::sync::Mutex<CallbackOutcome<T>>,
    pub(crate) notify: tokio::sync::Notify,
}

impl<T> CallbackShared<T> {
    /// Stores the first outcome and wakes the waiter; later settles are ignored.
    pub(crate) async fn settle(&self, result: T) {
        let mut slot = self.result.lock().await;
        if let CallbackOutcome::Pending = &*slot {
            *slot = CallbackOutcome::Settled(result);
            drop(slot);
            self.notify.notify_one();
        }
    }

    pub(crate) async fn take_outcome(&self) -> CallbackOutcome<T> {
        std::mem::replace(&mut *self.result.lock().await, CallbackOutcome::Pending)
    }
}

/// Reads until the end of an HTTP request head (or buffer exhaustion).
pub(crate) async fn read_request_head(stream: &mut tokio::net::TcpStream) -> Option<String> {
    let mut head = Vec::with_capacity(1024);
    let mut buffer = [0u8; 8192];
    loop {
        if head.windows(4).any(|window| window == b"\r\n\r\n") {
            return Some(String::from_utf8_lossy(&head).to_string());
        }
        if head.len() >= buffer.len() {
            return Some(String::from_utf8_lossy(&head).to_string());
        }
        let read = stream.read(&mut buffer).await.ok()?;
        if read == 0 {
            return None;
        }
        head.extend_from_slice(&buffer[..read]);
    }
}

/// Writes a complete HTML response.
pub(crate) async fn write_response(
    stream: &mut tokio::net::TcpStream,
    status: &str,
    body: String,
) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body.as_bytes()).await?;
    stream.flush().await
}

/// Minimal HTML escaping for callback response bodies.
pub(crate) fn escape_html(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

/// First value of `name` in a raw query string, percent-decoded.
pub(crate) fn query_param(query: &str, name: &str) -> Option<String> {
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if percent_decode(&key.replace('+', " ")) == name {
            return Some(percent_decode(&value.replace('+', " ")));
        }
    }
    None
}

pub(crate) fn percent_decode(value: &str) -> String {
    // Verbatim from the original callback modules; its behavior on invalid
    // escapes (kept as-is) is pinned by their unit tests.
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[index + 1..index + 3]) {
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    out.push(byte);
                    index += 3;
                    continue;
                }
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Milliseconds since the Unix epoch, saturating at `i64::MAX`.
///
/// A clock before the epoch cannot make a token immortal: fall back to the
/// epoch (already expired) so refresh is attempted instead of trusting a
/// fabricated far-future expiry.
pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

/// Formats a token-endpoint JSON response for an error message without
/// echoing credentials. Token endpoints occasionally return a partially
/// populated success object (e.g. missing `expires_in`); logging that raw
/// object leaked `access_token`/`refresh_token` into error strings and logs.
pub(crate) fn redact_token_fields(value: &serde_json::Value) -> String {
    const SECRET_FIELDS: &[&str] = &[
        "access_token",
        "refresh_token",
        "id_token",
        "token",
        "code_verifier",
        "code",
    ];
    let mut redacted = value.clone();
    if let Some(map) = redacted.as_object_mut() {
        for field in SECRET_FIELDS {
            if map.contains_key(*field) {
                map.insert(
                    (*field).to_string(),
                    serde_json::Value::String("[redacted]".into()),
                );
            }
        }
    }
    serde_json::to_string(&redacted).unwrap_or_else(|_| "[unserializable response]".into())
}

#[cfg(test)]
mod redaction_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn token_endpoint_errors_never_echo_credentials() {
        let raw = json!({
            "access_token": "secret-access",
            "refresh_token": "secret-refresh",
            "expires_in": 3600
        });
        let rendered = redact_token_fields(&raw);
        assert!(!rendered.contains("secret-access"));
        assert!(!rendered.contains("secret-refresh"));
        assert!(rendered.contains("[redacted]"));
        assert!(rendered.contains("3600"));
    }
}

#[cfg(test)]
pub(crate) mod http_test_util {
    //! Test-only helper that speaks HTTP to a local callback server.

    pub(crate) async fn request(port: u16, target: &str) -> String {
        use tokio::io::AsyncReadExt as _;
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .expect("the callback server accepts the connection");
        stream
            .write_all(format!("GET {target} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes())
            .await
            .expect("the request writes");
        let mut response = String::new();
        let mut buffer = [0u8; 4096];
        loop {
            let read = stream.read(&mut buffer).await.unwrap_or(0);
            if read == 0 {
                break;
            }
            response.push_str(&String::from_utf8_lossy(&buffer[..read]));
            if response.contains("</html>") {
                break;
            }
        }
        response
    }

    use tokio::io::AsyncWriteExt as _;
}

#[cfg(test)]
pub(crate) mod scripted_http {
    //! Test-only queue helper shared by the scripted `ProviderHttp` stubs.

    use std::collections::{HashMap, VecDeque};
    use std::sync::Mutex;

    /// Enqueues `responses` for `url` in a scripted HTTP stub's response map.
    pub(crate) fn queue<T>(
        slots: &Mutex<HashMap<String, VecDeque<T>>>,
        url: &str,
        responses: Vec<T>,
    ) {
        slots
            .lock()
            .unwrap()
            .insert(url.to_string(), responses.into_iter().collect());
    }
}
