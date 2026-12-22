//! Product endpoint defaults, loaded from `config/endpoints.json` at runtime.
//!
//! This is the single source of truth for the ports used by the backend, dev UI,
//! `SurrealDB`, Ollama and the other local services. Nothing is embedded at compile
//! time: the file is discovered at startup and cached. Built-in constants are used
//! only if no configuration file can be found.

use std::env;
use std::path::PathBuf;
use std::sync::OnceLock;

use serde::Deserialize;

/// Fallback values used only when `config/endpoints.json` is unavailable.
mod fallback {
    pub(super) const HOST: &str = "127.0.0.1";
    pub(super) const PHOENIX: u16 = 8181;
    pub(super) const DEV_UI: u16 = 3000;
    pub(super) const SURREAL: u16 = 8000;
    pub(super) const OLLAMA: u16 = 11434;
    pub(super) const LM_STUDIO: u16 = 1234;
    pub(super) const VLLM: u16 = 8000;
    pub(super) const PEER_HINTS: u16 = 8001;
    pub(super) const OTLP: u16 = 4318;
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
struct Endpoints {
    host: String,
    phoenix: u16,
    dev_ui: u16,
    surreal: u16,
    ollama: u16,
    lm_studio: u16,
    vllm: u16,
    peer_hints: u16,
    otlp: u16,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            host: fallback::HOST.to_string(),
            phoenix: fallback::PHOENIX,
            dev_ui: fallback::DEV_UI,
            surreal: fallback::SURREAL,
            ollama: fallback::OLLAMA,
            lm_studio: fallback::LM_STUDIO,
            vllm: fallback::VLLM,
            peer_hints: fallback::PEER_HINTS,
            otlp: fallback::OTLP,
        }
    }
}

static ENDPOINTS: OnceLock<Endpoints> = OnceLock::new();

/// Candidate enumeration is owned by `phoenix-config::discovery`; its
/// `Endpoints` policy encodes this resolver's original tier order verbatim.
/// The original builder is retained below as a test-only equivalence oracle.
fn config_path_candidates() -> Vec<PathBuf> {
    crate::discovery::candidates(&crate::discovery::policy_for(
        crate::discovery::DiscoveryKind::Endpoints,
    ))
}

#[cfg(test)]
fn legacy_config_path_candidates() -> Vec<PathBuf> {
    use std::path::Path;

    let mut paths = Vec::new();
    if let Ok(file) = env::var("PHOENIX_ENDPOINTS_FILE") {
        if !file.trim().is_empty() {
            paths.push(PathBuf::from(file));
        }
    }
    // Walk ancestors so the file is found from the repository root, a crate
    // directory or a nested workspace — the same discovery rule used by
    // `owner.rs`, `versions.rs` and the catalog loaders.
    if let Ok(cwd) = env::current_dir() {
        paths.extend(cwd.ancestors().map(|dir| dir.join("config/endpoints.json")));
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            paths.extend(dir.ancestors().map(|dir| dir.join("config/endpoints.json")));
        }
    }
    if let Ok(home) = env::var("PHOENIX_HOME") {
        if !home.trim().is_empty() {
            paths.push(Path::new(&home).join("config/endpoints.json"));
        }
    }
    if let Some(appdata) = env::var_os("APPDATA") {
        paths.push(Path::new(&appdata).join("phoenix/config/endpoints.json"));
    }
    if let Some(home) = env::var_os("HOME") {
        paths.push(Path::new(&home).join(".config/phoenix/endpoints.json"));
    }
    paths
}

fn apply_env_overrides(endpoints: &mut Endpoints) {
    fn override_port(name: &str, target: &mut u16) {
        if let Ok(raw) = env::var(name) {
            // Port 0 asks the OS for an ephemeral listener, which would make
            // every health probe and announce URL point at the wrong port.
            if let Ok(port) = raw.trim().parse::<u16>() {
                if port != 0 {
                    *target = port;
                }
            }
        }
    }
    if let Ok(host) = env::var("PHOENIX_HOST") {
        if !host.trim().is_empty() {
            endpoints.host = host.trim().to_string();
        }
    }
    override_port("PHOENIX_PORT", &mut endpoints.phoenix);
    override_port("PHOENIX_DEV_UI_PORT", &mut endpoints.dev_ui);
    override_port("SURREAL_PORT", &mut endpoints.surreal);
    override_port("OLLAMA_PORT", &mut endpoints.ollama);
    override_port("LM_STUDIO_PORT", &mut endpoints.lm_studio);
    override_port("VLLM_PORT", &mut endpoints.vllm);
    // Alias used by the remediation plan / PHOENIX_-prefixed configuration.
    override_port("PHOENIX_VLLM_PORT", &mut endpoints.vllm);
    override_port("PEER_HINTS_PORT", &mut endpoints.peer_hints);
    override_port("OTLP_PORT", &mut endpoints.otlp);
}

fn load() -> &'static Endpoints {
    ENDPOINTS.get_or_init(|| {
        let mut endpoints = config_path_candidates()
            .into_iter()
            .find(|path| path.is_file())
            .and_then(|path| match std::fs::read_to_string(&path) {
                Ok(raw) => match serde_json::from_str::<Endpoints>(&raw) {
                    Ok(parsed) => Some(parsed),
                    Err(error) => {
                        tracing::warn!(%error, path = %path.display(), "invalid endpoints config; using defaults");
                        None
                    }
                },
                Err(error) => {
                    tracing::warn!(%error, path = %path.display(), "could not read endpoints config; using defaults");
                    None
                }
            })
            .unwrap_or_default();
        apply_env_overrides(&mut endpoints);
        endpoints
    })
}

#[must_use]
pub fn host() -> &'static str {
    &load().host
}
#[must_use]
pub fn phoenix_port() -> u16 {
    load().phoenix
}
#[must_use]
pub fn dev_ui_port() -> u16 {
    load().dev_ui
}
#[must_use]
pub fn surreal_port() -> u16 {
    load().surreal
}
#[must_use]
pub fn ollama_port() -> u16 {
    load().ollama
}
#[must_use]
pub fn lm_studio_port() -> u16 {
    load().lm_studio
}
#[must_use]
pub fn vllm_port() -> u16 {
    load().vllm
}
#[must_use]
pub fn peer_hints_port() -> u16 {
    load().peer_hints
}
#[must_use]
pub fn otlp_port() -> u16 {
    load().otlp
}

#[must_use]
pub fn phoenix_base_url() -> String {
    format!("http://{}:{}", host(), phoenix_port())
}
#[must_use]
pub fn dev_ui_url() -> String {
    format!("http://{}:{}", host(), dev_ui_port())
}
#[must_use]
pub fn surreal_endpoint() -> String {
    format!("ws://{}:{}", host(), surreal_port())
}
#[must_use]
pub fn service_store_bind() -> String {
    format!("{}:{}", host(), surreal_port())
}
#[must_use]
pub fn ollama_base_url() -> String {
    format!("http://{}:{}", host(), ollama_port())
}
#[must_use]
pub fn lm_studio_base_url() -> String {
    format!("http://{}:{}", host(), lm_studio_port())
}
#[must_use]
pub fn vllm_base_url() -> String {
    format!("http://{}:{}", host(), vllm_port())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn fallback_values_match_the_product_defaults() {
        let defaults = Endpoints::default();
        assert_eq!(defaults.phoenix, 8181);
        assert_eq!(defaults.dev_ui, 3000);
        assert_eq!(defaults.surreal, 8000);
        assert_eq!(defaults.ollama, 11434);
    }

    #[test]
    fn derived_urls_use_the_configured_host_and_port() {
        let endpoints = Endpoints {
            host: "example.test".to_string(),
            phoenix: 9000,
            surreal: 9100,
            ollama: 9200,
            ..Endpoints::default()
        };
        assert_eq!(
            format!("http://{}:{}", endpoints.host, endpoints.phoenix),
            "http://example.test:9000"
        );
        assert_eq!(
            format!("ws://{}:{}", endpoints.host, endpoints.surreal),
            "ws://example.test:9100"
        );
        assert_eq!(
            format!("http://{}:{}", endpoints.host, endpoints.ollama),
            "http://example.test:9200"
        );
    }

    #[test]
    fn vllm_port_env_override_is_applied() {
        // Env vars are process-global and Rust tests run in parallel. `VLLM_PORT`
        // is not touched by any other test in this crate. The guard restores the
        // original value even on panic so the override cannot leak; note that a
        // lock here would only protect other tests that use the same guard.
        struct EnvGuard(Option<std::ffi::OsString>);
        impl Drop for EnvGuard {
            fn drop(&mut self) {
                match &self.0 {
                    Some(value) => env::set_var("VLLM_PORT", value),
                    None => env::remove_var("VLLM_PORT"),
                }
            }
        }

        let _guard = EnvGuard(env::var_os("VLLM_PORT"));
        env::set_var("VLLM_PORT", "18080");
        let mut endpoints = Endpoints::default();
        apply_env_overrides(&mut endpoints);
        assert_eq!(endpoints.vllm, 18_080);

        // A malformed override is ignored and the parsed fallback remains.
        env::set_var("VLLM_PORT", "not-a-port");
        let mut endpoints = Endpoints::default();
        apply_env_overrides(&mut endpoints);
        assert_eq!(endpoints.vllm, fallback::VLLM);
    }

    #[test]
    fn endpoints_config_is_discovered_from_an_ancestor_directory() {
        // Environment and cwd are process-global; the shared discovery lock
        // serialises this test with the other resolver equivalence tests.
        use crate::discovery::tests::{CwdGuard, EnvGuard, ENV_LOCK};

        let _guard = ENV_LOCK.lock().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::create_dir_all(root.join("config")).unwrap();
        let expected = root.join("config/endpoints.json");
        fs::write(&expected, "{}").unwrap();
        let nested = root.join("crates/kernel/phoenix-config");
        fs::create_dir_all(&nested).unwrap();

        let _env = EnvGuard::remove("PHOENIX_ENDPOINTS_FILE");
        let _cwd = CwdGuard::change_to(&nested);

        let candidates = config_path_candidates();
        assert!(
            candidates.iter().any(|candidate| candidate == &expected),
            "ancestor endpoints config must be a candidate"
        );
        assert_eq!(candidates, legacy_config_path_candidates());
        assert_eq!(
            crate::discovery::resolve(&crate::discovery::policy_for(
                crate::discovery::DiscoveryKind::Endpoints
            )),
            Some(expected)
        );
    }

    /// Explicit override and HOME tier parity with the pre-delegation builder.
    #[test]
    fn discovery_policy_matches_the_legacy_candidate_order() {
        use crate::discovery::tests::{EnvGuard, ENV_LOCK};

        let _guard = ENV_LOCK.lock().unwrap();
        let temp = tempfile::tempdir().unwrap();

        let env_file = temp.path().join("override-endpoints.json");
        fs::write(&env_file, "{}").expect("write override");
        let _env = EnvGuard::set([("PHOENIX_ENDPOINTS_FILE", env_file.as_os_str())]);
        assert_eq!(config_path_candidates(), legacy_config_path_candidates());
        assert_eq!(config_path_candidates().first(), Some(&env_file));

        // A missing override used to fall through to the other roots.
        let missing = temp.path().join("missing.json");
        let _env = EnvGuard::set([("PHOENIX_ENDPOINTS_FILE", missing.as_os_str())]);
        assert_eq!(config_path_candidates(), legacy_config_path_candidates());
    }

    #[test]
    fn a_zero_port_override_is_ignored() {
        struct EnvGuard(Option<std::ffi::OsString>);
        impl Drop for EnvGuard {
            fn drop(&mut self) {
                match &self.0 {
                    Some(value) => env::set_var("SURREAL_PORT", value),
                    None => env::remove_var("SURREAL_PORT"),
                }
            }
        }
        let _guard = EnvGuard(env::var_os("SURREAL_PORT"));
        env::set_var("SURREAL_PORT", "0");
        let mut endpoints = Endpoints::default();
        apply_env_overrides(&mut endpoints);
        assert_eq!(endpoints.surreal, fallback::SURREAL);
    }
}
