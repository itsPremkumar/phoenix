//! Deterministic file-discovery policies for the config resolvers.
//!
//! The individual resolvers (`versions.rs`, `owner.rs`, `ports.rs` and
//! `phoenix-core::redact`) each carry their own copy of "look in an
//! env-provided file, then walk some roots, then fall back". This module
//! describes that search as data. `versions.rs`, `owner.rs` and `ports.rs`
//! now enumerate their candidate paths through [`candidates`]; the
//! `phoenix-core::redact` loader cannot depend on this crate (it sits below
//! `phoenix-config` in the dependency graph), so its policy is characterised
//! by equivalence tests here instead.
//!
//! [`candidates`] walks [`DiscoveryPolicy::tiers`] in the exact order stored in
//! the policy and does not filter by existence. [`resolve`] additionally
//! applies the policy's existence rule and env-authority rule. The policies in
//! [`policy_for`] encode each resolver's *historical* precedence verbatim, so
//! delegation changes no resolution results.

use std::env;
use std::path::{Path, PathBuf};

/// One search step of a [`DiscoveryPolicy`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    /// An explicit env var holding the whole path to the file (or, for the
    /// `Home` policy, the home directory itself).
    EnvFile,
    /// Walk the ancestors of the current working directory.
    CwdAncestors,
    /// Walk the ancestors of the directory containing the running executable.
    ExeAncestors,
    /// Only the directory containing the running executable (no ancestors).
    /// `versions.rs` and `owner.rs` push a single executable-relative path.
    ExeDir,
    /// `$PHOENIX_HOME`.
    PhoenixHome,
    /// `$APPDATA/phoenix`.
    AppData,
    /// `$XDG_CONFIG_HOME/phoenix`.
    Xdg,
    /// `$HOME/.config/phoenix`.
    Home,
    /// Ancestors of the compile-time `CARGO_MANIFEST_DIR`.
    ManifestDir,
}

/// The config files whose discovery can be described by a [`DiscoveryPolicy`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscoveryKind {
    Versions,
    Endpoints,
    Owner,
    Redaction,
    Home,
}

/// A declarative description of where a config file is searched for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryPolicy {
    /// Env var that names the explicit file (authoritative first tier).
    pub env_file_key: &'static str,
    /// Path appended to each discovered root; empty for a directory result.
    pub relative_path: &'static str,
    /// Search order, highest priority first.
    pub tiers: Vec<Tier>,
    /// When true only regular files satisfy a tier (the redaction loader
    /// refuses a directory in place of its JSON file).
    pub require_is_file: bool,
    /// When the env override is set, no other tier is consulted. The redaction
    /// loader and `phoenix_home_dir()` both treat their env var as authoritative;
    /// the other resolvers fall through when the env path is not a file.
    pub env_authoritative: bool,
}

/// Return a non-empty path held in `key`, if any.
fn env_path(key: &str) -> Option<PathBuf> {
    let path = PathBuf::from(env::var_os(key)?);
    (!path.as_os_str().is_empty()).then_some(path)
}

fn ancestors(path: PathBuf) -> Vec<PathBuf> {
    path.ancestors().map(Path::to_path_buf).collect()
}

fn exists(path: &Path, require_is_file: bool) -> bool {
    if require_is_file {
        path.is_file()
    } else {
        path.exists()
    }
}

fn paths_in_roots<I>(roots: I, relative: &str) -> Vec<PathBuf>
where
    I: IntoIterator<Item = PathBuf>,
{
    roots
        .into_iter()
        .map(|root| {
            if relative.is_empty() {
                root
            } else {
                root.join(relative)
            }
        })
        .collect()
}

/// Enumerate every candidate path for `policy`, highest priority first.
///
/// No existence filtering happens here: the delegating resolvers keep their
/// original `.find(|path| path.is_file())` step, so switching them to this
/// function cannot change which file they pick.
pub fn candidates(policy: &DiscoveryPolicy) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for tier in &policy.tiers {
        match tier {
            Tier::EnvFile => {
                if let Some(path) = env_path(policy.env_file_key) {
                    paths.push(path);
                }
            }
            Tier::CwdAncestors => {
                if let Ok(cwd) = env::current_dir() {
                    paths.extend(paths_in_roots(ancestors(cwd), policy.relative_path));
                }
            }
            Tier::ExeAncestors => {
                if let Ok(exe) = env::current_exe() {
                    if let Some(parent) = exe.parent() {
                        paths.extend(paths_in_roots(
                            ancestors(parent.to_path_buf()),
                            policy.relative_path,
                        ));
                    }
                }
            }
            Tier::ExeDir => {
                if let Ok(exe) = env::current_exe() {
                    if let Some(parent) = exe.parent() {
                        paths.extend(paths_in_roots(
                            std::iter::once(parent.to_path_buf()),
                            policy.relative_path,
                        ));
                    }
                }
            }
            Tier::PhoenixHome => {
                if let Some(home) = env_path("PHOENIX_HOME") {
                    paths.extend(paths_in_roots(std::iter::once(home), policy.relative_path));
                }
            }
            Tier::AppData => {
                if let Some(dir) = env_path("APPDATA") {
                    paths.extend(paths_in_roots(
                        std::iter::once(dir.join("phoenix")),
                        policy.relative_path,
                    ));
                }
            }
            Tier::Xdg => {
                if let Some(dir) = env_path("XDG_CONFIG_HOME") {
                    paths.extend(paths_in_roots(
                        std::iter::once(dir.join("phoenix")),
                        policy.relative_path,
                    ));
                }
            }
            Tier::Home => {
                if let Some(home) = env_path("HOME") {
                    paths.extend(paths_in_roots(
                        std::iter::once(home.join(".config").join("phoenix")),
                        policy.relative_path,
                    ));
                }
            }
            Tier::ManifestDir => paths.extend(paths_in_roots(
                ancestors(PathBuf::from(env!("CARGO_MANIFEST_DIR"))),
                policy.relative_path,
            )),
        }
    }
    paths
}

/// Resolve the first existing candidate, walking `policy.tiers` in order.
///
/// An authoritative env override is honoured even when the path is missing:
/// `phoenix-core::redact` then falls back to its built-in lists rather than
/// searching other roots, and `phoenix_home_dir()` returns the configured
/// directory without checking it exists.
pub fn resolve(policy: &DiscoveryPolicy) -> Option<PathBuf> {
    if policy.env_authoritative {
        if let Some(path) = env_path(policy.env_file_key) {
            return exists(&path, policy.require_is_file).then_some(path);
        }
    }
    candidates(policy)
        .into_iter()
        .find(|path| exists(path, policy.require_is_file))
}

/// The policy encoding each resolver's *current* precedence.
pub fn policy_for(kind: DiscoveryKind) -> DiscoveryPolicy {
    use Tier::*;
    match kind {
        // versions.rs / owner.rs, verbatim: env file, cwd ancestors,
        // PHOENIX_HOME, APPDATA/phoenix, HOME/.config/phoenix, then the single
        // executable directory. There is no XDG tier in either resolver.
        DiscoveryKind::Versions | DiscoveryKind::Owner => {
            let (env_file_key, relative_path) = match kind {
                DiscoveryKind::Versions => ("PHOENIX_VERSIONS_FILE", "config/versions.json"),
                DiscoveryKind::Owner => ("PHOENIX_OWNER_FILE", "config/owner.json"),
                _ => unreachable!(),
            };
            DiscoveryPolicy {
                env_file_key,
                relative_path,
                tiers: vec![
                    EnvFile,
                    CwdAncestors,
                    PhoenixHome,
                    AppData,
                    Home,
                    ExeDir,
                ],
                require_is_file: true,
                env_authoritative: false,
            }
        }
        // ports.rs, verbatim: env file, cwd ancestors, exe ancestors,
        // PHOENIX_HOME, APPDATA/phoenix, HOME/.config/phoenix.
        DiscoveryKind::Endpoints => DiscoveryPolicy {
            env_file_key: "PHOENIX_ENDPOINTS_FILE",
            relative_path: "config/endpoints.json",
            tiers: vec![
                EnvFile,
                CwdAncestors,
                ExeAncestors,
                PhoenixHome,
                AppData,
                Home,
            ],
            require_is_file: true,
            env_authoritative: false,
        },
        // phoenix-core::redact::find_config_file, verbatim: an env override is
        // authoritative (a missing file ends the search), then cwd ancestors,
        // then CARGO_MANIFEST_DIR ancestors.
        // TODO(W2/PARTIAL): phoenix-core cannot `use phoenix_config` (it is a
        // dependency of this crate), so the loader itself is still not a
        // delegate. `redaction_policy_matches_the_legacy_loader` is the
        // equivalence gate; move the policy down into phoenix-core in a later
        // wave if the loader must share this code.
        DiscoveryKind::Redaction => DiscoveryPolicy {
            env_file_key: "PHOENIX_SECURITY_REDACTION_FILE",
            relative_path: "config/security-redaction.json",
            tiers: vec![EnvFile, CwdAncestors, ManifestDir],
            require_is_file: true,
            env_authoritative: true,
        },
        // phoenix_home_dir(): env (PHOENIX_HOME), appdata, xdg, home. The
        // result is a directory, so no relative path is appended and its env
        // value is authoritative even when the directory does not exist.
        DiscoveryKind::Home => DiscoveryPolicy {
            env_file_key: "PHOENIX_HOME",
            relative_path: "",
            tiers: vec![EnvFile, AppData, Xdg, Home],
            require_is_file: false,
            env_authoritative: true,
        },
    }
}

/// Pure helper for layering non-empty environment values onto a JSON object.
///
/// `keys` may be dotted (e.g. `server.host`); missing intermediate objects are
/// created and non-object values at an intermediate position are replaced.
/// Values from `env` that are absent, empty or only whitespace are ignored.
/// This helper is intentionally not wired into config loading yet.
pub fn apply_env_overrides(
    env: &impl Fn(&str) -> Option<String>,
    base: &mut serde_json::Value,
    keys: &[&str],
) {
    if !base.is_object() {
        *base = serde_json::Value::Object(serde_json::Map::new());
    }

    for key in keys {
        if key.trim().is_empty() {
            continue;
        }
        let Some(value) = env(key) else { continue };
        let value = value.trim();
        if value.is_empty() {
            continue;
        }

        // Borrow (do not move) `base`: each key in the loop needs to start
        // from the same root object.
        let mut target: &mut serde_json::Value = base;
        let mut parts = key.split('.').peekable();
        while let Some(part) = parts.next() {
            if parts.peek().is_none() {
                if let Some(object) = target.as_object_mut() {
                    object.insert(part.to_string(), serde_json::Value::String(value.to_string()));
                }
                break;
            }
            if !target.is_object() {
                *target = serde_json::Value::Object(serde_json::Map::new());
            }
            let object = target
                .as_object_mut()
                .expect("target is an object at this point");
            let entry = object
                .entry(part.to_string())
                .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
            if !entry.is_object() {
                *entry = serde_json::Value::Object(serde_json::Map::new());
            }
            target = entry;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::ffi::{OsStr, OsString};
    use std::fs;
    use std::sync::Mutex;

    /// Env vars and the current directory are process-global. Resolver
    /// equivalence tests in sibling modules share this lock and guard.
    pub(crate) static ENV_LOCK: Mutex<()> = Mutex::new(());

    pub(crate) struct EnvGuard {
        saved: Vec<(&'static str, Option<OsString>)>,
    }

    impl EnvGuard {
        pub(crate) fn set<'a>(items: impl IntoIterator<Item = (&'static str, &'a OsStr)>) -> Self {
            let mut saved = Vec::new();
            for (key, value) in items {
                saved.push((key, env::var_os(key)));
                env::set_var(key, value);
            }
            Self { saved }
        }

        /// Remove `key`, restoring its original value on drop.
        pub(crate) fn remove(key: &'static str) -> Self {
            let saved = vec![(key, env::var_os(key))];
            env::remove_var(key);
            Self { saved }
        }
    }

    /// `set_current_dir` is process-global too; restore it on every exit path.
    pub(crate) struct CwdGuard(PathBuf);
    impl CwdGuard {
        pub(crate) fn change_to(path: &Path) -> Self {
            let previous = env::current_dir().expect("read current dir");
            env::set_current_dir(path).expect("change current dir");
            Self(previous)
        }
    }
    impl Drop for CwdGuard {
        fn drop(&mut self) {
            env::set_current_dir(&self.0).expect("restore current dir");
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            for (key, previous) in &self.saved {
                match previous {
                    Some(value) => env::set_var(key, value),
                    None => env::remove_var(key),
                }
            }
        }
    }

    #[test]
    fn policies_encode_current_tier_order() {
        use Tier::*;

        // Mirrors the candidate builders that shipped before the delegation.
        let expected_shared = vec![
            EnvFile,
            CwdAncestors,
            PhoenixHome,
            AppData,
            Home,
            ExeDir,
        ];
        assert_eq!(policy_for(DiscoveryKind::Versions).tiers, expected_shared);
        assert_eq!(policy_for(DiscoveryKind::Owner).tiers, expected_shared);
        assert_eq!(
            policy_for(DiscoveryKind::Endpoints).tiers,
            vec![
                EnvFile,
                CwdAncestors,
                ExeAncestors,
                PhoenixHome,
                AppData,
                Home,
            ]
        );
        assert_eq!(
            policy_for(DiscoveryKind::Redaction).tiers,
            vec![EnvFile, CwdAncestors, ManifestDir]
        );
        assert_eq!(
            policy_for(DiscoveryKind::Home).tiers,
            vec![EnvFile, AppData, Xdg, Home]
        );
    }

    #[test]
    fn policies_select_expected_env_keys_and_paths() {
        let versions = policy_for(DiscoveryKind::Versions);
        assert_eq!(versions.env_file_key, "PHOENIX_VERSIONS_FILE");
        assert_eq!(versions.relative_path, "config/versions.json");
        assert!(versions.require_is_file);
        assert!(!versions.env_authoritative);

        let owner = policy_for(DiscoveryKind::Owner);
        assert_eq!(owner.env_file_key, "PHOENIX_OWNER_FILE");
        assert_eq!(owner.relative_path, "config/owner.json");
        assert!(owner.require_is_file);
        assert!(!owner.env_authoritative);

        let endpoints = policy_for(DiscoveryKind::Endpoints);
        assert_eq!(endpoints.env_file_key, "PHOENIX_ENDPOINTS_FILE");
        assert_eq!(endpoints.relative_path, "config/endpoints.json");
        assert!(endpoints.require_is_file);
        assert!(!endpoints.env_authoritative);

        let redaction = policy_for(DiscoveryKind::Redaction);
        assert_eq!(redaction.env_file_key, "PHOENIX_SECURITY_REDACTION_FILE");
        assert_eq!(redaction.relative_path, "config/security-redaction.json");
        assert!(redaction.require_is_file);
        assert!(redaction.env_authoritative);

        let home = policy_for(DiscoveryKind::Home);
        assert_eq!(home.env_file_key, "PHOENIX_HOME");
        assert_eq!(home.relative_path, "");
        assert!(!home.require_is_file);
        assert!(home.env_authoritative);
    }

    #[test]
    fn resolve_prefers_the_explicit_env_file_tier() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().expect("create temp dir");
        let file = dir.path().join("versions.json");
        fs::write(&file, "{}").expect("write temp config");

        let _env = EnvGuard::set([("PHOENIX_TEST_DISCOVERY_FILE", file.as_os_str())]);
        let policy = DiscoveryPolicy {
            env_file_key: "PHOENIX_TEST_DISCOVERY_FILE",
            relative_path: "config/versions.json",
            tiers: vec![Tier::EnvFile, Tier::CwdAncestors],
            require_is_file: true,
            env_authoritative: false,
        };
        assert_eq!(resolve(&policy), Some(file));
    }

    #[test]
    fn resolve_walks_manifest_ancestors_without_env() {
        // No env writes: a repo file is reachable from CARGO_MANIFEST_DIR.
        let policy = DiscoveryPolicy {
            env_file_key: "PHOENIX_TEST_ABSENT_DISCOVERY_FILE",
            relative_path: "Cargo.toml",
            tiers: vec![Tier::ManifestDir],
            require_is_file: true,
            env_authoritative: false,
        };
        let found = resolve(&policy).expect("find Cargo.toml in manifest ancestors");
        assert_eq!(found.file_name(), Some(OsStr::new("Cargo.toml")));
    }

    #[test]
    fn resolve_home_policy_returns_the_phoenix_home_dir() {
        let _guard = ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().expect("create temp dir");
        let _env = EnvGuard::set([("PHOENIX_HOME", dir.path().as_os_str())]);

        let mut policy = policy_for(DiscoveryKind::Home);
        policy.tiers.retain(|tier| *tier == Tier::EnvFile);
        assert_eq!(resolve(&policy), Some(dir.path().to_path_buf()));
    }

    /// Verbatim copy of `phoenix-core/src/redact.rs::find_config_file`. The
    /// compile-time manifest dir is passed in: both crates are under the same
    /// workspace root, so phoenix-config's manifest gives identical ancestors.
    fn legacy_redact_find_config_file(manifest_dir: &Path) -> Option<PathBuf> {
        if let Some(path) = env::var_os("PHOENIX_SECURITY_REDACTION_FILE") {
            let path = PathBuf::from(path);
            return path.is_file().then_some(path);
        }
        let relative = PathBuf::from("config").join("security-redaction.json");
        let mut roots: Vec<PathBuf> = Vec::new();
        if let Ok(current_dir) = env::current_dir() {
            roots.extend(current_dir.ancestors().map(std::path::Path::to_path_buf));
        }
        roots.extend(manifest_dir.ancestors().map(std::path::Path::to_path_buf));
        roots
            .into_iter()
            .map(|root| root.join(&relative))
            .find(|candidate| candidate.is_file())
    }

    /// Equivalence test for the one resolver we cannot delegate to: phoenix-core
    /// sits *below* phoenix-config (see phoenix-config/Cargo.toml), so importing
    /// this policy there would create a dependency cycle. The policy must still
    /// describe its precedence exactly, which is what this test proves.
    #[test]
    fn redaction_policy_matches_the_legacy_loader() {
        let _guard = ENV_LOCK.lock().unwrap();
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let policy = policy_for(DiscoveryKind::Redaction);
        let temp = tempfile::tempdir().expect("create temp dir");

        // An existing env override wins.
        let env_file = temp.path().join("override.json");
        fs::write(&env_file, "{}").expect("write override");
        let _env = EnvGuard::set([("PHOENIX_SECURITY_REDACTION_FILE", env_file.as_os_str())]);
        assert_eq!(resolve(&policy), Some(env_file.clone()));
        assert_eq!(
            legacy_redact_find_config_file(&manifest_dir),
            Some(env_file.clone())
        );
        drop(_env);

        // A missing env override ends the search; there is no cwd fallback.
        let missing = temp.path().join("missing.json");
        let _env = EnvGuard::set([("PHOENIX_SECURITY_REDACTION_FILE", missing.as_os_str())]);
        assert_eq!(resolve(&policy), None);
        assert_eq!(legacy_redact_find_config_file(&manifest_dir), None);
        drop(_env);

        // Without an override, cwd ancestors beat manifest ancestors.
        let _env = EnvGuard::remove("PHOENIX_SECURITY_REDACTION_FILE");
        let root = temp.path();
        fs::create_dir_all(root.join("config")).expect("create config dir");
        let cwd_file = root.join("config/security-redaction.json");
        fs::write(&cwd_file, "{}").expect("write cwd config");
        let nested = root.join("crates/kernel/phoenix-core");
        fs::create_dir_all(&nested).expect("create nested dir");
        let _cwd = CwdGuard::change_to(&nested);
        assert_eq!(resolve(&policy), Some(cwd_file.clone()));
        assert_eq!(legacy_redact_find_config_file(&manifest_dir), Some(cwd_file));
    }

    #[test]
    fn apply_env_overrides_sets_only_non_empty_values() {
        let env = |key: &str| match key {
            "host" => Some("  127.0.0.1  ".to_string()),
            "port" => Some("   ".to_string()),
            "server.host" => Some("0.0.0.0".to_string()),
            _ => None,
        };
        let mut base = serde_json::json!({ "host": "old", "port": "old" });
        apply_env_overrides(
            &env,
            &mut base,
            &["host", "port", "missing", "server.host"],
        );

        assert_eq!(base["host"], "127.0.0.1");
        assert_eq!(base["port"], "old");
        assert_eq!(base.get("missing"), None);
        assert_eq!(base["server"]["host"], "0.0.0.0");
    }
}
