//! Tool versions loaded from `config/versions.json`.
//!
//! This is the single source of truth for the `SurrealDB` sidecar version and
//! for the CI toolchain pins. An explicit `PHOENIX_*_VERSION` variable wins;
//! the built-in constants are last-resort fallbacks for installs that ship
//! without the config directory.

use std::env;
use std::path::PathBuf;
use std::sync::OnceLock;

use serde::Deserialize;

mod fallback {
    // Generated at compile time from `config/versions.json` (the single pin
    // authority) by `build.rs`; never edit by hand.
    include!(concat!(env!("OUT_DIR"), "/versions_generated.rs"));
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
struct Versions {
    node: String,
    rust: String,
    bun: String,
    surrealdb: String,
}

impl Default for Versions {
    fn default() -> Self {
        Self {
            node: fallback::NODE.to_string(),
            rust: fallback::RUST.to_string(),
            bun: fallback::BUN.to_string(),
            surrealdb: fallback::SURREALDB.to_string(),
        }
    }
}

static VERSIONS: OnceLock<Versions> = OnceLock::new();

/// The candidate sequence is now owned by `phoenix-config::discovery`; the
/// policy encodes exactly the order this function used before the delegation.
/// The original body is kept below, under `#[cfg(test)]`, as the equivalence
/// oracle. `load()` still performs its own `.find(is_file)`, so resolution is
/// byte-for-byte identical.
fn config_path_candidates() -> Vec<PathBuf> {
    crate::discovery::candidates(&crate::discovery::policy_for(
        crate::discovery::DiscoveryKind::Versions,
    ))
}

#[cfg(test)]
fn legacy_config_path_candidates() -> Vec<PathBuf> {
    use std::path::Path;

    let mut paths = Vec::new();
    if let Ok(file) = env::var("PHOENIX_VERSIONS_FILE") {
        if !file.trim().is_empty() {
            paths.push(PathBuf::from(file));
        }
    }
    let mut directory = env::current_dir().ok();
    while let Some(current) = directory {
        paths.push(current.join("config").join("versions.json"));
        directory = current.parent().map(Path::to_path_buf);
    }
    if let Ok(home) = env::var("PHOENIX_HOME") {
        if !home.trim().is_empty() {
            paths.push(Path::new(&home).join("config/versions.json"));
        }
    }
    if let Some(appdata) = env::var_os("APPDATA") {
        paths.push(Path::new(&appdata).join("phoenix/config/versions.json"));
    }
    if let Some(home) = env::var_os("HOME") {
        paths.push(Path::new(&home).join(".config/phoenix/versions.json"));
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            paths.push(dir.join("config/versions.json"));
        }
    }
    paths
}

fn apply_env_overrides(versions: &mut Versions) {
    fn override_version(name: &str, target: &mut String) {
        if let Ok(raw) = env::var(name) {
            if !raw.trim().is_empty() {
                *target = raw.trim().to_string();
            }
        }
    }
    override_version("PHOENIX_NODE_VERSION", &mut versions.node);
    override_version("PHOENIX_RUST_VERSION", &mut versions.rust);
    override_version("PHOENIX_BUN_VERSION", &mut versions.bun);
    override_version("PHOENIX_SURREALDB_VERSION", &mut versions.surrealdb);
}

fn load() -> &'static Versions {
    VERSIONS.get_or_init(|| {
        let mut versions = config_path_candidates()
            .into_iter()
            .find(|path| path.is_file())
            .and_then(|path| match std::fs::read_to_string(&path) {
                Ok(raw) => match serde_json::from_str::<Versions>(&raw) {
                    Ok(parsed) => Some(parsed),
                    Err(error) => {
                        tracing::warn!(%error, path = %path.display(), "invalid versions config; using defaults");
                        None
                    }
                },
                Err(error) => {
                    tracing::warn!(%error, path = %path.display(), "could not read versions config; using defaults");
                    None
                }
            })
            .unwrap_or_default();
        apply_env_overrides(&mut versions);
        versions
    })
}

#[must_use]
pub fn node() -> &'static str {
    &load().node
}
#[must_use]
pub fn rust() -> &'static str {
    &load().rust
}
#[must_use]
pub fn bun() -> &'static str {
    &load().bun
}
#[must_use]
pub fn surrealdb() -> &'static str {
    &load().surrealdb
}

/// Explicit aliases so call sites read naturally.
#[must_use]
pub fn node_version() -> &'static str {
    node()
}
#[must_use]
pub fn rust_version() -> &'static str {
    rust()
}
#[must_use]
pub fn bun_version() -> &'static str {
    bun()
}
#[must_use]
pub fn surrealdb_version() -> &'static str {
    surrealdb()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_versions_are_non_empty() {
        let versions = Versions::default();
        for value in [
            versions.node.as_str(),
            versions.rust.as_str(),
            versions.bun.as_str(),
            versions.surrealdb.as_str(),
        ] {
            assert_ne!(value, "");
            assert!(value.bytes().all(|b| b.is_ascii_digit() || b == b'.'));
        }
    }

    /// The policy must enumerate exactly the paths the pre-W2 resolver did,
    /// in the same order, both with and without an env override.
    #[test]
    fn discovery_policy_matches_the_legacy_candidate_order() {
        use crate::discovery::tests::{CwdGuard, EnvGuard, ENV_LOCK};
        use std::fs;

        let _guard = ENV_LOCK.lock().unwrap();
        let temp = tempfile::tempdir().expect("create temp dir");

        let env_file = temp.path().join("override-versions.json");
        fs::write(&env_file, "{}").expect("write override");
        let env_guard = EnvGuard::set([("PHOENIX_VERSIONS_FILE", env_file.as_os_str())]);
        assert_eq!(config_path_candidates(), legacy_config_path_candidates());
        assert_eq!(config_path_candidates().first(), Some(&env_file));
        drop(env_guard);

        let _env = EnvGuard::remove("PHOENIX_VERSIONS_FILE");
        let root = temp.path();
        fs::create_dir_all(root.join("config")).expect("create config dir");
        let expected = root.join("config/versions.json");
        fs::write(&expected, "{}").expect("write cwd config");
        let nested = root.join("crates/kernel/phoenix-config");
        fs::create_dir_all(&nested).expect("create nested dir");
        let _cwd = CwdGuard::change_to(&nested);
        assert_eq!(config_path_candidates(), legacy_config_path_candidates());
        assert_eq!(
            crate::discovery::resolve(&crate::discovery::policy_for(
                crate::discovery::DiscoveryKind::Versions
            )),
            Some(expected)
        );
    }

    /// `config/versions.json` is the source of truth; `rust-toolchain.toml`
    /// pins that exact version with the target suffix, Cargo.toml records
    /// only an MSRV floor that must never exceed the pin, and the `SurrealDB`
    /// workspace dependency must equal the `SurrealDB` pin.
    #[test]
    fn toolchain_pins_agree() {
        use std::fs;

        fn version_tuple(value: &str) -> Option<(u64, u64, u64)> {
            let mut parts = value.split('.');
            let major = parts.next()?.parse().ok()?;
            let minor = parts.next()?.parse().ok()?;
            let patch = match parts.next() {
                Some(part) => part.parse().ok()?,
                None => 0,
            };
            Some((major, minor, patch))
        }

        let crate_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        // crates/kernel/phoenix-config -> workspace root.
        let workspace = crate_dir.join("../../..");

        let versions_text = fs::read_to_string(workspace.join("config/versions.json"))
            .expect("read config/versions.json");
        let versions: serde_json::Value =
            serde_json::from_str(&versions_text).expect("parse config/versions.json");
        let bun = versions["bun"].as_str().expect("versions.json bun");
        assert_eq!(
            bun,
            fallback::BUN,
            "Bun fallback drifted from config/versions.json"
        );
        let node = versions["node"].as_str().expect("versions.json node");
        assert_eq!(
            node,
            fallback::NODE,
            "Node fallback drifted from config/versions.json"
        );
        let rust = versions["rust"].as_str().expect("versions.json rust");
        assert_eq!(
            rust,
            fallback::RUST,
            "versions.rs fallback drifted from config/versions.json"
        );
        let surrealdb = versions["surrealdb"]
            .as_str()
            .expect("versions.json surrealdb");
        assert_eq!(
            surrealdb,
            fallback::SURREALDB,
            "SurrealDB fallback drifted from config/versions.json"
        );

        let toolchain_text = fs::read_to_string(workspace.join("rust-toolchain.toml"))
            .expect("read rust-toolchain.toml");
        let toolchain: toml::Value =
            toml::from_str(&toolchain_text).expect("parse rust-toolchain.toml");
        let channel = toolchain
            .get("toolchain")
            .and_then(|section| section.get("channel"))
            .and_then(toml::Value::as_str)
            .expect("toolchain.channel");
        assert_eq!(
            channel, rust,
            "rust-toolchain.toml must pin exactly the config/versions.json rust version (rustup chooses the host target)"
        );

        let manifest_text =
            fs::read_to_string(workspace.join("Cargo.toml")).expect("read root Cargo.toml");
        let manifest: toml::Value = toml::from_str(&manifest_text).expect("parse root Cargo.toml");
        let floor = manifest
            .get("workspace")
            .and_then(|section| section.get("package"))
            .and_then(|section| section.get("rust-version"))
            .and_then(toml::Value::as_str)
            .expect("workspace.package.rust-version");
        assert!(
            version_tuple(floor) <= version_tuple(rust),
            "MSRV floor {floor} must not exceed the pinned toolchain {rust}"
        );
        assert!(
            version_tuple(floor).is_some(),
            "MSRV floor must be a version"
        );

        let surreal_pin = manifest
            .get("workspace")
            .and_then(|section| section.get("dependencies"))
            .and_then(|section| section.get("surrealdb"))
            .and_then(|entry| entry.get("version"))
            .and_then(toml::Value::as_str)
            .expect("workspace.dependencies.surrealdb.version");
        assert_eq!(
            surreal_pin,
            format!("={surrealdb}"),
            "Cargo.toml surrealdb pin must match config/versions.json"
        );
    }

    #[test]
    fn environment_overrides_win_over_the_config_file() {
        struct EnvGuard(Option<std::ffi::OsString>);
        impl Drop for EnvGuard {
            fn drop(&mut self) {
                match &self.0 {
                    Some(value) => env::set_var("PHOENIX_SURREALDB_VERSION", value),
                    None => env::remove_var("PHOENIX_SURREALDB_VERSION"),
                }
            }
        }
        let _guard = EnvGuard(env::var_os("PHOENIX_SURREALDB_VERSION"));
        env::set_var("PHOENIX_SURREALDB_VERSION", "9.9.9-test");
        let mut versions = Versions::default();
        apply_env_overrides(&mut versions);
        assert_eq!(versions.surrealdb, "9.9.9-test");
    }
}
