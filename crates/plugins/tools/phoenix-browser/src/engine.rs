use std::path::PathBuf;
use std::process::Stdio;

use serde::{Deserialize, Serialize};

use crate::BrowserError;

pub const OBSCURA_VERSION_DEFAULT: &str = crate::setup::OBSCURA_DEFAULT_VERSION;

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
    wait_for_websocket(&discovery).await?;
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
        engine_install_dir(&spec.install_dir, || crate::setup::lightpanda_install_dir());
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
    wait_for_websocket(&discovery).await?;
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
    wait_for_http(discovery.clone()).await?;
    Ok(LaunchedEngine {
        engine,
        discovery,
        child: Some(child),
        profile_dir: Some(profile_dir),
    })
}

async fn wait_for_websocket(discovery: &CdpDiscovery) -> Result<(), BrowserError> {
    let CdpDiscovery::WebSocket { url } = discovery else {
        return Ok(());
    };
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(15);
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

async fn wait_for_http(discovery: CdpDiscovery) -> Result<(), BrowserError> {
    let CdpDiscovery::Http { port } = discovery else {
        return Ok(());
    };
    let url = format!("http://127.0.0.1:{port}/json/version");
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(15);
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
}
