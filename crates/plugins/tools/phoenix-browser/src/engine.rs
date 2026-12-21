use std::path::PathBuf;
use std::process::Stdio;

use serde::{Deserialize, Serialize};

use crate::{BrowserConfig, BrowserError};

pub const OBSCURA_VERSION_DEFAULT: &str = crate::setup::OBSCURA_DEFAULT_VERSION;

/// How long a freshly spawned CDP endpoint gets to become ready.
pub const CDP_READY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    #[error("obscura is not installed and downloads are disabled (expected at {expected:?})")]
    NotInstalled { expected: PathBuf },
    #[error("PHOENIX_OBSCURA_BIN points at a missing file: {0:?}")]
    BinaryOverrideMissing(PathBuf),
    #[error("no release asset matched this platform: wanted {wanted}; available: {available}")]
    AssetNotFound { wanted: String, available: String },
    #[error("the downloaded archive was malformed: {0}")]
    ArchiveLayout(String),
    #[error("network error during setup: {0}")]
    Network(String),
    #[error("io error during setup: {0}")]
    Io(String),
}

impl From<SetupError> for BrowserError {
    fn from(error: SetupError) -> Self {
        BrowserError::Launch(error.to_string())
    }
}

/// Which driver owns a browser session. The default keeps the built-in CDP
/// client; the external backends are opt-in and never fall back to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BrowserBackend {
    #[default]
    ChromeCdp,
    AgentBrowser,
    Obscura,
}

impl BrowserBackend {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ChromeCdp => "chrome_cdp",
            Self::AgentBrowser => "agent_browser",
            Self::Obscura => "obscura",
        }
    }

    pub const fn all() -> [Self; 3] {
        [Self::ChromeCdp, Self::AgentBrowser, Self::Obscura]
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "chrome_cdp" | "chrome" | "cdp" => Some(Self::ChromeCdp),
            "agent_browser" | "agent-browser" => Some(Self::AgentBrowser),
            "obscura" => Some(Self::Obscura),
            _ => None,
        }
    }
}

/// Honest availability of one backend: installed and locatable, absent, or
/// present but unusable as configured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackendStatus {
    Available {
        path: PathBuf,
        version: Option<String>,
    },
    NotInstalled {
        binary: String,
    },
    NotConfigured {
        reason: String,
    },
}

impl BackendStatus {
    pub const fn state(&self) -> &'static str {
        match self {
            Self::Available { .. } => "available",
            Self::NotInstalled { .. } => "not_installed",
            Self::NotConfigured { .. } => "not_configured",
        }
    }

    pub fn path(&self) -> Option<&PathBuf> {
        match self {
            Self::Available { path, .. } => Some(path),
            _ => None,
        }
    }
}

/// A backend that resolved to a real binary. Constructing it is the only way
/// to reach an external backend, so a missing binary cannot silently become a
/// fallback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedBackend {
    pub backend: BrowserBackend,
    pub status: BackendStatus,
}

impl ResolvedBackend {
    pub fn path(&self) -> Option<&PathBuf> {
        self.status.path()
    }
}

/// The binary name used when the operator did not configure a path.
pub const AGENT_BROWSER_BINARY: &str = "agent-browser";

/// The binary name used when the operator did not configure a path.
pub const OBSCURA_BINARY: &str = "obscura";

/// Longest accepted engine name; engines are short identifiers, never URLs.
pub const MAX_ENGINE_NAME_BYTES: usize = 64;

fn configured_binary(config: &BrowserConfig, backend: BrowserBackend) -> Option<&str> {
    let configured = match backend {
        BrowserBackend::ChromeCdp => Some(config.binary.as_str()),
        BrowserBackend::AgentBrowser => config.agent_browser_binary.as_deref(),
        BrowserBackend::Obscura => config.obscura_binary.as_deref(),
    };
    configured.map(str::trim).filter(|value| !value.is_empty())
}

fn configured_status(configured: &str) -> BackendStatus {
    let path = PathBuf::from(configured);
    if path.is_file() {
        return BackendStatus::Available {
            path,
            version: None,
        };
    }
    let looks_like_path = configured.contains(['/', '\\']) || path.extension().is_some();
    if looks_like_path {
        return BackendStatus::NotConfigured {
            reason: format!(
                "the configured binary path is not a file: {}",
                path.display()
            ),
        };
    }
    match crate::which(configured) {
        Some(found) => BackendStatus::Available {
            path: found,
            version: None,
        },
        None => BackendStatus::NotInstalled {
            binary: configured.to_owned(),
        },
    }
}

/// Availability of one backend under the current settings. This never runs the
/// binary and never guesses a host or port.
pub fn backend_status(config: &BrowserConfig, backend: BrowserBackend) -> BackendStatus {
    if let Some(configured) = configured_binary(config, backend) {
        return configured_status(configured);
    }
    match backend {
        BrowserBackend::ChromeCdp => match config.detect_binary() {
            Some(path) => BackendStatus::Available {
                path,
                version: None,
            },
            None => BackendStatus::NotInstalled {
                binary: "chrome".to_owned(),
            },
        },
        BrowserBackend::AgentBrowser => match crate::which(AGENT_BROWSER_BINARY) {
            Some(path) => BackendStatus::Available {
                path,
                version: None,
            },
            None => BackendStatus::NotInstalled {
                binary: AGENT_BROWSER_BINARY.to_owned(),
            },
        },
        BrowserBackend::Obscura => match crate::which(OBSCURA_BINARY) {
            Some(path) => BackendStatus::Available {
                path,
                version: None,
            },
            None => BackendStatus::NotInstalled {
                binary: OBSCURA_BINARY.to_owned(),
            },
        },
    }
}

/// Resolve the binary for one backend or fail with a typed error naming it.
/// There is deliberately no fallback to another backend.
pub fn require_backend(
    config: &BrowserConfig,
    backend: BrowserBackend,
) -> Result<PathBuf, BrowserError> {
    match backend_status(config, backend) {
        BackendStatus::Available { path, .. } => Ok(path),
        BackendStatus::NotInstalled { binary } => Err(BrowserError::BackendUnavailable {
            backend: backend.as_str().to_owned(),
            binary,
        }),
        BackendStatus::NotConfigured { reason } => Err(BrowserError::BackendMisconfigured {
            backend: backend.as_str().to_owned(),
            reason,
        }),
    }
}

/// Resolve the configured default backend or fail with a typed error naming
/// the missing binary. There is deliberately no fallback to another backend.
pub fn resolve_backend(config: &BrowserConfig) -> Result<ResolvedBackend, BrowserError> {
    let backend = config.backend;
    let path = require_backend(config, backend)?;
    Ok(ResolvedBackend {
        backend,
        status: BackendStatus::Available {
            path,
            version: None,
        },
    })
}

/// The allowlist normalized the same way engine names are compared.
pub fn normalized_allowlist(config: &BrowserConfig) -> Vec<String> {
    let mut allowed: Vec<String> = config
        .engine_allowlist
        .iter()
        .map(|entry| entry.trim().to_ascii_lowercase())
        .filter(|entry| !entry.is_empty())
        .collect();
    allowed.sort();
    allowed.dedup();
    allowed
}

/// Validate a per-call engine request against the allowlist. `None` means the
/// backend's own default; an explicit engine is either allowed or refused.
pub fn select_engine(
    config: &BrowserConfig,
    requested: Option<&str>,
) -> Result<Option<String>, BrowserError> {
    let Some(raw) = requested.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    let engine = raw.to_ascii_lowercase();
    let valid = engine.len() <= MAX_ENGINE_NAME_BYTES
        && engine.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
        });
    if !valid {
        return Err(BrowserError::Protocol(format!(
            "the engine {raw:?} is not a valid engine name"
        )));
    }
    let allowed = normalized_allowlist(config);
    if !allowed.iter().any(|entry| entry == &engine) {
        return Err(BrowserError::EngineNotAllowed { engine, allowed });
    }
    Ok(Some(engine))
}

/// One capability row: what a backend is, whether it is the default, and its
/// honest state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackendCapability {
    pub backend: BrowserBackend,
    pub is_default: bool,
    pub status: BackendStatus,
    pub engines: Vec<String>,
}

impl BackendCapability {
    pub const fn state(&self) -> &'static str {
        self.status.state()
    }

    fn to_json(&self) -> serde_json::Value {
        let mut entry = serde_json::json!({
            "id": self.backend.as_str(),
            "default": self.is_default,
            "state": self.state(),
            "engines": self.engines,
        });
        match &self.status {
            BackendStatus::Available { path, version } => {
                entry["path"] = serde_json::json!(path.display().to_string());
                entry["version"] = serde_json::json!(version);
            }
            BackendStatus::NotInstalled { binary } => {
                entry["binary"] = serde_json::json!(binary);
            }
            BackendStatus::NotConfigured { reason } => {
                entry["reason"] = serde_json::json!(reason);
            }
        }
        entry
    }
}

/// The capability rows for every backend, including ones that are not the
/// default so a caller can choose an installed alternative.
pub fn capability_report(
    config: &BrowserConfig,
    catalog: &BrowserCatalog,
) -> Vec<BackendCapability> {
    BrowserBackend::all()
        .into_iter()
        .map(|backend| BackendCapability {
            backend,
            is_default: backend == config.backend,
            status: backend_status(config, backend),
            engines: catalog.engines(backend).to_vec(),
        })
        .collect()
}

/// A JSON capability report suitable for an API route or a tool result.
pub fn capability_report_json(config: &BrowserConfig) -> Result<serde_json::Value, BrowserError> {
    let catalog = BrowserCatalog::builtin()?;
    let backends: Vec<serde_json::Value> = capability_report(config, &catalog)
        .iter()
        .map(BackendCapability::to_json)
        .collect();
    Ok(serde_json::json!({
        "default_backend": config.backend.as_str(),
        "engine_allowlist": normalized_allowlist(config),
        "snapshot_limits": {
            "max_depth": config.snapshot_max_depth,
            "max_nodes": config.snapshot_max_nodes,
        },
        "idle_timeout_s": config.idle_timeout_s,
        "backends": backends,
    }))
}

/// The backend catalog shipped with the repository. It only names backends and
/// the engines they can drive; every operator setting stays in `BrowserConfig`.
pub const BROWSER_CATALOG_JSON: &str =
    include_str!("../../../../../config/catalogs/browser_models.json");

#[derive(Debug, Clone, Default, Deserialize)]
pub struct BrowserCatalog {
    #[serde(default)]
    pub backends: std::collections::BTreeMap<String, CatalogBackend>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct CatalogBackend {
    #[serde(default)]
    pub engines: Vec<String>,
    #[serde(default)]
    pub cdp: bool,
    #[serde(default)]
    pub external_cli: bool,
}

impl BrowserCatalog {
    pub fn parse(json_text: &str) -> Result<Self, BrowserError> {
        serde_json::from_str(json_text).map_err(|error| {
            BrowserError::Protocol(format!("the browser catalog is invalid: {error}"))
        })
    }

    pub fn builtin() -> Result<Self, BrowserError> {
        Self::parse(BROWSER_CATALOG_JSON)
    }

    pub fn descriptor(&self, backend: BrowserBackend) -> Option<&CatalogBackend> {
        self.backends.get(backend.as_str())
    }

    pub fn engines(&self, backend: BrowserBackend) -> &[String] {
        match self.backends.get(backend.as_str()) {
            Some(entry) => entry.engines.as_slice(),
            None => &[],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    #[default]
    Obscura,
    Chromium,
    HeadlessShell,
    Lightpanda,
    Remote,
    Auto,
}

impl Engine {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Obscura => "obscura",
            Self::Chromium => "chromium",
            Self::HeadlessShell => "chrome-headless-shell",
            Self::Lightpanda => "lightpanda",
            Self::Remote => "remote",
            Self::Auto => "auto",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_lowercase().as_str() {
            "obscura" => Some(Self::Obscura),
            "chromium" | "chrome" | "edge" | "brave" => Some(Self::Chromium),
            "chrome-headless-shell" | "headless-shell" | "headless_shell" => {
                Some(Self::HeadlessShell)
            }
            "lightpanda" => Some(Self::Lightpanda),
            "remote" => Some(Self::Remote),
            "auto" => Some(Self::Auto),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ObscuraVariant {
    #[default]
    Full,
    NoRender,
    Stealth,
    NoRenderStealth,
}

impl ObscuraVariant {
    pub fn asset_suffix(&self) -> &'static str {
        match self {
            Self::Full => "",
            Self::NoRender => "no-render",
            Self::Stealth => "stealth",
            Self::NoRenderStealth => "no-render-stealth",
        }
    }
}

#[derive(Debug, Clone)]
pub enum CdpDiscovery {
    Http { port: u16 },
    WebSocket { url: String },
    Remote { url: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchSpec {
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
    #[serde(default = "default_true")]
    pub allow_download: bool,
    #[serde(default)]
    pub allow_private_network: bool,
}

fn default_obscura_version() -> String {
    OBSCURA_VERSION_DEFAULT.to_owned()
}

fn default_headless_shell_version() -> String {
    "latest".to_owned()
}

fn default_lightpanda_version() -> String {
    crate::setup::LIGHTPANDA_DEFAULT_VERSION.to_owned()
}

fn default_true() -> bool {
    true
}

impl Default for LaunchSpec {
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
            allow_private_network: false,
        }
    }
}

pub struct LaunchedEngine {
    pub engine: Engine,
    pub discovery: CdpDiscovery,
    child: Option<tokio::process::Child>,
    profile_dir: Option<PathBuf>,
}

impl LaunchedEngine {
    pub fn pid(&mut self) -> Option<u32> {
        self.child.as_mut().and_then(|child| child.id())
    }
}

impl Drop for LaunchedEngine {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.start_kill();
        }
        if let Some(profile_dir) = self.profile_dir.take() {
            let _ = std::fs::remove_dir_all(profile_dir);
        }
    }
}

pub async fn resolve_obscura_binary(spec: &LaunchSpec) -> Result<PathBuf, SetupError> {
    let install_dir = if spec.install_dir.trim().is_empty() {
        crate::setup::default_install_dir()
    } else {
        PathBuf::from(spec.install_dir.trim())
    };
    if spec.allow_download {
        crate::setup::ensure_obscura(&install_dir, &spec.obscura_version, spec.obscura_variant)
            .await
    } else {
        let version = std::env::var("PHOENIX_OBSCURA_VERSION")
            .unwrap_or_else(|_| spec.obscura_version.clone());
        let binary = crate::setup::installed_binary(&install_dir, &version);
        if binary.is_file() {
            Ok(binary)
        } else if let Ok(path) = std::env::var("PHOENIX_OBSCURA_BIN") {
            let path = PathBuf::from(path);
            if path.is_file() {
                Ok(path)
            } else {
                Err(SetupError::BinaryOverrideMissing(path))
            }
        } else {
            Err(SetupError::NotInstalled { expected: binary })
        }
    }
}

pub async fn launch(
    spec: &LaunchSpec,
    debug_port: u16,
    headless: bool,
) -> Result<LaunchedEngine, BrowserError> {
    if !spec.remote_endpoint.trim().is_empty() {
        return Ok(LaunchedEngine {
            engine: Engine::Remote,
            discovery: CdpDiscovery::Remote {
                url: spec.remote_endpoint.trim().to_owned(),
            },
            child: None,
            profile_dir: None,
        });
    }
    match spec.engine {
        Engine::Obscura => launch_obscura(spec, debug_port).await,
        Engine::Chromium => launch_chromium(debug_port, headless).await,
        Engine::HeadlessShell => launch_headless_shell(spec, debug_port).await,
        Engine::Lightpanda => launch_lightpanda(spec, debug_port).await,
        Engine::Remote => Err(BrowserError::Launch(
            "the remote engine needs a remote_endpoint URL in the spec".into(),
        )),
        Engine::Auto => match launch_obscura(spec, debug_port).await {
            Ok(launched) => Ok(launched),
            Err(error) => {
                tracing::warn!(error = %error, "obscura launch failed; falling back to chromium");
                launch_chromium(debug_port, headless).await
            }
        },
    }
}

pub async fn launch_obscura(
    spec: &LaunchSpec,
    debug_port: u16,
) -> Result<LaunchedEngine, BrowserError> {
    let binary = resolve_obscura_binary(spec)
        .await
        .map_err(BrowserError::from)?;
    let mut command = tokio::process::Command::new(&binary);
    command
        .arg("serve")
        .arg("--port")
        .arg(debug_port.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if spec.allow_private_network {
        command.arg("--allow-private-network");
    }
    let child = command
        .spawn()
        .map_err(|error| BrowserError::Launch(format!("spawning {}: {error}", binary.display())))?;
    let discovery = CdpDiscovery::WebSocket {
        url: format!("ws://127.0.0.1:{debug_port}/devtools/browser"),
    };
    wait_for_websocket(&discovery, CDP_READY_TIMEOUT).await?;
    Ok(LaunchedEngine {
        engine: Engine::Obscura,
        discovery,
        child: Some(child),
        profile_dir: None,
    })
}

pub async fn launch_chromium(
    debug_port: u16,
    headless: bool,
) -> Result<LaunchedEngine, BrowserError> {
    let config = crate::BrowserConfig::default();
    let Some(binary) = config.detect_binary() else {
        return Err(BrowserError::NotAvailable);
    };
    launch_chromium_process(binary, Engine::Chromium, debug_port, headless).await
}

pub async fn launch_headless_shell(
    spec: &LaunchSpec,
    debug_port: u16,
) -> Result<LaunchedEngine, BrowserError> {
    let install_dir = engine_install_dir(&spec.install_dir, || {
        crate::setup::headless_shell_install_dir()
    });
    let version = std::env::var("PHOENIX_CHROME_HEADLESS_SHELL_VERSION")
        .unwrap_or_else(|_| spec.headless_shell_version.clone());
    let binary = crate::setup::ensure_chrome_headless_shell(&install_dir, &version)
        .await
        .map_err(BrowserError::from)?;
    launch_chromium_process(binary, Engine::HeadlessShell, debug_port, true).await
}

pub async fn launch_lightpanda(
    spec: &LaunchSpec,
    debug_port: u16,
) -> Result<LaunchedEngine, BrowserError> {
    let install_dir =
        engine_install_dir(&spec.install_dir, crate::setup::lightpanda_install_dir);
    let version = std::env::var("PHOENIX_LIGHTPANDA_VERSION")
        .unwrap_or_else(|_| spec.lightpanda_version.clone());
    let binary = crate::setup::ensure_lightpanda(&install_dir, &version)
        .await
        .map_err(BrowserError::from)?;
    let mut command = tokio::process::Command::new(&binary);
    command
        .arg("serve")
        .arg("--host")
        .arg("127.0.0.1")
        .arg("--port")
        .arg(debug_port.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let child = command
        .spawn()
        .map_err(|error| BrowserError::Launch(format!("spawning {}: {error}", binary.display())))?;
    let discovery = CdpDiscovery::WebSocket {
        url: format!("ws://127.0.0.1:{debug_port}"),
    };
    wait_for_websocket(&discovery, CDP_READY_TIMEOUT).await?;
    Ok(LaunchedEngine {
        engine: Engine::Lightpanda,
        discovery,
        child: Some(child),
        profile_dir: None,
    })
}

fn engine_install_dir(override_dir: &str, default_dir: impl FnOnce() -> PathBuf) -> PathBuf {
    if override_dir.trim().is_empty() {
        default_dir()
    } else {
        PathBuf::from(override_dir.trim())
    }
}

async fn launch_chromium_process(
    binary: PathBuf,
    engine: Engine,
    debug_port: u16,
    headless: bool,
) -> Result<LaunchedEngine, BrowserError> {
    let profile_dir = std::env::temp_dir().join(format!(
        "phoenix-browser-profile-{}",
        crate::generate_profile_id()
    ));
    std::fs::create_dir_all(&profile_dir)
        .map_err(|error| BrowserError::Launch(error.to_string()))?;
    let mut command = tokio::process::Command::new(&binary);
    command
        .arg(format!("--remote-debugging-port={debug_port}"))
        .arg(format!("--user-data-dir={}", profile_dir.display()))
        .arg("--no-first-run")
        .arg("--no-default-browser-check")
        .arg("--disable-background-networking");
    if headless {
        command.arg("--headless=new");
    }
    command
        .arg("about:blank")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let child = command
        .spawn()
        .map_err(|error| BrowserError::Launch(format!("spawning {}: {error}", binary.display())))?;
    let discovery = CdpDiscovery::Http { port: debug_port };
    wait_for_http(discovery.clone(), CDP_READY_TIMEOUT).await?;
    Ok(LaunchedEngine {
        engine,
        discovery,
        child: Some(child),
        profile_dir: Some(profile_dir),
    })
}

pub(crate) async fn wait_for_websocket(
    discovery: &CdpDiscovery,
    timeout: std::time::Duration,
) -> Result<(), BrowserError> {
    let CdpDiscovery::WebSocket { url } = discovery else {
        return Ok(());
    };
    let deadline = tokio::time::Instant::now() + timeout;
    let mut last_error = String::new();
    while tokio::time::Instant::now() < deadline {
        match tokio_tungstenite::connect_async(url).await {
            Ok((socket, _)) => {
                let mut socket = socket;
                let _ = futures_util::SinkExt::close(&mut socket).await;
                return Ok(());
            }
            Err(error) => last_error = error.to_string(),
        }
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }
    Err(BrowserError::Launch(format!(
        "the engine's CDP endpoint never became ready: {last_error}"
    )))
}

pub(crate) async fn wait_for_http(
    discovery: CdpDiscovery,
    timeout: std::time::Duration,
) -> Result<(), BrowserError> {
    let CdpDiscovery::Http { port } = discovery else {
        return Ok(());
    };
    let url = format!("http://127.0.0.1:{port}/json/version");
    let deadline = tokio::time::Instant::now() + timeout;
    let client = reqwest::Client::new();
    let mut last_error = String::new();
    while tokio::time::Instant::now() < deadline {
        match client.get(&url).send().await {
            Ok(response) if response.status().is_success() => return Ok(()),
            Ok(response) => last_error = format!("status {}", response.status()),
            Err(error) => last_error = error.to_string(),
        }
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }
    Err(BrowserError::Launch(format!(
        "the browser's DevTools endpoint never became ready: {last_error}"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BrowserConfig, BrowserSession};

    #[test]
    fn obscura_is_the_default_engine() {
        assert_eq!(Engine::default(), Engine::Obscura);
        assert_eq!(LaunchSpec::default().engine, Engine::Auto);
        assert!(LaunchSpec::default().allow_download);
        assert_eq!(LaunchSpec::default().obscura_version, "v0.2.5");
    }

    #[test]
    fn engine_parsing() {
        assert_eq!(Engine::parse("Obscura"), Some(Engine::Obscura));
        assert_eq!(Engine::parse("chrome"), Some(Engine::Chromium));
        assert_eq!(
            Engine::parse("chrome-headless-shell"),
            Some(Engine::HeadlessShell)
        );
        assert_eq!(Engine::parse("headless-shell"), Some(Engine::HeadlessShell));
        assert_eq!(Engine::parse("lightpanda"), Some(Engine::Lightpanda));
        assert_eq!(Engine::parse("remote"), Some(Engine::Remote));
        assert_eq!(Engine::parse("auto"), Some(Engine::Auto));
        assert_eq!(Engine::parse("firefox"), None);
    }

    #[test]
    fn a_remote_endpoint_launches_nothing_local() {
        let spec = LaunchSpec {
            remote_endpoint: "wss://browser.example/cdp".into(),
            ..LaunchSpec::default()
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let launched = rt
            .block_on(launch(&spec, 9333, true))
            .expect("remote launch");
        assert_eq!(launched.engine, Engine::Remote);
        match &launched.discovery {
            CdpDiscovery::Remote { url } => {
                assert_eq!(url, "wss://browser.example/cdp")
            }
            other => panic!("expected remote discovery, got {other:?}"),
        }
    }

    #[tokio::test]
    #[ignore = "downloads chrome-headless-shell (~15 MB) and launches it"]
    async fn headless_shell_download_launch_and_drive() {
        let config = BrowserConfig {
            engine: Engine::HeadlessShell,
            ..BrowserConfig::default()
        };
        let session = BrowserSession::launch(config)
            .await
            .expect("launch headless shell");
        assert_eq!(session.engine, Engine::HeadlessShell);
        let page = session
            .new_page("data:text/html,<h1 id=hi>hello cdp-complete</h1>")
            .await
            .expect("new page");
        assert!(session
            .wait_for(&page, "#hi", 5_000)
            .await
            .expect("wait_for"));
        let text = session.find(&page, "h1").await.expect("find");
        assert!(text.iter().any(|t| t.contains("hello cdp-complete")));
        session.shutdown().await;
    }

    #[tokio::test]
    #[ignore = "requires live internet access"]
    async fn live_internet_fetch_and_extract() {
        let session = BrowserSession::launch(BrowserConfig::default())
            .await
            .expect("launch default engine (obscura)");
        let mut page = session
            .new_page("https://example.com")
            .await
            .expect("open page");
        assert!(
            session
                .wait_for(&page, "body", 15_000)
                .await
                .expect("wait_for"),
            "the live page never rendered"
        );
        let content = session.content(&page).await.expect("extract live content");
        assert!(
            content.contains("documentation examples"),
            "unexpected live content: {content:?}"
        );
        let title = session
            .pages()
            .await
            .expect("list pages")
            .into_iter()
            .find(|open| open.target_id == page.target_id)
            .map(|open| open.title)
            .unwrap_or_default();
        assert!(
            title.contains("Example Domain"),
            "unexpected title: {title:?}"
        );
        let title = session
            .evaluate(
                &page,
                "fetch('https://example.com').then(r => r.text()).then(t => t.length)",
            )
            .await
            .expect("in-page fetch");
        assert!(
            title.get("value").is_some(),
            "in-page fetch returned {title:?}"
        );
        let _ = session
            .navigate(&mut page, "https://www.iana.org/help/example-domains")
            .await;
        session.shutdown().await;
    }

    #[tokio::test]
    #[ignore = "downloads a ~70 MB release and launches a real browser"]
    async fn obscura_download_launch_and_drive() {
        let session = BrowserSession::launch(BrowserConfig::default())
            .await
            .expect("launch obscura");
        assert_eq!(session.engine, Engine::Obscura);
        let mut page = session
            .new_page("data:text/html,<h1 id=hi>hello obscura</h1>")
            .await
            .expect("new page");
        let found = session
            .wait_for(&page, "#hi", 5_000)
            .await
            .expect("wait_for");
        assert!(found);
        let text = session.find(&page, "h1").await.expect("find");
        assert!(text.iter().any(|t| t.contains("hello obscura")));
        let navigated = session
            .navigate(&mut page, "data:text/html,<title>p2</title>")
            .await
            .expect("navigate");
        assert!(navigated.starts_with("data:"));
        session.shutdown().await;
    }

    #[test]
    fn a_configured_binary_file_resolves_to_that_backend() {
        let file = tempfile::NamedTempFile::new().expect("temp file");
        let config = BrowserConfig {
            backend: BrowserBackend::AgentBrowser,
            agent_browser_binary: Some(file.path().display().to_string()),
            ..BrowserConfig::default()
        };
        let resolved = resolve_backend(&config).expect("resolve the configured binary");
        assert_eq!(resolved.backend, BrowserBackend::AgentBrowser);
        assert!(matches!(resolved.status, BackendStatus::Available { .. }));
        assert_eq!(resolved.path().map(PathBuf::as_path), Some(file.path()));
    }

    #[test]
    fn a_missing_agent_browser_binary_is_a_typed_error_naming_it() {
        let name = "phoenix-missing-agent-browser-xyz";
        let config = BrowserConfig {
            backend: BrowserBackend::AgentBrowser,
            agent_browser_binary: Some(name.into()),
            ..BrowserConfig::default()
        };
        let error = resolve_backend(&config).expect_err("a missing binary must not fall back");
        assert!(matches!(
            &error,
            BrowserError::BackendUnavailable { backend, binary }
                if backend.as_str() == "agent_browser" && binary.as_str() == name
        ));
        assert!(error.to_string().contains(name));
    }

    #[test]
    fn a_configured_binary_path_that_is_not_a_file_is_misconfigured() {
        let missing = std::env::temp_dir().join("phoenix-no-such-binary.exe");
        let config = BrowserConfig {
            backend: BrowserBackend::Obscura,
            obscura_binary: Some(missing.display().to_string()),
            ..BrowserConfig::default()
        };
        let error = resolve_backend(&config).expect_err("a bad path must be a typed error");
        assert!(matches!(
            &error,
            BrowserError::BackendMisconfigured { backend, .. } if backend == "obscura"
        ));
        assert!(error.to_string().contains("phoenix-no-such-binary.exe"));
    }

    #[test]
    fn the_chrome_backend_reports_the_configured_binary() {
        let file = tempfile::NamedTempFile::new().expect("temp file");
        let config = BrowserConfig {
            binary: file.path().display().to_string(),
            ..BrowserConfig::default()
        };
        let status = backend_status(&config, BrowserBackend::ChromeCdp);
        assert_eq!(status.state(), "available");
        assert_eq!(status.path().map(PathBuf::as_path), Some(file.path()));
    }

    #[test]
    fn an_engine_outside_the_allowlist_is_refused() {
        let config = BrowserConfig::default();
        let allowed = select_engine(&config, Some("chrome")).expect("chrome is allowed");
        assert_eq!(allowed.as_deref(), Some("chrome"));
        let case_insensitive =
            select_engine(&config, Some(" Chrome ")).expect("engine names compare lowercase");
        assert_eq!(case_insensitive.as_deref(), Some("chrome"));
        let error = select_engine(&config, Some("firefox")).expect_err("firefox is not allowed");
        assert!(matches!(
            &error,
            BrowserError::EngineNotAllowed { engine, allowed }
                if engine == "firefox"
                    && allowed.len() == 1
                    && allowed.first().is_some_and(|entry| entry == "chrome")
        ));
        assert!(error.to_string().contains("firefox"));
    }

    #[test]
    fn an_empty_allowlist_refuses_every_engine_and_an_absent_request_is_none() {
        let config = BrowserConfig {
            engine_allowlist: vec!["  ".into()],
            ..BrowserConfig::default()
        };
        assert_eq!(select_engine(&config, None).expect("no request"), None);
        assert!(select_engine(&config, Some("chrome")).is_err());
    }

    #[test]
    fn a_malformed_engine_name_is_refused() {
        let config = BrowserConfig {
            engine_allowlist: vec!["../evil".into()],
            ..BrowserConfig::default()
        };
        let error = select_engine(&config, Some("../evil")).expect_err("not an engine name");
        assert!(matches!(error, BrowserError::Protocol(_)));
    }

    #[test]
    fn the_browser_catalog_names_every_backend() {
        let catalog = BrowserCatalog::builtin().expect("the shipped catalog parses");
        for backend in BrowserBackend::all() {
            assert!(
                catalog.descriptor(backend).is_some(),
                "the catalog is missing {backend:?}"
            );
            assert!(
                !catalog.engines(backend).is_empty(),
                "the catalog lists no engines for {backend:?}"
            );
        }
        assert!(catalog
            .engines(BrowserBackend::AgentBrowser)
            .iter()
            .any(|engine| engine == "obscura"));
        assert!(catalog
            .descriptor(BrowserBackend::Obscura)
            .is_some_and(|entry| entry.cdp));
        assert!(catalog
            .descriptor(BrowserBackend::AgentBrowser)
            .is_some_and(|entry| entry.external_cli));
    }

    #[test]
    fn a_malformed_catalog_is_a_typed_error() {
        let error = BrowserCatalog::parse("{not json").expect_err("must not parse");
        assert!(matches!(error, BrowserError::Protocol(_)));
    }

    #[test]
    fn the_capability_report_lists_each_backend_honestly() {
        let file = tempfile::NamedTempFile::new().expect("temp file");
        let config = BrowserConfig {
            agent_browser_binary: Some(file.path().display().to_string()),
            ..BrowserConfig::default()
        };
        let report = capability_report_json(&config).expect("report");
        assert_eq!(report["default_backend"], "chrome_cdp");
        assert_eq!(report["engine_allowlist"], serde_json::json!(["chrome"]));
        let backends = report["backends"].as_array().expect("backend rows");
        assert_eq!(backends.len(), BrowserBackend::all().len());
        let agent = backends
            .iter()
            .find(|entry| entry["id"] == "agent_browser")
            .expect("agent-browser row");
        assert_eq!(agent["state"], "available");
        assert_eq!(agent["default"], false);
        for entry in backends {
            let state = entry["state"].as_str().expect("state");
            assert!(
                ["available", "not_installed", "not_configured"].contains(&state),
                "unexpected state {state}"
            );
            if state == "available" {
                assert!(entry.get("path").is_some());
            }
        }
    }
}
