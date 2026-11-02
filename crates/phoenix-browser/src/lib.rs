//! Browser automation over the Chrome DevTools Protocol.
#![allow(unused_imports, dead_code)]
//!
//! The agent can drive a real browser: navigate, click, type, read the page, take a
//! screenshot, run JavaScript, and close the tab. That is the difference between
//! "here is what the documentation says" and "here is what the page does".
//!
//! # The protocol
//!
//! A browser exposes the DevTools Protocol. The client sends a JSON command
//! — `{"id": 1, "method": "Page.navigate", "params": {...}}` — and the browser answers
//! with a result, plus a stream of events the client may ignore.
//!
//! # Which browser
//!
//! **Obscura by default** — a single-binary headless browser with real V8
//! JavaScript and a full CDP WebSocket server, light enough (~30 MB resident)
//! that every agent can own an isolated browser. On first use it is downloaded
//! automatically from its GitHub releases (feature `download`) and cached in
//! the Phoenix data directory. **Chromium** (Chrome, Edge, Brave and the other
//! Chromium browsers) remains fully supported and is the automatic fallback
//! when Obscura is unavailable. Firefox does not speak the protocol, and
//! pretending otherwise would produce a tool that fails at the first click.
//!
//! Two clients are provided: [`Browser`] drives a browser you started yourself
//! through the HTTP discovery endpoints (Chromium), while [`BrowserSession`]
//! does the whole job — resolve the engine, launch it, and drive pages over a
//! persistent browser-level CDP connection, which is what Obscura requires.
//!
//! # Containment
//!
//! A browser is a full-privilege surface: it holds the user's cookies, their session and
//! their file access. A launched browser therefore runs with a **fresh profile** in a
//! temporary directory (Chromium) or Obscura's isolated per-session state, so it starts
//! with no credentials, and the caller is expected to run it under the OS sandbox. The
//! profile is removed when the browser closes, and the engine process is killed on drop.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

use futures_util::{SinkExt, StreamExt};

pub mod browser;
pub mod engine;
pub mod plugin;
pub mod router;
pub mod session;
pub mod setup;

pub use plugin::BrowserPlugin;

pub use engine::{CdpDiscovery, Engine, LaunchedEngine, LaunchSpec, ObscuraVariant, SetupError};
pub use session::{BrowserSession, PageHandle};
pub use setup::{
    fetch_release, select_asset, CfTChannel, CfTDownload, CfTManifest, Release, ReleaseAsset,
    LIGHTPANDA_DEFAULT_VERSION, LIGHTPANDA_REPO, OBSCURA_DEFAULT_VERSION, OBSCURA_REPO,
    CHROME_FOR_TESTING_MANIFEST,
};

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
    /// The browser engine. `Auto` prefers Obscura and falls back to Chromium.
    #[serde(default)]
    pub engine: Engine,
    /// The Obscura release to use (`"latest"` follows HEAD).
    #[serde(default = "default_obscura_version")]
    pub obscura_version: String,
    /// The Obscura build variant (decides the downloaded asset).
    #[serde(default)]
    pub obscura_variant: ObscuraVariant,
    /// The chrome-headless-shell version (`"latest"` resolves the Chrome for
    /// Testing Stable channel).
    #[serde(default = "default_headless_shell_version")]
    pub headless_shell_version: String,
    /// The Lightpanda release to use.
    #[serde(default = "default_lightpanda_version")]
    pub lightpanda_version: String,
    /// A remote CDP WebSocket endpoint (hosted browser infrastructure). When
    /// set, no engine is launched locally and the session connects there.
    #[serde(default)]
    pub remote_endpoint: String,
    /// Where engines are installed. Empty means the platform default.
    #[serde(default)]
    pub install_dir: String,
    /// Download engines automatically when they are not installed.
    #[serde(default = "default_allow_download")]
    pub allow_download: bool,
    /// The path to the browser binary. Empty means auto-detect
    /// (the engine install path, or a Chromium binary on the `PATH`).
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

fn default_obscura_version() -> String {
    OBSCURA_DEFAULT_VERSION.to_owned()
}

fn default_headless_shell_version() -> String {
    "latest".to_owned()
}

fn default_lightpanda_version() -> String {
    LIGHTPANDA_DEFAULT_VERSION.to_owned()
}

fn default_allow_download() -> bool {
    true
}

impl Default for BrowserConfig {
    fn default() -> Self {
        Self {
            engine: Engine::Auto,
            obscura_version: default_obscura_version(),
            obscura_variant: ObscuraVariant::default(),
            headless_shell_version: default_headless_shell_version(),
            lightpanda_version: default_lightpanda_version(),
            remote_endpoint: String::new(),
            install_dir: String::new(),
            allow_download: true,
            binary: String::new(),
            headless: true,
            debug_port: DEFAULT_DEBUG_PORT,
            command_timeout_ms: DEFAULT_COMMAND_TIMEOUT_MS,
            allowed_hosts: Vec::new(),
        }
    }
}

impl BrowserConfig {
    /// The Chromium-family browser binary, when it can be found
    /// (used by the Chromium engine; Obscura resolves its own binary).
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

    /// Enforce the URL policy: hostless `data:`/`about:` documents carry no
    /// network host and are always allowed; everything else must carry a host
    /// that passes the allowlist.
    pub fn check_url(&self, url: &str) -> Result<(), BrowserError> {
        let lowered = url.to_ascii_lowercase();
        if lowered.starts_with("data:") || lowered.starts_with("about:") {
            return Ok(());
        }
        let host = host_of(url).ok_or_else(|| {
            BrowserError::Protocol(format!("{url:?} is not an absolute URL"))
        })?;
        if !self.allows_host(&host) {
            return Err(BrowserError::Protocol(format!(
                "the host {host:?} is not on the allowed list"
            )));
        }
        Ok(())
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
        self.config.check_url(url)?;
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

/// A unique per-launch identifier for Chromium's temporary profile directory.
pub fn generate_profile_id() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("{}-{nanos:x}", std::process::id())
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
