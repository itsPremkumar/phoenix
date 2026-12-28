#![forbid(unsafe_code)]

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

use futures_util::{SinkExt, StreamExt};

pub mod agent_browser;
pub mod browser;
pub mod engine;
pub mod obscura;
pub mod plugin;
pub mod router;
pub mod session;
pub mod setup;

pub use agent_browser::{AgentBrowserSession, BrowserAction, SnapshotNode};
pub use engine::{
    backend_status, capability_report_json, resolve_backend, select_engine, BackendCapability,
    BackendStatus, BrowserBackend, BrowserCatalog, CdpDiscovery, Engine, LaunchSpec,
    LaunchedEngine, ObscuraVariant, ResolvedBackend, SetupError,
};
pub use obscura::{DumpMode, ObscuraAdapter, ObscuraMode};
pub use plugin::BrowserPlugin;
pub use session::{BackendSelection, BrowserSession, PageHandle};
pub use setup::{
    fetch_release, select_asset, CfTChannel, CfTDownload, CfTManifest, Release, ReleaseAsset,
    CHROME_FOR_TESTING_MANIFEST, LIGHTPANDA_DEFAULT_VERSION, LIGHTPANDA_REPO,
    OBSCURA_DEFAULT_VERSION, OBSCURA_REPO,
};

pub const DEFAULT_DEBUG_PORT: u16 = 9222;

pub const MAX_SCREENSHOT_BYTES: usize = 32 * 1024 * 1024;

pub const DEFAULT_COMMAND_TIMEOUT_MS: u64 = 30_000;

/// Engine names allowed per call when the operator has not configured an
/// allowlist. Only the built-in CDP engine is trusted by default.
pub const DEFAULT_ENGINE_ALLOWLIST: &[&str] = &["chrome"];

/// Default idle lifetime of an external backend session, in seconds.
pub const DEFAULT_IDLE_TIMEOUT_S: u64 = 300;

/// Default maximum accessibility-tree depth kept from a snapshot.
pub const DEFAULT_SNAPSHOT_MAX_DEPTH: u32 = 8;

/// Default maximum accessibility-tree nodes kept from a snapshot.
pub const DEFAULT_SNAPSHOT_MAX_NODES: u32 = 500;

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
    #[error("the {backend} browser backend is not installed: `{binary}` was not found")]
    BackendUnavailable { backend: String, binary: String },
    #[error("the {backend} browser backend is misconfigured: {reason}")]
    BackendMisconfigured { backend: String, reason: String },
    #[error("the engine `{engine}` is not allowed; allowed engines: {allowed:?}")]
    EngineNotAllowed {
        engine: String,
        allowed: Vec<String>,
    },
    #[error("the `{binary}` backend process could not be started: {reason}")]
    ProcessStart { binary: String, reason: String },
    #[error("the `{command}` backend command timed out after {timeout_ms} ms")]
    BackendTimeout { command: String, timeout_ms: u64 },
    #[error("the `{command}` backend command failed with status {status}: {stderr}")]
    ProcessFailed {
        command: String,
        status: String,
        stderr: String,
    },
    #[error("reading the backend's output failed: {reason}")]
    ProcessOutput { reason: String },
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
    /// Which backend drives the browser: the built-in CDP client, the
    /// external `agent-browser` CLI, or the external `obscura` engine.
    #[serde(default)]
    pub backend: BrowserBackend,
    /// Engine names the agent may select per call. Empty refuses every
    /// explicit engine instead of silently falling back to a default.
    #[serde(default = "default_engine_allowlist")]
    pub engine_allowlist: Vec<String>,
    /// Path or PATH name of the `agent-browser` binary. Unset means the
    /// backend is detected on PATH by its default name.
    #[serde(default)]
    pub agent_browser_binary: Option<String>,
    /// Path or PATH name of the `obscura` binary. Unset means the backend is
    /// detected on PATH by its default name.
    #[serde(default)]
    pub obscura_binary: Option<String>,
    /// How long an idle external backend session may live before it is
    /// closed. Zero disables the idle timeout.
    #[serde(default = "default_idle_timeout_s")]
    pub idle_timeout_s: u64,
    /// Maximum accessibility-tree depth kept from a snapshot.
    #[serde(default = "default_snapshot_max_depth")]
    pub snapshot_max_depth: u32,
    /// Maximum accessibility-tree nodes kept from a snapshot.
    #[serde(default = "default_snapshot_max_nodes")]
    pub snapshot_max_nodes: u32,
    /// Whether the external engine may reach loopback/private addresses.
    #[serde(default)]
    pub allow_private_network: bool,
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

fn default_engine_allowlist() -> Vec<String> {
    DEFAULT_ENGINE_ALLOWLIST
        .iter()
        .map(|engine| (*engine).to_owned())
        .collect()
}

fn default_idle_timeout_s() -> u64 {
    DEFAULT_IDLE_TIMEOUT_S
}

fn default_snapshot_max_depth() -> u32 {
    DEFAULT_SNAPSHOT_MAX_DEPTH
}

fn default_snapshot_max_nodes() -> u32 {
    DEFAULT_SNAPSHOT_MAX_NODES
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
            backend: BrowserBackend::default(),
            engine_allowlist: default_engine_allowlist(),
            agent_browser_binary: None,
            obscura_binary: None,
            idle_timeout_s: DEFAULT_IDLE_TIMEOUT_S,
            snapshot_max_depth: DEFAULT_SNAPSHOT_MAX_DEPTH,
            snapshot_max_nodes: DEFAULT_SNAPSHOT_MAX_NODES,
            allow_private_network: false,
        }
    }
}

impl BrowserConfig {
    /// The bounded deadline for a single external-backend command.
    pub fn backend_timeout(&self) -> std::time::Duration {
        std::time::Duration::from_millis(self.command_timeout_ms.clamp(1_000, 600_000))
    }

    /// The idle timeout, or `None` when idle expiry is disabled.
    pub fn idle_timeout(&self) -> Option<std::time::Duration> {
        (self.idle_timeout_s > 0).then(|| std::time::Duration::from_secs(self.idle_timeout_s))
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

pub(crate) fn which(program: &str) -> Option<PathBuf> {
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

pub(crate) type CdpWsStream =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

pub(crate) async fn send_cdp_request(
    socket: &mut CdpWsStream,
    id: u64,
    command: &Value,
    timeout_ms: u64,
) -> Result<Value, BrowserError> {
    socket
        .send(Message::Text(command.to_string().into()))
        .await
        .map_err(|error| BrowserError::Unreachable(error.to_string()))?;

    let deadline = tokio::time::Duration::from_millis(timeout_ms);
    tokio::time::timeout(deadline, async {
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
            if payload.get("id").and_then(Value::as_u64) != Some(id) {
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
    .map_err(|_| BrowserError::Timeout)?
}

pub(crate) fn page_info_from_target(target: &Value, id_key: &str) -> PageInfo {
    PageInfo {
        target_id: target
            .get(id_key)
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
    }
}

pub(crate) fn decode_screenshot_response(result: &Value) -> Result<Vec<u8>, BrowserError> {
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

pub(crate) fn click_expression(selector: &str) -> String {
    format!(
        "(() => {{ const element = document.querySelector({}); if (!element) return false; \
         element.click(); return true; }})()",
        serde_json::to_string(selector).unwrap_or_default()
    )
}

pub(crate) fn type_text_expression(selector: &str, text: &str) -> String {
    format!(
        "(() => {{ const element = document.querySelector({}); if (!element) return false; \
         element.focus(); element.value = {}; element.dispatchEvent(new Event('input', \
         {{bubbles: true}})); return true; }})()",
        serde_json::to_string(selector).unwrap_or_default(),
        serde_json::to_string(text).unwrap_or_default()
    )
}

pub(crate) fn find_expression(selector: &str) -> String {
    format!(
        "Array.from(document.querySelectorAll({})).map(element => \
         (element.innerText || element.textContent || '').trim()).filter(Boolean)",
        serde_json::to_string(selector).unwrap_or_default()
    )
}

pub(crate) fn exists_expression(selector: &str) -> String {
    format!(
        "!!document.querySelector({})",
        serde_json::to_string(selector).unwrap_or_default()
    )
}

pub(crate) fn eval_bool(result: &Value) -> bool {
    result
        .get("value")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

pub(crate) fn eval_string_list(result: &Value) -> Vec<String> {
    result
        .get("value")
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn eval_inner_text(result: &Value) -> String {
    result
        .get("result")
        .and_then(|value| value.get("value"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

pub(crate) async fn wait_for_expression<F, Fut>(
    timeout_ms: u64,
    mut check: F,
) -> Result<bool, BrowserError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<Value, BrowserError>>,
{
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
    while std::time::Instant::now() < deadline {
        let result = check().await?;
        if eval_bool(&result) {
            return Ok(true);
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
    Ok(false)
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

    async fn target_list(&self) -> Result<Value, BrowserError> {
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
        response
            .json()
            .await
            .map_err(|error| BrowserError::Protocol(error.to_string()))
    }

    pub async fn pages(&self) -> Result<Vec<PageInfo>, BrowserError> {
        let payload = self.target_list().await?;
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
            .map(|target| page_info_from_target(target, "id"))
            .collect();
        Ok(pages)
    }

    pub async fn endpoint(&self, target_id: &str) -> Result<String, BrowserError> {
        let payload = self.target_list().await?;
        payload
            .as_array()
            .and_then(|targets| {
                targets
                    .iter()
                    .find(|target| target.get("id").and_then(Value::as_str) == Some(target_id))
            })
            .and_then(|target| target.get("webSocketDebuggerUrl"))
            .and_then(Value::as_str)
            .map(str::to_string)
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
        let result =
            send_cdp_request(&mut socket, 1, &command, self.config.command_timeout_ms).await;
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
        Ok(eval_inner_text(&result))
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
        decode_screenshot_response(&result)
    }

    pub async fn click(&self, target_id: &str, selector: &str) -> Result<bool, BrowserError> {
        let result = self
            .evaluate(target_id, &click_expression(selector))
            .await?;
        Ok(eval_bool(&result))
    }

    pub async fn type_text(
        &self,
        target_id: &str,
        selector: &str,
        text: &str,
    ) -> Result<bool, BrowserError> {
        let result = self
            .evaluate(target_id, &type_text_expression(selector, text))
            .await?;
        Ok(eval_bool(&result))
    }

    pub async fn find(&self, target_id: &str, selector: &str) -> Result<Vec<String>, BrowserError> {
        let result = self.evaluate(target_id, &find_expression(selector)).await?;
        Ok(eval_string_list(&result))
    }

    pub async fn wait_for(
        &self,
        target_id: &str,
        selector: &str,
        timeout_ms: u64,
    ) -> Result<bool, BrowserError> {
        let expression = exists_expression(selector);
        wait_for_expression(timeout_ms, || self.evaluate(target_id, &expression)).await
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
        let config = BrowserConfig {
            allowed_hosts: vec!["example.com".into(), "*.internal".into()],
            ..BrowserConfig::default()
        };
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

    #[test]
    fn browser_backend_defaults_to_chrome_and_parses_overrides() {
        let defaults = BrowserConfig::default();
        assert_eq!(defaults.backend, BrowserBackend::ChromeCdp);
        assert_eq!(defaults.engine_allowlist, vec!["chrome".to_owned()]);
        assert_eq!(defaults.agent_browser_binary, None);
        assert_eq!(defaults.obscura_binary, None);
        assert_eq!(defaults.idle_timeout_s, DEFAULT_IDLE_TIMEOUT_S);
        assert_eq!(defaults.snapshot_max_depth, DEFAULT_SNAPSHOT_MAX_DEPTH);
        assert_eq!(defaults.snapshot_max_nodes, DEFAULT_SNAPSHOT_MAX_NODES);
        assert!(!defaults.allow_private_network);

        let parsed: BrowserConfig = serde_json::from_value(json!({
            "binary": "",
            "headless": true,
            "debug_port": 9333,
            "command_timeout_ms": 5000,
            "allowed_hosts": [],
            "backend": "agent_browser",
            "engine_allowlist": ["chrome", "obscura"],
            "agent_browser_binary": "C:/tools/agent-browser.exe",
            "obscura_binary": "obscura",
            "idle_timeout_s": 60,
            "snapshot_max_depth": 4,
            "snapshot_max_nodes": 120,
            "allow_private_network": true
        }))
        .expect("the backend settings parse from plugin settings");
        assert_eq!(parsed.backend, BrowserBackend::AgentBrowser);
        assert_eq!(parsed.engine_allowlist, vec!["chrome", "obscura"]);
        assert_eq!(
            parsed.agent_browser_binary.as_deref(),
            Some("C:/tools/agent-browser.exe")
        );
        assert_eq!(parsed.obscura_binary.as_deref(), Some("obscura"));
        assert_eq!(parsed.idle_timeout_s, 60);
        assert_eq!(parsed.snapshot_max_depth, 4);
        assert_eq!(parsed.snapshot_max_nodes, 120);
        assert!(parsed.allow_private_network);
    }

    #[test]
    fn every_backend_name_round_trips_through_serde() {
        for (backend, name) in [
            (BrowserBackend::ChromeCdp, "chrome_cdp"),
            (BrowserBackend::AgentBrowser, "agent_browser"),
            (BrowserBackend::Obscura, "obscura"),
        ] {
            let encoded = serde_json::to_value(backend).expect("serialize");
            assert_eq!(encoded, json!(name));
            assert_eq!(BrowserBackend::parse(name), Some(backend));
            let decoded: BrowserBackend = serde_json::from_value(json!(name)).expect("parse");
            assert_eq!(decoded, backend);
        }
        assert_eq!(BrowserBackend::parse("firefox"), None);
    }

    #[test]
    fn the_backend_timeout_is_clamped_and_never_zero() {
        let zero = BrowserConfig {
            command_timeout_ms: 0,
            ..BrowserConfig::default()
        };
        assert_eq!(zero.backend_timeout().as_millis(), 1_000);
        let ten_seconds = BrowserConfig {
            command_timeout_ms: 10_000,
            ..BrowserConfig::default()
        };
        assert_eq!(ten_seconds.backend_timeout().as_millis(), 10_000);
        let huge = BrowserConfig {
            command_timeout_ms: u64::MAX,
            ..BrowserConfig::default()
        };
        assert_eq!(huge.backend_timeout().as_millis(), 600_000);
    }

    #[test]
    fn the_idle_timeout_can_be_disabled() {
        let config = BrowserConfig::default();
        assert_eq!(
            config.idle_timeout(),
            Some(std::time::Duration::from_secs(300))
        );
        let disabled = BrowserConfig {
            idle_timeout_s: 0,
            ..BrowserConfig::default()
        };
        assert_eq!(disabled.idle_timeout(), None);
    }
}
