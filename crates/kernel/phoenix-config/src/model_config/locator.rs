//! Deterministic discovery of the three editable model-configuration sources.
//!
//! This module is additive: nothing here participates in `Config::load` yet.
//! Tiers are evaluated highest-priority first:
//!
//! 1. authoritative environment overrides — a set-but-missing file is a hard
//!    error, never a silent fall-through;
//! 2. `.phoenix/` in the current directory and each of its ancestors;
//! 3. the Phoenix home directory (`PHOENIX_HOME`, APPDATA, `XDG_CONFIG_HOME`,
//!    HOME);
//! 4. the installed `config/` directory beside the executable, then the
//!    repository's bundled `config/` directory (compile-time fallback).
//!
//! The first existing candidate wins per source kind. Discovery is pure with
//! respect to process globals in [`discover_with`], which makes precedence
//! testable without mutating the environment.

use std::collections::BTreeMap;
use std::env;
#[cfg(test)]
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Authoritative path override for `models.toml`.
pub const ENV_MODELS: &str = "PHOENIX_MODELS_CONFIG_FILE";
/// Authoritative path override for `providers.toml`.
pub const ENV_PROVIDERS: &str = "PHOENIX_PROVIDERS_CONFIG_FILE";
/// Authoritative path override for `operator.toml`.
pub const ENV_OPERATOR: &str = "PHOENIX_OPERATOR_CONFIG_FILE";

/// Project-local directory searched in every ancestor of the cwd.
pub const PROJECT_DIR: &str = ".phoenix";
pub const MODELS_FILE: &str = "models.toml";
pub const PROVIDERS_FILE: &str = "providers.toml";
pub const OPERATOR_FILE: &str = "operator.toml";
/// Tracked operator template, used when no `operator.toml` is installed.
pub const OPERATOR_TEMPLATE: &str = "operator/models.example.toml";

/// Milliseconds since the Unix epoch, saturating to zero for pre-epoch times.
#[must_use]
pub fn unix_millis(time: SystemTime) -> u64 {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

/// Which of the three sources is being discovered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceKind {
    Models,
    Providers,
    Operator,
}

impl std::fmt::Display for SourceKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Models => f.write_str("models"),
            Self::Providers => f.write_str("providers"),
            Self::Operator => f.write_str("operator"),
        }
    }
}

impl SourceKind {
    #[must_use]
    pub const fn env_key(self) -> &'static str {
        match self {
            Self::Models => ENV_MODELS,
            Self::Providers => ENV_PROVIDERS,
            Self::Operator => ENV_OPERATOR,
        }
    }

    #[must_use]
    pub const fn file_name(self) -> &'static str {
        match self {
            Self::Models => MODELS_FILE,
            Self::Providers => PROVIDERS_FILE,
            Self::Operator => OPERATOR_FILE,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Models => "models",
            Self::Providers => "providers",
            Self::Operator => "operator",
        }
    }
}

/// Observed file metadata plus the content hash computed by the loader.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceStamp {
    pub len: u64,
    pub mtime_ms: u64,
    pub sha256: String,
}

/// The resolved paths of all three sources.
///
/// `provenance` is populated by the loader (and is empty straight after
/// discovery); it maps each resolved path to its observed `(len, mtime,
/// sha256)` stamp.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceSet {
    pub models: PathBuf,
    pub providers: PathBuf,
    pub operator: PathBuf,
    pub provenance: BTreeMap<PathBuf, SourceStamp>,
}

impl SourceSet {
    /// All resolved paths in a stable order (`models`, `providers`, `operator`).
    #[must_use]
    pub fn paths(&self) -> Vec<PathBuf> {
        vec![
            self.models.clone(),
            self.providers.clone(),
            self.operator.clone(),
        ]
    }

    /// The hash recorded for `path`, if the loader has stamped it.
    #[must_use]
    pub fn hash_for(&self, path: &Path) -> Option<&str> {
        self.provenance.get(path).map(|stamp| stamp.sha256.as_str())
    }
}

#[derive(Debug, Error)]
pub enum LocatorError {
    #[error("authoritative override {env} points to a missing file: {path}")]
    EnvOverrideMissing { env: &'static str, path: PathBuf },
    #[error("no {kind} source found in any discovery tier")]
    NotFound { kind: SourceKind },
}

fn env_path(key: &str) -> Option<PathBuf> {
    let value = env::var_os(key)?;
    let path = PathBuf::from(value);
    (!path.as_os_str().is_empty()).then_some(path)
}

/// Phoenix home directory. Mirrors the legacy private `phoenix_home_dir` in
/// `lib.rs` without changing it. `PHOENIX_HOME` is authoritative here: an
/// explicit value is returned even when the directory does not exist.
#[must_use]
pub fn phoenix_home_dir() -> Option<PathBuf> {
    env_path("PHOENIX_HOME")
        .or_else(|| env::var_os("APPDATA").map(|appdata| PathBuf::from(appdata).join("phoenix")))
        .or_else(|| env::var_os("XDG_CONFIG_HOME").map(|xdg| PathBuf::from(xdg).join("phoenix")))
        .or_else(|| {
            env::var_os("HOME").map(|home| PathBuf::from(home).join(".config").join("phoenix"))
        })
}

/// Absolute path of the bundled configuration directory.
#[must_use]
pub fn bundled_config_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../config")
}

/// Config directory shipped with an installation: the production package
/// stages the authorities in `<install>/config` next to the binary while the
/// launcher sets `PHOENIX_HOME=<install>/state`. Searching the executable and
/// cwd ancestors mirrors the generated-catalog readers, so a packaged install
/// reads its own files instead of the build machine's compile-time path.
///
/// Only a directory that actually holds an authority file qualifies, so an
/// unrelated `config/` on the path is never adopted.
fn installed_config_dir() -> Option<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(cwd) = env::current_dir() {
        roots.extend(cwd.ancestors().map(Path::to_path_buf));
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(parent) = exe.parent() {
            roots.extend(parent.ancestors().map(Path::to_path_buf));
        }
    }
    config_dir_in_roots(roots)
}

fn config_dir_in_roots(roots: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    roots
        .into_iter()
        .map(|root| root.join("config"))
        .find(|dir| dir.join(MODELS_FILE).is_file() || dir.join(PROVIDERS_FILE).is_file())
}

/// Discover using the real process environment, cwd, home and config dir.
///
/// # Errors
///
/// Returns [`LocatorError`] when the models, providers or operator source
/// cannot be located.
pub fn discover() -> Result<SourceSet, LocatorError> {
    // The install's own `config/` is the authority a package ships; the
    // compile-time checkout path stays as the last-resort fallback for source
    // runs. Both occupy the same lowest tier, so `.phoenix/` and the operator
    // home still win, preserving the documented precedence.
    let bundled = installed_config_dir().unwrap_or_else(bundled_config_dir);
    discover_with(
        &|key| env_path(key),
        env::current_dir().ok().as_deref(),
        phoenix_home_dir().as_deref(),
        Some(bundled.as_path()),
    )
}

/// Pure discovery core. `env` returns an authoritative path for a given
/// variable; `cwd`, `home` and `bundled` are injectable roots so precedence can
/// be tested without touching process-global state.
///
/// # Errors
///
/// Returns [`LocatorError`] when a source cannot be resolved from the given
/// roots.
pub fn discover_with(
    env: &dyn Fn(&str) -> Option<PathBuf>,
    cwd: Option<&Path>,
    home: Option<&Path>,
    bundled: Option<&Path>,
) -> Result<SourceSet, LocatorError> {
    let models = resolve_one(SourceKind::Models, env, cwd, home, bundled)?;
    let providers = resolve_one(SourceKind::Providers, env, cwd, home, bundled)?;
    let operator = resolve_one(SourceKind::Operator, env, cwd, home, bundled)?;
    Ok(SourceSet {
        models,
        providers,
        operator,
        provenance: BTreeMap::new(),
    })
}

fn resolve_one(
    kind: SourceKind,
    env: &dyn Fn(&str) -> Option<PathBuf>,
    cwd: Option<&Path>,
    home: Option<&Path>,
    bundled: Option<&Path>,
) -> Result<PathBuf, LocatorError> {
    // Env is authoritative: a set-but-missing path ends discovery for this
    // kind with a hard error rather than falling through to a lower tier.
    if let Some(path) = env(kind.env_key()) {
        if !path.is_file() {
            return Err(LocatorError::EnvOverrideMissing {
                env: kind.env_key(),
                path,
            });
        }
        return Ok(path);
    }

    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(cwd) = cwd {
        candidates.extend(
            cwd.ancestors()
                .map(|root| root.join(PROJECT_DIR).join(kind.file_name())),
        );
    }
    if let Some(home) = home {
        candidates.push(home.join(kind.file_name()));
    }
    if let Some(bundled) = bundled {
        candidates.push(bundled.join(kind.file_name()));
        if kind == SourceKind::Operator {
            candidates.push(bundled.join(OPERATOR_TEMPLATE));
        }
    }

    candidates
        .into_iter()
        .find(|candidate| candidate.is_file())
        .ok_or(LocatorError::NotFound { kind })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_env(_key: &str) -> Option<PathBuf> {
        None
    }

    fn seed(dir: &Path) {
        fs::create_dir_all(dir).expect("create seed dir");
        for name in [MODELS_FILE, PROVIDERS_FILE, OPERATOR_FILE] {
            fs::write(dir.join(name), "schema_version = 1\n").expect("write seed file");
        }
    }

    #[test]
    fn tiers_are_ordered_project_then_home_then_bundled() {
        let temp = tempfile::tempdir().expect("create temp dir");
        let project = temp.path().join("project");
        let home = temp.path().join("home");
        let bundled = temp.path().join("bundled");

        let project_files = project.join(PROJECT_DIR);
        seed(&project_files);
        seed(&home);
        seed(&bundled);

        let cwd = project.join("deep").join("nested");
        let found = discover_with(
            &no_env,
            Some(cwd.as_path()),
            Some(home.as_path()),
            Some(bundled.as_path()),
        )
        .expect("discover from project tier");
        assert_eq!(found.models, project_files.join(MODELS_FILE));
        assert_eq!(found.providers, project_files.join(PROVIDERS_FILE));
        assert_eq!(found.operator, project_files.join(OPERATOR_FILE));

        // Removing the project tier exposes the home tier.
        fs::remove_file(project_files.join(MODELS_FILE)).expect("remove project models");
        let found = discover_with(
            &no_env,
            Some(cwd.as_path()),
            Some(home.as_path()),
            Some(bundled.as_path()),
        )
        .expect("discover from home tier");
        assert_eq!(found.models, home.join(MODELS_FILE));

        // Removing home exposes the bundled tier.
        fs::remove_file(home.join(MODELS_FILE)).expect("remove home models");
        let found = discover_with(&no_env, Some(cwd.as_path()), None, Some(bundled.as_path()))
            .expect("discover from bundled tier");
        assert_eq!(found.models, bundled.join(MODELS_FILE));
    }

    #[test]
    fn env_authoritative_missing_is_a_hard_error() {
        let temp = tempfile::tempdir().expect("create temp dir");
        let home = temp.path().join("home");
        let bundled = temp.path().join("bundled");
        seed(&home);
        seed(&bundled);

        let missing = temp.path().join("does-not-exist.toml");
        let env = |key: &str| {
            if key == ENV_MODELS {
                Some(missing.clone())
            } else {
                None
            }
        };

        let error = discover_with(&env, None, Some(home.as_path()), Some(bundled.as_path()))
            .expect_err("a missing authoritative override must not fall through");
        assert!(matches!(
            error,
            LocatorError::EnvOverrideMissing {
                env: ENV_MODELS,
                ..
            }
        ));
    }

    #[test]
    fn env_authoritative_present_wins_over_lower_tiers() {
        let temp = tempfile::tempdir().expect("create temp dir");
        let home = temp.path().join("home");
        let bundled = temp.path().join("bundled");
        seed(&home);
        seed(&bundled);

        let overrides = temp.path().join("overrides");
        seed(&overrides);
        let env = |key: &str| match key {
            ENV_MODELS => Some(overrides.join(MODELS_FILE)),
            ENV_PROVIDERS => Some(overrides.join(PROVIDERS_FILE)),
            ENV_OPERATOR => Some(overrides.join(OPERATOR_FILE)),
            _ => None,
        };

        let found = discover_with(&env, None, Some(home.as_path()), Some(bundled.as_path()))
            .expect("discover with overrides");
        assert_eq!(found.models, overrides.join(MODELS_FILE));
        assert_eq!(found.providers, overrides.join(PROVIDERS_FILE));
        assert_eq!(found.operator, overrides.join(OPERATOR_FILE));
    }

    #[test]
    fn bundled_operator_template_is_a_fallback() {
        let temp = tempfile::tempdir().expect("create temp dir");
        let bundled = temp.path().join("bundled");
        fs::create_dir_all(bundled.join("operator")).expect("create operator dir");
        for name in [MODELS_FILE, PROVIDERS_FILE] {
            fs::write(bundled.join(name), "schema_version = 1\n").expect("write file");
        }
        let template = bundled.join(OPERATOR_TEMPLATE);
        fs::write(&template, "schema_version = 1\n").expect("write template");

        let found = discover_with(&no_env, None, None, Some(bundled.as_path()))
            .expect("discover with template operator");
        assert_eq!(found.operator, template);
    }

    /// Packaging contract (audit P0 #4): a production package stages
    /// `config/{models,providers}.toml` and the operator template under
    /// `config/operator/` beside the binary. The locator must resolve all
    /// three from that layout, and must ignore a bare `config/` that holds no
    /// authority.
    #[test]
    fn installed_config_dir_resolves_the_packaged_layout() {
        let temp = tempfile::tempdir().expect("create temp dir");
        let install = temp.path().join("install");
        let config = install.join("config");
        fs::create_dir_all(config.join("operator")).expect("create config dir");
        for name in [MODELS_FILE, PROVIDERS_FILE] {
            fs::write(config.join(name), "schema_version = 1\n").expect("write authority");
        }
        let template = config.join(OPERATOR_TEMPLATE);
        fs::write(&template, "schema_version = 1\n").expect("write operator template");

        let unrelated = temp.path().join("unrelated");
        fs::create_dir_all(unrelated.join("config")).expect("create unrelated config");
        let roots = vec![
            unrelated,
            install.join("state").join("deeper"),
            install.clone(),
        ];
        assert_eq!(config_dir_in_roots(roots), Some(config.clone()));

        let found =
            discover_with(&no_env, None, None, Some(&config)).expect("discover packaged config");
        assert_eq!(found.models, install.join("config").join(MODELS_FILE));
        assert_eq!(found.providers, install.join("config").join(PROVIDERS_FILE));
        assert_eq!(found.operator, template);
    }
}
