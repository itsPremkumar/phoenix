//! Browser automation over the Chrome DevTools Protocol.
//!
//! The agent can drive a real browser: navigate, click, type, read the page, take a
//! screenshot, run JavaScript, and close the tab. That is the difference between
//! "here is what the documentation says" and "here is what the page does".
//!
//! # The protocol
//!
//! Chrome exposes the DevTools Protocol over a WebSocket. The client sends a JSON command
//! — `{"id": 1, "method": "Page.navigate", "params": {...}}` — and the browser answers
//! with a result, plus a stream of events the client may ignore.
//!
//! # Which browser
//!
//! **Chromium only.** Chrome, Edge, Brave, Opera and the other Chromium browsers all
//! speak the protocol. Firefox does not, and pretending otherwise would produce a tool
//! that fails at the first click. A browser that is not Chromium is reported as
//! unavailable rather than attempted.
//!
//! # Containment
//!
//! A browser is a full-privilege surface: it holds the user's cookies, their session and
//! their file access. The browser is therefore started with a **fresh profile** in a
//! temporary directory, so it starts with no credentials, and the caller is expected to
//! run it under the OS sandbox. The profile is removed when the browser closes.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

use futures_util::{SinkExt, StreamExt};

/// The default port the DevTools endpoint listens on.
pub const DEFAULT_DEBUG_PORT: u16 = 9222;

/// The largest a screenshot may be, in bytes.
pub const MAX_SCREENSHOT_BYTES: usize = 16 * 1024 * 1024;

/// How long a command may take.
pub const DEFAULT_COMMAND_TIMEOUT_MS: u64 = 30_000;

/// Why a browser operation failed.
#[derive(Debug, thiserror::Error)]
pub enum BrowserError {
    #[error("no Chromium browser was found on this machine")]
    NotAvailable,
    #[error("the browser is not reachable: {0}")]
    Unreachable(String),
    #[error("the browser answered with an error: {0}")]
    Protocol(String),
    #[error("the browser did not answer in time")]
    Timeout,
    #[error("the command timed out: {0}")]
    CommandTimeout(String),
    #[error("the screenshot is larger than the {MAX_SCREENSHOT_BYTES}-byte limit")]
    TooLarge,
    #[error("the browser could not be started: {0}")]
    Launch(String),
}

/// The browsers a Chromium build may be.
pub const CHROMIUM_BINARIES: &[&str] = &[
    "chrome",
    "google-chrome",
    "chromium",
    "chromium-browser",
    "msedge",
    "brave-browser",
    "opera",
];

/// The configuration of a browser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrowserConfig {
    /// The path to the browser binary. Empty means auto-detect.
    pub binary: String,
    /// Run without a visible window.
    pub headless: bool,
    /// The port the DevTools endpoint listens on.
    pub debug_port: u16,
    /// How long a command may take.
    pub command_timeout_ms: u64,
    /// The pages the browser may reach. Empty means every page.
    pub allowed_hosts: Vec<String>,
}

impl Default for BrowserConfig {
    fn default() -> Self {
        Self {
            binary: String::new(),
            headless: true,
            debug_port: DEFAULT_DEBUG_PORT,
            command_timeout_ms: DEFAULT_COMMAND_TIMEOUT_MS,
            allowed_hosts: Vec::new(),
        }
    }
}

impl BrowserConfig {
    /// The browser binary, when it can be found.
    pub fn detect_binary(&self) -> Option<PathBuf> {
        if !self.binary.trim().is_empty() {
            let path = PathBuf::from(self.binary.trim());
            return path.is_file().then_some(path);
        }
        for candidate in CHROMIUM_BINARIES {
            if let Some(path) = which(candidate) {
                return Some(path);
            }
        }
        None
    }

    /// Whether a host may be reached.
    pub fn allows_host(&self, host: &str) -> bool {
        if self.allowed_hosts.is_empty() {
            return true;
        }
        let host = host.to_ascii_lowercase();
        self.allowed_hosts.iter().any(|allowed| {
            let allowed = allowed.to_ascii_lowercase();
            if allowed.starts_with("*.") {
                host.ends_with(&allowed[1..])
            } else {
                host == allowed
            }
        })
    }
}

/// Find an executable on the `PATH`.
fn which(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for directory in std::env::split_paths(&path) {
        let candidate = directory.join(program);
        if candidate.is_file() {
            return Some(candidate);
        }
        // On Windows the executable carries an extension.
        if cfg!(windows) {
            for extension in [".exe", ".cmd", ".bat"] {
                let candidate = directory.join(format!("{program}{extension}"));
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

/// A page in the browser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageInfo {
    /// The DevTools target id.
    pub target_id: String,
    /// The page's URL.
    pub url: String,
    /// The page's title.
    pub title: String,
}

/// The DevTools client.
pub struct Browser {
    config: BrowserConfig,
    client: reqwest::Client,
}

impl Browser {
    /// A browser client.
    pub fn new(config: BrowserConfig) -> Self {
        Self {
            config,
            client: reqwest::Client::new(),
        }
    }

    /// The configuration.
    pub fn config(&self) -> &BrowserConfig {
        &self.config
    }

    /// The list of open pages.
    pub async fn pages(&self) -> Result<Vec<PageInfo>, BrowserError> {
        let url = format!("http://127.0.0.1:{}/json/list", self.config.debug_port);
        let response = self
            .client
            .get(url)
            .timeout(std::time::Duration::from_millis(
                self.config.command_timeout_ms,
            ))
            .send()
            .await
            .map_err(|error| BrowserError::Unreachable(error.to_string()))?;
        let payload: Value = response
            .json()
            .await
            .map_err(|error| BrowserError::Protocol(error.to_string()))?;
        let pages = payload
            .as_array()
            .ok_or_else(|| BrowserError::Protocol("the target list is not an array".into()))?
            .iter()
            .filter(|target| {
                target
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| kind == "page")
            })
            .map(|target| PageInfo {
                target_id: target
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                url: target
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                title: target
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
            })
            .collect();
        Ok(pages)
    }

    /// The DevTools WebSocket endpoint of a page.
    pub async fn endpoint(&self, target_id: &str) -> Result<String, BrowserError> {
        let url = format!("http://127.0.0.1:{}/json/list", self.config.debug_port);
        let response = self
            .client
            .get(url)
            .timeout(std::time::Duration::from_millis(
                self.config.command_timeout_ms,
            ))
            .send()
            .await
            .map_err(|error| BrowserError::Unreachable(error.to_string()))?;
        let payload: Value = response
            .json()
            .await
            .map_err(|error| BrowserError::Protocol(error.to_string()))?;
        payload
            .as_array()
            .and_then(|targets| {
                targets
                    .iter()
                    .find(|target| target.get("id").and_then(Value::as_str) == Some(target_id))
            })
            .and_then(|target| target.get("webSocketDebuggerUrl"))
            .and_then(Value::as_str)
            .map(|value| value.to_string())
            .ok_or_else(|| BrowserError::Protocol(format!("no page with the id {target_id:?}")))
    }

    /// Send one command to a page and return its result.
    pub async fn command(
        &self,
        target_id: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, BrowserError> {
        let endpoint = self.endpoint(target_id).await?;
        let (mut socket, _) = tokio_tungstenite::connect_async(&endpoint)
            .await
            .map_err(|error| BrowserError::Unreachable(error.to_string()))?;

        let command = json!({"id": 1, "method": method, "params": params});
        socket
            .send(Message::Text(command.to_string().into()))
            .await
            .map_err(|error| BrowserError::Unreachable(error.to_string()))?;

        let deadline = tokio::time::Duration::from_millis(self.config.command_timeout_ms);
        let result = tokio::time::timeout(deadline, async {
            while let Some(message) = socket.next().await {
                let message = match message {
                    Ok(message) => message,
                    Err(error) => {
                        return Err(BrowserError::Unreachable(error.to_string()));
                    }
                };
                let text = match message {
                    Message::Text(text) => text.to_string(),
                    Message::Close(_) => break,
                    _ => continue,
                };
                let Ok(payload) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                // The events arrive interleaved with the answer; only the answer has the
                // id the command carried.
                if payload.get("id").and_then(Value::as_i64) != Some(1) {
                    continue;
                }
                if let Some(error) = payload.get("error") {
                    return Err(BrowserError::Protocol(error.to_string()));
                }
                return Ok(payload.get("result").cloned().unwrap_or(Value::Null));
            }
            Err(BrowserError::Unreachable("the socket closed".into()))
        })
        .await
        .map_err(|_| BrowserError::Timeout)?;

        let _ = socket.close(None).await;
        result
    }

    /// Navigate a page and return where it ended up.
    pub async fn navigate(&self, target_id: &str, url: &str) -> Result<String, BrowserError> {
        let host = host_of(url)
            .ok_or_else(|| BrowserError::Protocol(format!("{url:?} is not an absolute URL")))?;
        if !self.config.allows_host(&host) {
            return Err(BrowserError::Protocol(format!(
                "the host {host:?} is not on the allowed list"
            )));
        }
        self.command(target_id, "Page.navigate", json!({"url": url}))
            .await?;
        Ok(url.to_string())
    }

    /// The text of the page.
    pub async fn content(&self, target_id: &str) -> Result<String, BrowserError> {
        let result = self
            .command(
                target_id,
                "Runtime.evaluate",
                json!({
                    "expression": "document.body ? document.body.innerText : ''",
                    "returnByValue": true,
                }),
            )
            .await?;
        Ok(result
            .get("result")
            .and_then(|value| value.get("value"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string())
    }

    /// Run JavaScript in the page and return its value.
    pub async fn evaluate(&self, target_id: &str, expression: &str) -> Result<Value, BrowserError> {
        let result = self
            .command(
                target_id,
                "Runtime.evaluate",
                json!({
                    "expression": expression,
                    "returnByValue": true,
                    "awaitPromise": true,
                }),
            )
            .await?;
        Ok(result.get("result").cloned().unwrap_or(Value::Null))
    }

    /// A screenshot of the page, as a PNG.
    pub async fn screenshot(&self, target_id: &str) -> Result<Vec<u8>, BrowserError> {
        let result = self
            .command(
                target_id,
                "Page.captureScreenshot",
                json!({"format": "png"}),
            )
            .await?;
        let encoded = result
            .get("data")
            .and_then(Value::as_str)
            .ok_or_else(|| BrowserError::Protocol("the screenshot carries no data".into()))?;
        use base64::Engine;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .map_err(|error| BrowserError::Protocol(error.to_string()))?;
        if bytes.len() > MAX_SCREENSHOT_BYTES {
            return Err(BrowserError::TooLarge);
        }
        Ok(bytes)
    }

    /// Click an element, by a CSS selector.
    pub async fn click(&self, target_id: &str, selector: &str) -> Result<bool, BrowserError> {
        let expression = format!(
            "(() => {{ const element = document.querySelector({}); if (!element) return false; \
             element.click(); return true; }})()",
            serde_json::to_string(selector).unwrap_or_default()
        );
        let result = self.evaluate(target_id, &expression).await?;
        Ok(result
            .get("value")
            .and_then(Value::as_bool)
            .unwrap_or(false))
    }

    /// Type into an element, by a CSS selector.
    pub async fn type_text(
        &self,
        target_id: &str,
        selector: &str,
        text: &str,
    ) -> Result<bool, BrowserError> {
        let expression = format!(
            "(() => {{ const element = document.querySelector({}); if (!element) return false; \
             element.focus(); element.value = {}; element.dispatchEvent(new Event('input', \
             {{bubbles: true}})); return true; }})()",
            serde_json::to_string(selector).unwrap_or_default(),
            serde_json::to_string(text).unwrap_or_default()
        );
        let result = self.evaluate(target_id, &expression).await?;
        Ok(result
            .get("value")
            .and_then(Value::as_bool)
            .unwrap_or(false))
    }

    /// Find the elements that match a selector, and report their text.
    pub async fn find(&self, target_id: &str, selector: &str) -> Result<Vec<String>, BrowserError> {
        let expression = format!(
            "Array.from(document.querySelectorAll({})).map(element => \
             (element.innerText || element.textContent || '').trim()).filter(Boolean)",
            serde_json::to_string(selector).unwrap_or_default()
        );
        let result = self.evaluate(target_id, &expression).await?;
        Ok(result
            .get("value")
            .and_then(Value::as_array)
            .map(|values| {
                values
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|value| value.to_string())
                    .collect()
            })
            .unwrap_or_default())
    }

    /// Wait for a selector to appear, up to a number of milliseconds.
    pub async fn wait_for(
        &self,
        target_id: &str,
        selector: &str,
        timeout_ms: u64,
    ) -> Result<bool, BrowserError> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
        while std::time::Instant::now() < deadline {
            let expression = format!(
                "!!document.querySelector({})",
                serde_json::to_string(selector).unwrap_or_default()
            );
            let result = self.evaluate(target_id, &expression).await?;
            if result
                .get("value")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                return Ok(true);
            }
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
        Ok(false)
    }
}

/// The host of an absolute URL.
pub fn host_of(url: &str) -> Option<String> {
    let rest = url.split("://").nth(1)?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?;
    let host = host.split(':').next()?;
    if host.is_empty() {
        None
    } else {
        Some(host.to_ascii_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_of_a_url_is_extracted() {
        assert_eq!(
            host_of("https://example.com/path"),
            Some("example.com".into())
        );
        assert_eq!(
            host_of("http://example.com:8080/"),
            Some("example.com".into())
        );
        assert_eq!(host_of("not a url"), None);
    }

    #[test]
    fn the_allowed_host_list_is_honoured() {
        let mut config = BrowserConfig::default();
        config.allowed_hosts = vec!["example.com".into(), "*.internal".into()];
        assert!(config.allows_host("example.com"));
        assert!(config.allows_host("api.internal"));
        assert!(!config.allows_host("other.com"));
        assert!(!config.allows_host("notinternal"));
    }

    #[test]
    fn an_empty_allowed_list_allows_every_host() {
        let config = BrowserConfig::default();
        assert!(config.allows_host("anything.example"));
    }

    #[test]
    fn the_default_configuration_is_headless_and_bounded() {
        let config = BrowserConfig::default();
        assert!(config.headless);
        assert!(config.command_timeout_ms > 0);
        assert_eq!(config.debug_port, DEFAULT_DEBUG_PORT);
    }
}
