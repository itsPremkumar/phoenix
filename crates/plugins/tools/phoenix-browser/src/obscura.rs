//! The `obscura` engine backend: one-shot `fetch`/dump runs and a `serve` CDP
//! mode. Phoenix only ever signals the child it spawned itself, and that child
//! is killed on timeout, close or drop.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use tokio::process::{Child, Command};

use crate::agent_browser::{
    run_bounded_command, status_text, wrap_untrusted, DEFAULT_MAX_OUTPUT_BYTES,
};
use crate::engine::{
    require_backend, wait_for_websocket, BrowserBackend, CdpDiscovery, CDP_READY_TIMEOUT,
};
use crate::{BrowserConfig, BrowserError};

/// The loopback host a locally launched engine is probed on. The engine is
/// started with this bind address explicitly; it is never guessed.
pub const CDP_HOST: &str = "127.0.0.1";

const MAX_URL_BYTES: usize = 8 * 1024;
const MIN_NAVIGATION_TIMEOUT_S: u64 = 1;
const MAX_NAVIGATION_TIMEOUT_S: u64 = 600;

/// How the obscura backend is driven.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObscuraMode {
    /// One-shot `fetch --dump` runs.
    Fetch,
    /// A long-lived `serve` CDP endpoint on an explicit port.
    ServeCdp { port: u16 },
}

impl ObscuraMode {
    pub const fn port(self) -> Option<u16> {
        match self {
            Self::Fetch => None,
            Self::ServeCdp { port } => Some(port),
        }
    }
}

/// The supported `--dump` formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DumpMode {
    Html,
    Text,
    Markdown,
    Links,
}

impl DumpMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Html => "html",
            Self::Text => "text",
            Self::Markdown => "markdown",
            Self::Links => "links",
        }
    }
}

/// A CDP port must be explicit: 0 would let the engine choose a port Phoenix
/// cannot know, so it is refused instead of guessed.
pub fn validate_port(port: u16) -> Result<u16, BrowserError> {
    if port == 0 {
        return Err(BrowserError::BackendMisconfigured {
            backend: "obscura".to_owned(),
            reason: "the CDP port must be 1-65535; port 0 would be chosen by the engine and cannot be known".to_owned(),
        });
    }
    Ok(port)
}

/// Seconds for obscura's own navigation timeout, derived from Phoenix's
/// per-command deadline and clamped to obscura's accepted range.
pub fn navigation_timeout_seconds(command_timeout_ms: u64) -> u64 {
    command_timeout_ms
        .div_ceil(1_000)
        .clamp(MIN_NAVIGATION_TIMEOUT_S, MAX_NAVIGATION_TIMEOUT_S)
}

/// Build the `obscura fetch` arguments.
pub fn fetch_args(
    url: &str,
    dump: DumpMode,
    navigation_timeout_s: u64,
    allow_private_network: bool,
) -> Vec<String> {
    let mut args = vec![
        "fetch".to_owned(),
        url.to_owned(),
        "--dump".to_owned(),
        dump.as_str().to_owned(),
        "--timeout".to_owned(),
        navigation_timeout_s.to_string(),
        "--quiet".to_owned(),
    ];
    if allow_private_network {
        args.push("--allow-private-network".to_owned());
    }
    args
}

/// Build the `obscura serve` arguments. The host is loopback because Phoenix
/// launched the child locally; the port is always the explicit one.
pub fn serve_args(port: u16) -> Vec<String> {
    vec![
        "serve".to_owned(),
        "--host".to_owned(),
        CDP_HOST.to_owned(),
        "--port".to_owned(),
        port.to_string(),
        "--quiet".to_owned(),
    ]
}

/// A configured obscura backend. `serve` owns the child process it started.
#[derive(Debug)]
pub struct ObscuraAdapter {
    binary: PathBuf,
    config: BrowserConfig,
    mode: ObscuraMode,
    child: Option<Child>,
}

impl ObscuraAdapter {
    pub fn new(config: &BrowserConfig, mode: ObscuraMode) -> Result<Self, BrowserError> {
        if let Some(port) = mode.port() {
            validate_port(port)?;
        }
        let binary = require_backend(config, BrowserBackend::Obscura)?;
        Ok(Self {
            binary,
            config: config.clone(),
            mode,
            child: None,
        })
    }

    pub fn binary(&self) -> &Path {
        &self.binary
    }

    pub const fn mode(&self) -> ObscuraMode {
        self.mode
    }

    /// Fetch one URL and return its bounded dump wrapped as untrusted text.
    pub async fn fetch(&self, url: &str, dump: DumpMode) -> Result<String, BrowserError> {
        let url = url.trim();
        if url.is_empty() || url.len() > MAX_URL_BYTES {
            return Err(BrowserError::Protocol(format!(
                "`url` must contain 1 to {MAX_URL_BYTES} bytes"
            )));
        }
        self.config.check_url(url)?;
        let args = fetch_args(
            url,
            dump,
            navigation_timeout_seconds(self.config.command_timeout_ms),
            self.config.allow_private_network,
        );
        let output = run_bounded_command(
            &self.binary,
            &args,
            "fetch",
            self.config.backend_timeout(),
            DEFAULT_MAX_OUTPUT_BYTES,
        )
        .await?;
        if !output.status.success() {
            return Err(BrowserError::ProcessFailed {
                command: "fetch".to_owned(),
                status: status_text(output.status),
                stderr: output.stderr.trim().to_owned(),
            });
        }
        Ok(wrap_untrusted(output.stdout.trim_end()))
    }

    /// Start `obscura serve` and wait for its CDP endpoint. Returns the port.
    pub async fn serve(&mut self) -> Result<u16, BrowserError> {
        let ObscuraMode::ServeCdp { port } = self.mode else {
            return Err(BrowserError::BackendMisconfigured {
                backend: "obscura".to_owned(),
                reason: "the adapter is in fetch mode; serve needs ObscuraMode::ServeCdp"
                    .to_owned(),
            });
        };
        let port = validate_port(port)?;
        if self.child.is_some() {
            return Ok(port);
        }
        let mut command = Command::new(&self.binary);
        command
            .args(serve_args(port))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let child = command
            .spawn()
            .map_err(|error| BrowserError::ProcessStart {
                binary: self.binary.display().to_string(),
                reason: error.to_string(),
            })?;
        self.child = Some(child);
        let discovery = CdpDiscovery::WebSocket {
            url: format!("ws://{CDP_HOST}:{port}/devtools/browser"),
        };
        match wait_for_websocket(&discovery, CDP_READY_TIMEOUT).await {
            Ok(()) => Ok(port),
            Err(error) => {
                if let Err(close_error) = self.close().await {
                    tracing::debug!(error = %close_error, "the obscura child could not be closed after a readiness failure");
                }
                Err(error)
            }
        }
    }

    /// Kill and reap the served child. Safe to call twice.
    pub async fn close(&mut self) -> Result<(), BrowserError> {
        let Some(mut child) = self.child.take() else {
            return Ok(());
        };
        if let Err(error) = child.start_kill() {
            tracing::debug!(error = %error, "the obscura child could not be signalled");
        }
        child
            .wait()
            .await
            .map_err(|error| BrowserError::ProcessOutput {
                reason: error.to_string(),
            })?;
        Ok(())
    }
}

impl Drop for ObscuraAdapter {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            if let Err(error) = child.start_kill() {
                tracing::debug!(error = %error, "the obscura child could not be signalled on drop");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fetch_commands_carry_the_dump_mode_and_timeout() {
        assert_eq!(
            fetch_args("https://example.com", DumpMode::Text, 30, false),
            vec![
                "fetch",
                "https://example.com",
                "--dump",
                "text",
                "--timeout",
                "30",
                "--quiet"
            ]
        );
        assert_eq!(
            fetch_args("https://example.com", DumpMode::Markdown, 5, false),
            vec![
                "fetch",
                "https://example.com",
                "--dump",
                "markdown",
                "--timeout",
                "5",
                "--quiet"
            ]
        );
        assert!(fetch_args("https://example.com", DumpMode::Html, 30, true)
            .contains(&"--allow-private-network".to_owned()));
        assert!(
            !fetch_args("https://example.com", DumpMode::Html, 30, false)
                .contains(&"--allow-private-network".to_owned())
        );
    }

    #[test]
    fn serve_commands_bind_loopback_and_an_explicit_port() {
        assert_eq!(
            serve_args(9333),
            vec!["serve", "--host", "127.0.0.1", "--port", "9333", "--quiet"]
        );
    }

    #[test]
    fn port_zero_is_refused_instead_of_guessed() {
        assert_eq!(validate_port(9222).expect("a fixed port is valid"), 9222);
        let error = validate_port(0).expect_err("port 0 must be refused");
        assert!(matches!(error, BrowserError::BackendMisconfigured { .. }));
        assert!(error.to_string().contains("port 0"));
    }

    #[test]
    fn the_navigation_timeout_is_derived_and_clamped() {
        assert_eq!(navigation_timeout_seconds(30_000), 30);
        assert_eq!(navigation_timeout_seconds(0), 1);
        assert_eq!(navigation_timeout_seconds(1), 1);
        assert_eq!(navigation_timeout_seconds(u64::MAX), 600);
    }

    #[test]
    fn a_missing_obscura_binary_is_a_typed_error_naming_it() {
        let name = "phoenix-missing-obscura-xyz";
        let config = BrowserConfig {
            obscura_binary: Some(name.into()),
            ..BrowserConfig::default()
        };
        let error = ObscuraAdapter::new(&config, ObscuraMode::Fetch)
            .expect_err("a missing binary must not fall back");
        assert!(matches!(
            &error,
            BrowserError::BackendUnavailable { backend, binary }
                if backend.as_str() == "obscura" && binary.as_str() == name
        ));
        assert!(error.to_string().contains(name));
    }

    #[test]
    fn a_configured_obscura_binary_resolves() {
        let file = tempfile::NamedTempFile::new().expect("temp file");
        let config = BrowserConfig {
            obscura_binary: Some(file.path().display().to_string()),
            ..BrowserConfig::default()
        };
        let adapter = ObscuraAdapter::new(&config, ObscuraMode::ServeCdp { port: 9333 })
            .expect("the configured binary resolves");
        assert_eq!(adapter.binary(), file.path());
        assert_eq!(adapter.mode().port(), Some(9333));
    }

    #[tokio::test]
    async fn serving_in_fetch_mode_is_refused() {
        let file = tempfile::NamedTempFile::new().expect("temp file");
        let config = BrowserConfig {
            obscura_binary: Some(file.path().display().to_string()),
            ..BrowserConfig::default()
        };
        let mut adapter =
            ObscuraAdapter::new(&config, ObscuraMode::Fetch).expect("the binary resolves");
        let error = adapter.serve().await.expect_err("fetch mode cannot serve");
        assert!(matches!(error, BrowserError::BackendMisconfigured { .. }));
    }

    #[tokio::test]
    async fn live_obscura_serve_and_close() {
        if crate::which("obscura").is_none() {
            println!("UNRUN: obscura is not installed on this host");
            return;
        }
        let Some(port) = free_port() else {
            println!("UNRUN: no free loopback port for the obscura test");
            return;
        };
        let mut adapter =
            ObscuraAdapter::new(&BrowserConfig::default(), ObscuraMode::ServeCdp { port })
                .expect("obscura resolves when installed");
        let bound = adapter
            .serve()
            .await
            .expect("the CDP endpoint becomes ready");
        assert_eq!(bound, port);
        adapter.close().await.expect("close the served child");
    }

    fn free_port() -> Option<u16> {
        std::net::TcpListener::bind((CDP_HOST, 0))
            .and_then(|listener| listener.local_addr())
            .ok()
            .map(|address| address.port())
            .filter(|port| *port != 0)
    }
}
