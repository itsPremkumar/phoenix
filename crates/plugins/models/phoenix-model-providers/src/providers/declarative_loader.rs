//! Optional runtime loader for the on-disk provider definition catalog.
//!
//! This module is purely additive: the embedded `FIXED_PROVIDERS` definitions
//! and `fixed_provider_configs()` remain unchanged and are still the fallback
//! for every existing call site. The loader makes the config-driven source
//! available so a later pass can switch over without touching those callers.

use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use crate::providers::declarative::{deserialize_provider_config, DeclarativeProviderConfig};

/// Environment variable that overrides the provider catalog directory.
pub const CATALOG_DIR_ENV: &str = "PHOENIX_PROVIDER_CATALOG_DIR";

/// Location of the catalog relative to the repository root / executable parent.
pub const CATALOG_RELATIVE_PATH: &str = "config/catalogs/providers";

static CONFIG_PROVIDER_DEFINITIONS: OnceLock<Vec<DeclarativeProviderConfig>> = OnceLock::new();

/// Returns the provider definitions discovered in the on-disk catalog.
///
/// The lookup is performed once and cached for the lifetime of the process.
/// When no catalog directory can be read, an empty slice is returned (with a
/// warning) and callers should keep using the embedded definitions as the
/// fallback. Discovery order is:
///
/// 1. `PHOENIX_PROVIDER_CATALOG_DIR`, when set (no fallback if it is missing).
/// 2. `config/catalogs/providers/` under the current directory or any parent.
/// 3. The same relative path under the current executable's parent ancestors.
pub fn config_provider_definitions() -> &'static [DeclarativeProviderConfig] {
    CONFIG_PROVIDER_DEFINITIONS
        .get_or_init(|| {
            load_config_provider_definitions_from_env(std::env::var_os(CATALOG_DIR_ENV).as_deref())
        })
        .as_slice()
}

fn load_config_provider_definitions_from_env(
    env_value: Option<&OsStr>,
) -> Vec<DeclarativeProviderConfig> {
    match env_value {
        Some(value) => load_from_dir(Path::new(value)),
        None => load_from_candidates(),
    }
}

fn load_from_candidates() -> Vec<DeclarativeProviderConfig> {
    for dir in catalog_dir_candidates() {
        if !dir.is_dir() {
            continue;
        }
        let definitions = load_from_dir(&dir);
        if !definitions.is_empty() {
            return definitions;
        }
    }

    tracing::warn!(
        relative_path = CATALOG_RELATIVE_PATH,
        "No provider definition catalog found; using embedded provider definitions"
    );
    Vec::new()
}

fn catalog_dir_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();

    if let Ok(cwd) = std::env::current_dir() {
        for ancestor in cwd.ancestors() {
            candidates.push(ancestor.join(CATALOG_RELATIVE_PATH));
        }
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            for ancestor in parent.ancestors() {
                candidates.push(ancestor.join(CATALOG_RELATIVE_PATH));
            }
        }
    }

    candidates
}

fn load_from_dir(dir: &Path) -> Vec<DeclarativeProviderConfig> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            tracing::warn!(
                dir = %dir.display(),
                %error,
                "Unable to read provider definition catalog; using embedded provider definitions"
            );
            return Vec::new();
        }
    };

    let mut json_paths = Vec::new();
    for entry in entries {
        match entry {
            Ok(entry) => {
                let path = entry.path();
                if path.extension().and_then(OsStr::to_str) == Some("json") {
                    json_paths.push(path);
                }
            }
            Err(error) => {
                tracing::warn!(
                    dir = %dir.display(),
                    %error,
                    "Unable to read an entry in the provider definition catalog"
                );
            }
        }
    }
    json_paths.sort();

    let mut definitions = Vec::with_capacity(json_paths.len());
    for path in json_paths {
        let content = match std::fs::read_to_string(&path) {
            Ok(content) => content,
            Err(error) => {
                tracing::warn!(
                    path = %path.display(),
                    %error,
                    "Unable to read provider definition; skipping"
                );
                continue;
            }
        };
        match deserialize_provider_config(&content) {
            Ok(config) => definitions.push(config),
            Err(error) => {
                tracing::warn!(
                    path = %path.display(),
                    %error,
                    "Unable to parse provider definition; skipping"
                );
            }
        }
    }
    definitions
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_catalog_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(4)
            .expect("provider crate should live four levels below the repository root")
            .join(CATALOG_RELATIVE_PATH)
    }

    #[test]
    fn copied_catalog_definitions_match_embedded_originals() {
        let dir = repo_catalog_dir();
        let mut embedded_count = 0;

        for file in crate::providers::declarative::FIXED_PROVIDERS.files() {
            if file.path().extension().and_then(OsStr::to_str) != Some("json") {
                continue;
            }
            let name = file
                .path()
                .file_name()
                .expect("embedded definition should have a file name");
            let copied = std::fs::read(dir.join(name)).unwrap_or_else(|error| {
                panic!(
                    "missing copied catalog file {}: {error}",
                    name.to_string_lossy()
                )
            });
            assert_eq!(
                copied.as_slice(),
                file.contents(),
                "copied catalog file {} differs from the embedded definition",
                name.to_string_lossy()
            );
            embedded_count += 1;
        }

        let copied_count = std::fs::read_dir(&dir)
            .expect("catalog directory should be readable")
            .filter_map(Result::ok)
            .filter(|entry| entry.path().extension().and_then(OsStr::to_str) == Some("json"))
            .count();
        assert_eq!(
            copied_count, embedded_count,
            "copied catalog file count differs from the embedded definition count"
        );
        assert!(embedded_count > 0, "no embedded provider definitions found");
    }

    #[test]
    fn missing_catalog_dir_from_env_returns_empty() {
        let missing = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("definitely-missing-provider-catalog");
        let definitions = load_config_provider_definitions_from_env(Some(missing.as_os_str()));
        assert!(definitions.is_empty());
    }
}
