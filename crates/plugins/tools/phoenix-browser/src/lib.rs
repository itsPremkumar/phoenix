#![forbid(unsafe_code)]
#![allow(unused_imports, dead_code)]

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

pub use engine::{CdpDiscovery, Engine, LaunchSpec, LaunchedEngine, ObscuraVariant, SetupError};
pub use session::{BrowserSession, PageHandle};
pub use setup::{
    fetch_release, select_asset, CfTChannel, CfTDownload, CfTManifest, Release, ReleaseAsset,
    CHROME_FOR_TESTING_MANIFEST, LIGHTPANDA_DEFAULT_VERSION, LIGHTPANDA_REPO,
    OBSCURA_DEFAULT_VERSION, OBSCURA_REPO,
};

pub const DEFAULT_DEBUG_PORT: u16 = 9222;

pub const MAX_SCREENSHOT_BYTES: usize = 32 * 1024 * 1024;

pub const DEFAULT_COMMAND_TIMEOUT_MS: u64 = 30_000;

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

pub const CHROMIUM_BINARIES: &[&str] = &[
    "chrome",
    "google-chrome",
    "chromium",
    "chromium-browser",
    "msedge",
    "brave-browser",
    "opera",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrowserConfig {
    #[serde(default)]
    pub engine: Engine,
    #[serde(default = "default_obscura_version")]
    pub obscura_version: String,
    #[serde(default)]
    pub obscura_variant: ObscuraVariant,
    #[serde(default = "default_headless_shell_version")]
    pub headless_shell_version: String,
    #[serde(default = "default_lightpanda_version")]
    pub lightpanda_version: String,
    #[serde(default)]
    pub remote_endpoint: String,
    #[serde(default)]
    pub install_dir: String,
    #[serde(default = "default_allow_download")]
    pub allow_download: bool,
    pub binary: String,
    pub headless: bool,
    pub debug_port: u16,
    pub command_timeout_ms: u64,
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

    pub fn check_url(&self, url: &str) -> Result<(), BrowserError> {
        let lowered = url.to_ascii_lowercase();
        if lowered.starts_with("data:") || lowered.starts_with("about:") {
            return Ok(());
        }
        let host = host_of(url)
            .ok_or_else(|| BrowserError::Protocol(format!("{url:?} is not an absolute URL")))?;
        if !self.allows_host(&host) {
            return Err(BrowserError::Protocol(format!(
                "the host {host:?} is not on the allowed list"
            )));
        }
        Ok(())
    }
}

fn which(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for directory in std::env::split_paths(&path) {
        let candidate = directory.join(program);
        if candidate.is_file() {
            return Some(candidate);
        }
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageInfo {
    pub target_id: String,
    pub url: String,
    pub title: String,
}

pub struct Browser {
    config: BrowserConfig,
    client: reqwest::Client,
}

impl Browser {
    pub fn new(config: BrowserConfig) -> Self {
        Self {
            config,
            client: reqwest::Client::new(),
        }
    }

    pub fn config(&self) -> &BrowserConfig {
        &self.config
    }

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

    pub async fn navigate(&self, target_id: &str, url: &str) -> Result<String, BrowserError> {
        self.config.check_url(url)?;
        self.command(target_id, "Page.navigate", json!({"url": url}))
            .await?;
        Ok(url.to_string())
    }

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
