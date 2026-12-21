//! Built-in and runtime-loadable UI theme catalogs.
//!
//! The three built-in themes are compiled into the binary from
//! `config/catalogs/themes/*.json`. [`theme_json`] prefers an on-disk copy
//! (from `PHOENIX_THEME_DIR`, or `<config dir>/catalogs/themes/` by default)
//! and falls back to the embedded copy when the file is absent, unreadable or
//! invalid. The embedded constants stay public and unchanged: callers that
//! need a compile-time value keep using them.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use crate::platform;

pub const BUILTIN_THEME_NAMES: [&str; 3] = ["phoenix", "dark", "light"];

pub const PHOENIX_THEME_JSON: &str =
    include_str!("../../../../config/catalogs/themes/phoenix.json");
pub const DARK_THEME_JSON: &str = include_str!("../../../../config/catalogs/themes/dark.json");
pub const LIGHT_THEME_JSON: &str = include_str!("../../../../config/catalogs/themes/light.json");

/// Environment variable that overrides the directory searched for theme files.
pub const THEME_DIR_ENV: &str = "PHOENIX_THEME_DIR";

/// Path appended to the Phoenix config directory when no override is set.
pub const THEME_DIR_RELATIVE: &str = "catalogs/themes";

#[must_use]
pub fn builtin_theme_json(name: &str) -> Option<&'static str> {
    match name {
        "phoenix" => Some(PHOENIX_THEME_JSON),
        "dark" => Some(DARK_THEME_JSON),
        "light" => Some(LIGHT_THEME_JSON),
        _ => None,
    }
}

/// Where a theme's JSON text comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThemeSource {
    /// A theme file discovered on disk.
    Disk(PathBuf),
    /// The copy compiled into the binary.
    Embedded,
}

/// A theme file that exists but cannot be used.
#[derive(Debug, thiserror::Error)]
pub enum ThemeError {
    /// The theme file could not be read.
    #[error("failed to read theme file {path}: {source}")]
    Read {
        /// File that failed to read.
        path: PathBuf,
        /// Underlying IO error.
        #[source]
        source: std::io::Error,
    },
    /// The theme file does not contain valid JSON.
    #[error("theme file {path} is not valid JSON: {source}")]
    InvalidJson {
        /// File with invalid contents.
        path: PathBuf,
        /// Underlying parser error.
        #[source]
        source: serde_json::Error,
    },
}

/// Resolve the theme directory from an explicit override and a config dir.
///
/// A non-empty environment override wins; otherwise the config directory gets
/// [`THEME_DIR_RELATIVE`] appended. Pure so the precedence is testable without
/// touching process-global environment.
#[must_use]
pub fn theme_dir_from(env: Option<PathBuf>, config_dir: Option<PathBuf>) -> Option<PathBuf> {
    env.filter(|dir| !dir.as_os_str().is_empty())
        .or_else(|| config_dir.map(|dir| dir.join(THEME_DIR_RELATIVE)))
}

/// The directory searched for runtime theme files.
#[must_use]
pub fn theme_dir() -> Option<PathBuf> {
    theme_dir_from(
        std::env::var_os(THEME_DIR_ENV).map(PathBuf::from),
        platform::dirs::agent_dir(),
    )
}

/// Decide whether an on-disk theme wins over the embedded copy.
///
/// `read_from_disk` receives the theme name and returns the path of a usable
/// on-disk copy, or `None`. Keeping the lookup behind a closure makes the
/// precedence rule testable without IO. Only names with an embedded copy are
/// served, so an unknown name always resolves to [`ThemeSource::Embedded`]
/// (and [`theme_json`] then returns `None`).
#[must_use]
pub fn resolve_theme(
    name: &str,
    embedded: Option<&'static str>,
    read_from_disk: impl FnOnce(&str) -> Option<PathBuf>,
) -> ThemeSource {
    match (embedded, read_from_disk(name)) {
        (Some(_), Some(path)) => ThemeSource::Disk(path),
        _ => ThemeSource::Embedded,
    }
}

/// Runtime theme JSON, falling back to the embedded copy.
///
/// Reads `<name>.json` from [`theme_dir`] when configured. An unknown name
/// returns `None`; a known name always yields JSON (disk wins when it is
/// present and valid, otherwise the embedded copy).
#[must_use]
pub fn theme_json(name: &str) -> Option<Cow<'static, str>> {
    theme_json_from_dir(name, theme_dir().as_deref())
}

/// Like [`theme_json`] but reports an unreadable or invalid disk file.
///
/// This crate does not depend on `tracing`, so the diagnostic that would have
/// been a warning is surfaced as a [`ThemeError`] instead. [`theme_json`]
/// swallows it and falls back to the embedded copy.
///
/// # Errors
///
/// Returns a [`ThemeError`] when the theme file exists but cannot be read or
/// parsed.
pub fn try_theme_json(name: &str) -> Result<Option<Cow<'static, str>>, ThemeError> {
    try_theme_json_from_dir(name, theme_dir().as_deref())
}

/// [`theme_json`] with an explicit directory instead of the environment.
#[must_use]
pub fn theme_json_from_dir(name: &str, dir: Option<&Path>) -> Option<Cow<'static, str>> {
    match try_theme_json_from_dir(name, dir) {
        Ok(theme) => theme,
        Err(_) => builtin_theme_json(name).map(Cow::Borrowed),
    }
}

/// [`try_theme_json`] with an explicit directory instead of the environment.
///
/// # Errors
///
/// Returns a [`ThemeError`] when the theme file exists but cannot be read or
/// parsed.
pub fn try_theme_json_from_dir(
    name: &str,
    dir: Option<&Path>,
) -> Result<Option<Cow<'static, str>>, ThemeError> {
    let embedded = builtin_theme_json(name);
    let source = resolve_theme(name, embedded, |name| {
        let path = dir?.join(format!("{name}.json"));
        path.is_file().then_some(path)
    });

    match source {
        ThemeSource::Disk(path) => {
            let text = std::fs::read_to_string(&path).map_err(|source| ThemeError::Read {
                path: path.clone(),
                source,
            })?;
            serde_json::from_str::<serde_json::Value>(&text)
                .map_err(|source| ThemeError::InvalidJson { path, source })?;
            Ok(Some(Cow::Owned(text)))
        }
        ThemeSource::Embedded => Ok(embedded.map(Cow::Borrowed)),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    /// Minimal temp directory without a dev-dependency.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "phoenix-agent-types-theme-{tag}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            drop(std::fs::remove_dir_all(&self.0));
        }
    }

    #[test]
    fn builtin_theme_files_parse_and_match_their_names() {
        for name in BUILTIN_THEME_NAMES {
            let raw = builtin_theme_json(name).unwrap();
            let value: serde_json::Value = serde_json::from_str(raw).expect("valid JSON");
            assert!(value["name"].is_string(), "{name} has a name");
            assert!(value["colors"].is_object(), "{name} has colors");
        }
    }

    #[test]
    fn theme_disk_file_wins_when_present_and_valid() {
        let dir = TempDir::new("disk-wins");
        let raw = r#"{"name":"disk-phoenix","colors":{}}"#;
        std::fs::write(dir.path().join("phoenix.json"), raw).expect("write theme");

        let loaded = theme_json_from_dir("phoenix", Some(dir.path())).expect("theme loads");
        assert_eq!(loaded.as_ref(), raw);
        assert!(matches!(loaded, Cow::Owned(_)));
    }

    #[test]
    fn theme_invalid_disk_json_falls_back_to_embedded() {
        let dir = TempDir::new("invalid");
        std::fs::write(dir.path().join("phoenix.json"), "{ not json").expect("write theme");

        let loaded = theme_json_from_dir("phoenix", Some(dir.path())).expect("theme loads");
        assert_eq!(loaded.as_ref(), PHOENIX_THEME_JSON);
        assert!(matches!(loaded, Cow::Borrowed(_)));

        let error = try_theme_json_from_dir("phoenix", Some(dir.path())).expect_err("invalid");
        assert!(error.to_string().contains("phoenix.json"), "{error}");
    }

    #[test]
    fn theme_missing_disk_file_falls_back_to_embedded() {
        let dir = TempDir::new("missing");
        let loaded = theme_json_from_dir("dark", Some(dir.path())).expect("theme loads");
        assert_eq!(loaded.as_ref(), DARK_THEME_JSON);
    }

    #[test]
    fn theme_unknown_name_returns_none() {
        let dir = TempDir::new("unknown");
        std::fs::write(dir.path().join("solarized.json"), r#"{"name":"solarized"}"#)
            .expect("write theme");

        assert!(theme_json_from_dir("solarized", Some(dir.path())).is_none());
        assert_eq!(
            try_theme_json_from_dir("solarized", Some(dir.path())).expect("no error"),
            None
        );
        assert!(theme_json_from_dir("solarized", None).is_none());
    }

    #[test]
    fn theme_embedded_fallback_when_no_dir() {
        for name in BUILTIN_THEME_NAMES {
            let loaded = theme_json_from_dir(name, None).expect("theme loads");
            assert_eq!(loaded.as_ref(), builtin_theme_json(name).unwrap());
            assert!(matches!(loaded, Cow::Borrowed(_)));
        }
    }

    #[test]
    fn theme_dir_env_wins_over_default_config_dir() {
        let env_dir = TempDir::new("env-dir");
        let config_dir = TempDir::new("config-dir");
        let env_path = env_dir.path().to_path_buf();
        let config_path = config_dir.path().to_path_buf();

        assert_eq!(
            theme_dir_from(Some(env_path.clone()), Some(config_path.clone())),
            Some(env_path)
        );
        assert_eq!(
            theme_dir_from(None, Some(config_path.clone())),
            Some(config_path.join(THEME_DIR_RELATIVE))
        );
        assert_eq!(
            theme_dir_from(Some(PathBuf::new()), Some(config_path.clone())),
            Some(config_path.join(THEME_DIR_RELATIVE)),
            "an empty override is ignored"
        );
        assert_eq!(theme_dir_from(None, None), None);
    }

    #[test]
    fn theme_resolve_prefers_disk_then_embedded() {
        let dir = TempDir::new("resolve");
        let disk = dir.path().join("phoenix.json");

        assert_eq!(
            resolve_theme("phoenix", Some(PHOENIX_THEME_JSON), |_| Some(disk.clone())),
            ThemeSource::Disk(disk)
        );
        assert_eq!(
            resolve_theme("phoenix", Some(PHOENIX_THEME_JSON), |_| None),
            ThemeSource::Embedded
        );
        assert_eq!(
            resolve_theme("solarized", None, |_| Some(
                dir.path().join("solarized.json")
            )),
            ThemeSource::Embedded,
            "unknown names are not served from disk"
        );
    }
}
