//! Runtime loaders for the model and provider-profile catalogues.
//!
//! LEGACY (superseded by `config/models.toml` + `config/providers.toml` via
//! `model_config`, and by the operator tier — see `model_authority.rs`): the
//! `config/catalogs/models.yaml` / `profiles.toml` files named below were
//! deleted in the Wave-3 migration, so tier 2 finds nothing on disk and the
//! packaged blobs are the effective source. Kept only for the
//! `PHOENIX_MODEL_CONFIG_V2=off` rollback path; removed at S5 stage C.
//!
//! Both catalogues are optional external files under `config/catalogs/`. The
//! loaders prefer, in order:
//!
//! 1. `PHOENIX_MODEL_CATALOG_FILE` / `PHOENIX_PROFILE_CATALOG_FILE`
//! 2. `config/catalogs/models.yaml` / `config/catalogs/profiles.toml`, found by
//!    walking ancestor directories of the current directory, the executable and
//!    the crate manifest directory
//! 3. the packaged `include_str!` blobs kept in `lib.rs` and `profile.rs`
//!
//! Results are cached in `OnceLock`s. An explicit env override is authoritative:
//! if it points at a missing or unreadable file the packaged blob is used rather
//! than silently loading a different file discovered elsewhere on disk.

use std::env;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Environment override for the model catalogue file.
pub const MODEL_CATALOG_ENV: &str = "PHOENIX_MODEL_CATALOG_FILE";
/// Environment override for the provider profile catalogue file.
pub const PROFILE_CATALOG_ENV: &str = "PHOENIX_PROFILE_CATALOG_FILE";

const MODEL_CATALOG_RELATIVE: &str = "config/catalogs/models.yaml";
const PROFILE_CATALOG_RELATIVE: &str = "config/catalogs/profiles.toml";

static MODEL_CATALOG_TEXT: OnceLock<String> = OnceLock::new();
static PROFILE_CATALOG_TEXT: OnceLock<String> = OnceLock::new();

/// Roots searched for `config/catalogs/*` when no env override is set.
fn discovery_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(cwd) = env::current_dir() {
        roots.extend(cwd.ancestors().map(Path::to_path_buf));
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(parent) = exe.parent() {
            roots.extend(parent.ancestors().map(Path::to_path_buf));
        }
    }
    // `CARGO_MANIFEST_DIR` is baked in at compile time; walking its ancestors
    // reaches the workspace root both in `cargo test` and when running from a
    // source checkout.
    roots.extend(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .map(Path::to_path_buf),
    );
    if let Some(home) = env::var_os("PHOENIX_HOME") {
        if !home.is_empty() {
            roots.push(PathBuf::from(home));
        }
    }
    roots
}

/// Resolve catalogue text without touching the cached accessors.
///
/// This is kept separate from [`model_catalog_text`] and
/// [`provider_profiles_text`] so it can be exercised with temporary files and
/// env overrides without poisoning a process-wide `OnceLock`.
fn resolve_text(env_var: &str, relative_path: &str, embedded: &'static str) -> String {
    if let Some(path) = env::var_os(env_var) {
        let path = PathBuf::from(path);
        if !path.as_os_str().is_empty() {
            // An explicit override is authoritative. A missing/unreadable file
            // degrades to the packaged blob instead of picking up an unrelated
            // file that happens to be discoverable on disk.
            return std::fs::read_to_string(&path).unwrap_or_else(|_| embedded.to_owned());
        }
    }

    discovery_roots()
        .into_iter()
        .map(|root| root.join(relative_path))
        .find(|candidate| candidate.is_file())
        .and_then(|path| std::fs::read_to_string(&path).ok())
        .unwrap_or_else(|| embedded.to_owned())
}

/// The model catalogue text: external file when available, otherwise the
/// packaged `BUILTIN_MODEL_CATALOG` blob.
pub fn model_catalog_text() -> &'static str {
    MODEL_CATALOG_TEXT
        .get_or_init(|| {
            resolve_text(
                MODEL_CATALOG_ENV,
                MODEL_CATALOG_RELATIVE,
                crate::BUILTIN_MODEL_CATALOG,
            )
        })
        .as_str()
}

/// The provider profile catalogue text: external file when available,
/// otherwise the packaged `BUILTIN_PROFILES` blob.
pub fn provider_profiles_text() -> &'static str {
    PROFILE_CATALOG_TEXT
        .get_or_init(|| {
            resolve_text(
                PROFILE_CATALOG_ENV,
                PROFILE_CATALOG_RELATIVE,
                crate::profile::BUILTIN_PROFILES,
            )
        })
        .as_str()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn restore_env(name: &str, previous: Option<std::ffi::OsString>) {
        match previous {
            Some(value) => env::set_var(name, value),
            None => env::remove_var(name),
        }
    }

    // Dedicated env vars keep these tests from racing with production callers
    // of `provider_profiles_text()` when the test harness runs in parallel.
    const TEST_MODEL_ENV: &str = "PHOENIX_TEST_MODEL_CATALOG_OVERRIDE";
    const TEST_PROFILE_ENV: &str = "PHOENIX_TEST_PROFILE_CATALOG_OVERRIDE";

    #[test]
    fn a_missing_override_falls_back_to_the_empty_legacy_constant() {
        assert_eq!(MODEL_CATALOG_ENV, "PHOENIX_MODEL_CATALOG_FILE");
        let dir = tempfile::tempdir().expect("create temp dir");
        let missing = dir.path().join("missing-model-catalog.yaml");
        let previous = env::var_os(TEST_MODEL_ENV);

        env::set_var(TEST_MODEL_ENV, &missing);
        let resolved = resolve_text(
            TEST_MODEL_ENV,
            MODEL_CATALOG_RELATIVE,
            crate::BUILTIN_MODEL_CATALOG,
        );
        restore_env(TEST_MODEL_ENV, previous);

        assert_eq!(resolved, crate::BUILTIN_MODEL_CATALOG);
    }

    #[test]
    fn an_override_returns_the_file_contents() {
        assert_eq!(PROFILE_CATALOG_ENV, "PHOENIX_PROFILE_CATALOG_FILE");
        let dir = tempfile::tempdir().expect("create temp dir");
        let file = dir.path().join("profiles.toml");
        let expected = "[[provider]]\nname = \"test-sentinel\"\n";
        std::fs::write(&file, expected).expect("write temp catalogue");
        let previous = env::var_os(TEST_PROFILE_ENV);

        env::set_var(TEST_PROFILE_ENV, &file);
        let resolved = resolve_text(
            TEST_PROFILE_ENV,
            PROFILE_CATALOG_RELATIVE,
            crate::profile::BUILTIN_PROFILES,
        );
        restore_env(TEST_PROFILE_ENV, previous);

        assert_eq!(resolved, expected);
    }
}
