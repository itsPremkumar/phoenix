//! Single resolver for the install owner values in `config/owner.json`.
//!
//! Every runtime consumer (owner scoping, DDL substitution, doctor) must read
//! these helpers instead of embedding a literal owner. The file is discovered
//! once at startup and cached; the `PHOENIX_*` environment variables below are
//! layered on top, matching the precedence used by `ports` and `versions`.
//!
//! The checked-in values are last-resort fallbacks: an install without a
//! readable `config/owner.json` still boots with the historical scope, but a
//! misconfigured value is reported with the path that should be fixed.

use std::env;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::Deserialize;

mod fallback {
    pub(super) const LOCAL_OWNER_SCOPE: &str = "local-user";
    pub(super) const LEGACY_OWNER: &str = "__legacy__";
    pub(super) const OWNER_ROLE: &str = "owner";
    pub(super) const SESSION_COOKIE: &str = "phoenix_session";
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
struct OwnerFile {
    local_owner_scope: String,
    legacy_owner: String,
    owner_role: String,
    session_cookie: String,
}

impl Default for OwnerFile {
    fn default() -> Self {
        Self {
            local_owner_scope: fallback::LOCAL_OWNER_SCOPE.to_string(),
            legacy_owner: fallback::LEGACY_OWNER.to_string(),
            owner_role: fallback::OWNER_ROLE.to_string(),
            session_cookie: fallback::SESSION_COOKIE.to_string(),
        }
    }
}

/// Resolved owner values, safe to share for the lifetime of the process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnerConfig {
    pub local_owner_scope: String,
    pub legacy_owner: String,
    pub owner_role: String,
    pub session_cookie: String,
}

impl Default for OwnerConfig {
    fn default() -> Self {
        Self::from_file(OwnerFile::default())
    }
}

impl OwnerConfig {
    fn from_file(file: OwnerFile) -> Self {
        Self {
            local_owner_scope: file.local_owner_scope,
            legacy_owner: file.legacy_owner,
            owner_role: file.owner_role,
            session_cookie: file.session_cookie,
        }
    }

    /// Soul-validation shared with DDL substitution: owner values are embedded
    /// in quoted `SurrealQL`, so quotes and separators must be rejected.
    ///
    /// # Errors
    ///
    /// Returns a description of the offending field when a scope value is
    /// empty, longer than 128 characters or contains characters unsafe for
    /// quoted `SurrealQL`, when a role or cookie name is empty or contains
    /// whitespace or control characters, or when the local and legacy scopes
    /// are equal.
    pub fn validate(&self) -> Result<(), String> {
        validate_value("local_owner_scope", &self.local_owner_scope)?;
        validate_value("legacy_owner", &self.legacy_owner)?;
        validate_display_value("owner_role", &self.owner_role)?;
        validate_display_value("session_cookie", &self.session_cookie)?;
        if self.local_owner_scope == self.legacy_owner {
            return Err("owner.local_owner_scope and owner.legacy_owner must differ".into());
        }
        Ok(())
    }
}

fn validate_value(field: &str, value: &str) -> Result<(), String> {
    if value.is_empty() || value.len() > 128 {
        return Err(format!("owner.{field} must contain 1..128 characters"));
    }
    if !value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    {
        return Err(format!(
            "owner.{field} may contain only letters, digits, '_' and '-'"
        ));
    }
    Ok(())
}

/// Role and cookie names are not interpolated into `SurrealQL`, so they may use
/// a wider character set than the owner scopes — but they still end up in
/// HTTP headers and log lines.
fn validate_display_value(field: &str, value: &str) -> Result<(), String> {
    if value.is_empty() || value.len() > 128 {
        return Err(format!("owner.{field} must contain 1..128 characters"));
    }
    if value.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(format!(
            "owner.{field} must not contain whitespace or control characters"
        ));
    }
    Ok(())
}

static OWNER: OnceLock<OwnerConfig> = OnceLock::new();

/// Candidate enumeration lives in `phoenix-config::discovery`; the policy
/// reproduces the order of the original builder (kept below for equivalence
/// testing). `load()` still picks the first `is_file()` candidate itself.
fn config_path_candidates() -> Vec<PathBuf> {
    crate::discovery::candidates(&crate::discovery::policy_for(
        crate::discovery::DiscoveryKind::Owner,
    ))
}

#[cfg(test)]
fn legacy_config_path_candidates() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(file) = env::var("PHOENIX_OWNER_FILE") {
        if !file.trim().is_empty() {
            paths.push(PathBuf::from(file));
        }
    }
    // Walk ancestors so the file is found from the repository root or a crate.
    let mut directory = env::current_dir().ok();
    while let Some(current) = directory {
        paths.push(current.join("config").join("owner.json"));
        directory = current.parent().map(Path::to_path_buf);
    }
    if let Ok(home) = env::var("PHOENIX_HOME") {
        if !home.trim().is_empty() {
            paths.push(Path::new(&home).join("config/owner.json"));
        }
    }
    if let Some(appdata) = env::var_os("APPDATA") {
        paths.push(Path::new(&appdata).join("phoenix/config/owner.json"));
    }
    if let Some(home) = env::var_os("HOME") {
        paths.push(Path::new(&home).join(".config/phoenix/owner.json"));
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            paths.push(dir.join("config/owner.json"));
        }
    }
    paths
}

fn apply_env_overrides(owner: &mut OwnerConfig) {
    fn override_value(name: &str, target: &mut String) {
        if let Ok(raw) = env::var(name) {
            let value = raw.trim();
            if value.is_empty() {
                return;
            }
            // Never lay down a value that cannot be validated later: an
            // override with whitespace/control characters would otherwise
            // discard the whole (valid) file config on the final validate().
            if value.len() > 128 || value.chars().any(|c| c.is_control() || c.is_whitespace()) {
                tracing::warn!(%name, "ignoring invalid owner environment override");
                return;
            }
            *target = value.to_string();
        }
    }
    override_value("PHOENIX_LOCAL_OWNER_SCOPE", &mut owner.local_owner_scope);
    override_value("PHOENIX_LEGACY_OWNER", &mut owner.legacy_owner);
    override_value("PHOENIX_OWNER_ROLE", &mut owner.owner_role);
    override_value("PHOENIX_SESSION_COOKIE", &mut owner.session_cookie);
}

fn load_from(path: &Path) -> OwnerConfig {
    let raw = match std::fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(error) => {
            tracing::warn!(%error, path = %path.display(), "could not read owner config; using defaults");
            return OwnerConfig::default();
        }
    };
    let file: OwnerFile = match serde_json::from_str(&raw) {
        Ok(file) => file,
        Err(error) => {
            tracing::warn!(%error, path = %path.display(), "could not parse owner config; using defaults");
            return OwnerConfig::default();
        }
    };
    let mut owner = OwnerConfig::from_file(file);
    apply_env_overrides(&mut owner);
    if let Err(error) = owner.validate() {
        tracing::warn!(%error, path = %path.display(), "invalid owner config; using defaults");
        // A valid environment override must survive a bad file: otherwise an
        // operator who fixed the owner on the command line silently gets the
        // built-in scope back.
        let mut fallback = OwnerConfig::default();
        apply_env_overrides(&mut fallback);
        return fallback;
    }
    owner
}

fn load() -> &'static OwnerConfig {
    OWNER.get_or_init(|| {
        let mut owner = config_path_candidates()
            .into_iter()
            .find(|path| path.is_file())
            .map(|path| load_from(&path))
            .unwrap_or_default();
        // Env overrides must apply even when no config file was found.
        apply_env_overrides(&mut owner);
        if owner.validate().is_err() {
            tracing::warn!("invalid owner configuration; using built-in defaults");
            return OwnerConfig::default();
        }
        owner
    })
}

#[must_use]
pub fn owner_config() -> &'static OwnerConfig {
    load()
}

#[must_use]
pub fn local_owner_scope() -> &'static str {
    &load().local_owner_scope
}

#[must_use]
pub fn legacy_owner() -> &'static str {
    &load().legacy_owner
}

#[must_use]
pub fn owner_role() -> &'static str {
    &load().owner_role
}

#[must_use]
pub fn session_cookie() -> &'static str {
    &load().session_cookie
}

/// Values needed to substitute owner literals in migration DDL. Consumers that
/// live below `phoenix-config` in the dependency graph must be handed these by
/// their caller; the tokens themselves are defined in `phoenix-storage-schema`.
#[must_use]
pub fn migration_owner_values() -> (&'static str, &'static str) {
    (local_owner_scope(), legacy_owner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_owner_values_are_valid() {
        let config = OwnerConfig::default();
        assert!(config.validate().is_ok());
        assert_eq!(config.local_owner_scope, fallback::LOCAL_OWNER_SCOPE);
        assert_eq!(config.legacy_owner, fallback::LEGACY_OWNER);
    }

    /// The delegated policy must produce the legacy candidate sequence in the
    /// same order, with and without the explicit env override.
    #[test]
    fn discovery_policy_matches_the_legacy_candidate_order() {
        use crate::discovery::tests::{CwdGuard, EnvGuard, ENV_LOCK};
        use std::fs;

        let _guard = ENV_LOCK.lock().unwrap();
        let temp = tempfile::tempdir().expect("create temp dir");

        let env_file = temp.path().join("override-owner.json");
        fs::write(&env_file, "{}").expect("write override");
        let env_guard = EnvGuard::set([("PHOENIX_OWNER_FILE", env_file.as_os_str())]);
        assert_eq!(config_path_candidates(), legacy_config_path_candidates());
        assert_eq!(config_path_candidates().first(), Some(&env_file));
        drop(env_guard);

        let _env = EnvGuard::remove("PHOENIX_OWNER_FILE");
        let root = temp.path();
        fs::create_dir_all(root.join("config")).expect("create config dir");
        let expected = root.join("config/owner.json");
        fs::write(&expected, "{}").expect("write cwd config");
        let nested = root.join("crates/kernel/phoenix-config");
        fs::create_dir_all(&nested).expect("create nested dir");
        let _cwd = CwdGuard::change_to(&nested);
        assert_eq!(config_path_candidates(), legacy_config_path_candidates());
        assert_eq!(
            crate::discovery::resolve(&crate::discovery::policy_for(
                crate::discovery::DiscoveryKind::Owner
            )),
            Some(expected)
        );
    }

    #[test]
    fn owner_values_are_validated_before_ddl_substitution() {
        let mut config = OwnerConfig {
            local_owner_scope: "owner's".into(),
            ..OwnerConfig::default()
        };
        assert!(config.validate().is_err());
        config.local_owner_scope = "__legacy__".into();
        assert!(config.validate().is_err());
        config.local_owner_scope = "team-a".into();
        config.legacy_owner = "old-team".into();
        assert!(config.validate().is_ok());
    }
}
