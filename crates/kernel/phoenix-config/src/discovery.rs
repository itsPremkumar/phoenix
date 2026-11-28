//! Deterministic file-discovery policies for the config resolvers.
//!
//! The individual resolvers (`versions.rs`, `owner.rs`, `ports.rs`,
//! `catalog_loader.rs`, `phoenix-core::redact`) currently carry their own copy
//! of "look in an env-provided file, then walk some roots, then fall back".
//! This module describes that search as data so the precedence can be
//! characterised and, in a later wave, shared by the resolvers themselves.
//!
//! Nothing here is wired into config loading yet: this is an additive shim.
//! [`resolve`] walks [`DiscoveryPolicy::tiers`] in the exact order stored in the
//! policy, so each resolver's historical precedence can be encoded without
//! changing behaviour when the modules are eventually switched over.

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

fn find_in_roots<I>(roots: I, relative: &str, require_is_file: bool) -> Option<PathBuf>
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
        .find(|candidate| exists(candidate, require_is_file))
}

/// Resolve the first existing candidate, walking `policy.tiers` in order.
///
/// The canonical tier semantics are: env-provided path, cwd ancestors, exe
/// ancestors, `$PHOENIX_HOME`, `$APPDATA/phoenix`, `$XDG_CONFIG_HOME/phoenix`,
/// `$HOME/.config/phoenix`, then `CARGO_MANIFEST_DIR` ancestors. A given policy
/// may reorder or omit tiers to preserve its resolver's existing precedence.
pub fn resolve(policy: &DiscoveryPolicy) -> Option<PathBuf> {
    for tier in &policy.tiers {
        let found = match tier {
            Tier::EnvFile => env_path(policy.env_file_key)
                .filter(|path| exists(path, policy.require_is_file)),
            Tier::CwdAncestors => env::current_dir()
                .ok()
                .and_then(|cwd| {
                    find_in_roots(ancestors(cwd), policy.relative_path, policy.require_is_file)
                }),
            Tier::ExeAncestors => env::current_exe().ok().and_then(|exe| {
                let parent = exe.parent()?.to_path_buf();
                find_in_roots(ancestors(parent), policy.relative_path, policy.require_is_file)
            }),
            Tier::PhoenixHome => env_path("PHOENIX_HOME").and_then(|home| {
                find_in_roots(
                    std::iter::once(home),
                    policy.relative_path,
                    policy.require_is_file,
                )
            }),
            Tier::AppData => env_path("APPDATA").and_then(|dir| {
                find_in_roots(
                    std::iter::once(dir.join("phoenix")),
                    policy.relative_path,
                    policy.require_is_file,
                )
            }),
            Tier::Xdg => env_path("XDG_CONFIG_HOME").and_then(|dir| {
                find_in_roots(
                    std::iter::once(dir.join("phoenix")),
                    policy.relative_path,
                    policy.require_is_file,
                )
            }),
            Tier::Home => env_path("HOME").and_then(|home| {
                find_in_roots(
                    std::iter::once(home.join(".config").join("phoenix")),
                    policy.relative_path,
                    policy.require_is_file,
                )
            }),
            Tier::ManifestDir => find_in_roots(
                ancestors(PathBuf::from(env!("CARGO_MANIFEST_DIR"))),
                policy.relative_path,
                policy.require_is_file,
            ),
        };
        if let Some(path) = found {
            return Some(path);
        }
    }
    None
}

/// The policy encoding each resolver's *current* precedence.
pub fn policy_for(kind: DiscoveryKind) -> DiscoveryPolicy {
    use Tier::*;
    match kind {
        // versions.rs / owner.rs: env, cwd, phoenix home, appdata,
        // xdg + home, finally the executable directory.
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
                    Xdg,
                    Home,
                    ExeAncestors,
                ],
                require_is_file: false,
            }
        }
        // ports.rs: env, cwd, exe ancestors, phoenix home, appdata.
        DiscoveryKind::Endpoints => DiscoveryPolicy {
            env_file_key: "PHOENIX_ENDPOINTS_FILE",
            relative_path: "config/endpoints.json",
            tiers: vec![EnvFile, CwdAncestors, ExeAncestors, PhoenixHome, AppData],
            require_is_file: false,
        },
        // phoenix-core::redact: env, cwd, manifest dir; the env override is
        // honoured only when it points at an actual file.
        DiscoveryKind::Redaction => DiscoveryPolicy {
            env_file_key: "PHOENIX_SECURITY_REDACTION_FILE",
            relative_path: "config/security-redaction.json",
            tiers: vec![EnvFile, CwdAncestors, ManifestDir],
            require_is_file: true,
        },
        // phoenix_home_dir(): env (PHOENIX_HOME), appdata, xdg, home. The
        // result is a directory, so no relative path is appended.
        DiscoveryKind::Home => DiscoveryPolicy {
            env_file_key: "PHOENIX_HOME",
            relative_path: "",
            tiers: vec![EnvFile, AppData, Xdg, Home],
            require_is_file: false,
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

        let mut target = base;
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
mod tests {
    use super::*;
    use std::ffi::{OsStr, OsString};
    use std::fs;
    use std::sync::Mutex;

    /// Env vars are process-global; serialise the tests that mutate them.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    struct EnvGuard {
        saved: Vec<(&'static str, Option<OsString>)>,
    }

    impl EnvGuard {
        fn set<'a>(items: impl IntoIterator<Item = (&'static str, &'a OsStr)>) -> Self {
            let mut saved = Vec::new();
            for (key, value) in items {
                saved.push((key, env::var_os(key)));
                env::set_var(key, value);
            }
            Self { saved }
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

        let expected_shared = vec![
            EnvFile,
            CwdAncestors,
            PhoenixHome,
            AppData,
            Xdg,
            Home,
            ExeAncestors,
        ];
        assert_eq!(policy_for(DiscoveryKind::Versions).tiers, expected_shared);
        assert_eq!(policy_for(DiscoveryKind::Owner).tiers, expected_shared);
        assert_eq!(
            policy_for(DiscoveryKind::Endpoints).tiers,
            vec![EnvFile, CwdAncestors, ExeAncestors, PhoenixHome, AppData]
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
        assert!(!versions.require_is_file);

        let owner = policy_for(DiscoveryKind::Owner);
        assert_eq!(owner.env_file_key, "PHOENIX_OWNER_FILE");
        assert_eq!(owner.relative_path, "config/owner.json");

        let endpoints = policy_for(DiscoveryKind::Endpoints);
        assert_eq!(endpoints.env_file_key, "PHOENIX_ENDPOINTS_FILE");
        assert_eq!(endpoints.relative_path, "config/endpoints.json");

        let redaction = policy_for(DiscoveryKind::Redaction);
        assert_eq!(redaction.env_file_key, "PHOENIX_SECURITY_REDACTION_FILE");
        assert_eq!(redaction.relative_path, "config/security-redaction.json");
        assert!(redaction.require_is_file);

        let home = policy_for(DiscoveryKind::Home);
        assert_eq!(home.env_file_key, "PHOENIX_HOME");
        assert_eq!(home.relative_path, "");
        assert!(!home.require_is_file);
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
