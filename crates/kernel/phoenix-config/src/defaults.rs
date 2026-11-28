//! File-backed values for the small literals used by the `#[serde(default = ...)]`
//! functions in this crate.
//!
//! The TOML files live in `config/defaults/` at the workspace root. Each file
//! contains a single `[defaults]` table whose keys are the serde default
//! function names with the `default_` prefix removed, e.g.
//! `default_peer_agent_turn_limit` is stored as `defaults.peer_agent_turn_limit`.
//!
//! Looking up a key that is not present (or running with no config directory at
//! all) is a no-op: [`configured`] simply returns the original Rust literal
//! passed by the caller, so behaviour is byte-for-byte identical to before the
//! files were introduced.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde::de::{DeserializeOwned, IntoDeserializer};
use serde::Deserialize;

/// Environment variable that, when set, is the *only* directory consulted.
/// A missing directory is reported and yields an empty map; discovery is not
/// attempted as a fallback.
const DEFAULTS_DIR_ENV: &str = "PHOENIX_DEFAULTS_DIR";

/// Cached parsed maps, keyed by the directory they were loaded from. Keying by
/// path (rather than a single global map) keeps tests with temporary override
/// directories deterministic while still using `OnceLock` for the hot path.
static CACHE: OnceLock<Mutex<HashMap<PathBuf, Arc<HashMap<String, toml::Value>>>>> =
    OnceLock::new();

/// Resolve the directory that supplies default values.
fn source_dir() -> Option<PathBuf> {
    if let Some(dir) = env::var_os(DEFAULTS_DIR_ENV) {
        // An explicit override is authoritative, even when it does not exist.
        return Some(PathBuf::from(dir));
    }

    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(cwd) = env::current_dir() {
        roots.extend(cwd.ancestors().map(Path::to_path_buf));
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(parent) = exe.parent() {
            roots.extend(parent.ancestors().map(Path::to_path_buf));
        }
    }

    roots
        .into_iter()
        .map(|root| root.join("config").join("defaults"))
        .find(|candidate| candidate.is_dir())
}

/// Recursively flatten a TOML table into dotted keys.
fn flatten(
    prefix: &str,
    table: &toml::map::Map<String, toml::Value>,
    out: &mut HashMap<String, toml::Value>,
) {
    for (key, value) in table {
        let dotted = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };
        match value {
            toml::Value::Table(nested) => flatten(&dotted, nested, out),
            _ => {
                out.insert(dotted, value.clone());
            }
        }
    }
}

/// Parse every `*.toml` file in `dir` into a flat key/value map.
fn load_from_dir(dir: &Path) -> HashMap<String, toml::Value> {
    let mut values = HashMap::new();

    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            if env::var_os(DEFAULTS_DIR_ENV).is_some() {
                tracing::warn!(%error, dir = %dir.display(), "PHOENIX_DEFAULTS_DIR is missing or unreadable; using no file defaults");
            }
            return values;
        }
    };

    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("toml"))
        .collect();
    files.sort();

    for path in files {
        let contents = match fs::read_to_string(&path) {
            Ok(contents) => contents,
            Err(error) => {
                tracing::warn!(%error, file = %path.display(), "skipping unreadable default file");
                continue;
            }
        };
        match contents.parse::<toml::Value>() {
            Ok(toml::Value::Table(table)) => flatten("", &table, &mut values),
            Ok(_) => {
                tracing::warn!(file = %path.display(), "default file is not a TOML table; skipping")
            }
            Err(error) => {
                tracing::warn!(%error, file = %path.display(), "invalid TOML in default file; skipping")
            }
        }
    }

    values
}

/// Return the cached map for a directory, populating it on first use.
fn cached(dir: &Path) -> Arc<HashMap<String, toml::Value>> {
    let store = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = store.lock() {
        if let Some(values) = guard.get(dir) {
            return Arc::clone(values);
        }
        let values = Arc::new(load_from_dir(dir));
        guard.insert(dir.to_path_buf(), Arc::clone(&values));
        values
    } else {
        // Poisoned mutex: still return correct values, just without caching.
        Arc::new(load_from_dir(dir))
    }
}

fn lookup<'de, T: Deserialize<'de>>(values: &HashMap<String, toml::Value>, key: &str) -> Option<T> {
    let value = values.get(key)?.clone();
    T::deserialize(value.into_deserializer()).ok()
}

fn configured_from_map<T: DeserializeOwned>(
    values: &HashMap<String, toml::Value>,
    key: &str,
    fallback: T,
) -> T {
    lookup(values, key).unwrap_or(fallback)
}

/// Read a configured default of type `T`, or `None` when it is not configured.
pub fn get<'de, T: Deserialize<'de>>(key: &str) -> Option<T> {
    let dir = source_dir()?;
    let values = cached(&dir);
    lookup(&values, key)
}

/// Read a configured default of type `T`, falling back to `fallback` when no
/// value is configured. This is the function used by the generated
/// `#[serde(default = ...)]` bodies in `lib.rs`.
pub fn configured<T: DeserializeOwned>(key: &str, fallback: T) -> T {
    let dir = match source_dir() {
        Some(dir) => dir,
        None => return fallback,
    };
    let values = cached(&dir);
    configured_from_map(&values, key, fallback)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tests that touch the process environment or the global cache take this
    /// lock so they cannot observe each other's overrides.
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    /// Keys chosen to exercise every TOML type used by the generated files.
    const OVERRIDE_TOML: &str = r#"
[defaults]
peer_agent_turn_limit = 12
service_startup_grace_seconds = 99
harness_split = "custom"
harness_modes = ["agg", "deep"]
python_enabled = false
service_backoff_multiplier = 3.5
brain_root = "/tmp/custom-brain"
service_log_max_bytes = 123456
cognition_w_recency = 0.9
harness_max_steps = 77
autonomy_tick_seconds = 45
memory_retrieval_limit = 9
"#;

    #[test]
    fn empty_map_returns_fallback() {
        let _guard = TEST_LOCK.lock().unwrap();
        let values = HashMap::new();

        assert_eq!(
            configured_from_map(&values, "defaults.max_steps", 60usize),
            60
        );
        assert_eq!(
            configured_from_map(&values, "defaults.python_enabled", true),
            true
        );
        assert_eq!(
            configured_from_map(&values, "defaults.harness_split", "all".to_string()),
            "all"
        );
        assert_eq!(lookup::<usize>(&values, "defaults.max_steps"), None);

        // The public API with a key that is never configured.
        assert_eq!(configured("__phoenix_absent_default__", 42u32), 42);
        assert_eq!(get::<u32>("__phoenix_absent_default__"), None);
    }

    #[test]
    fn missing_directory_yields_no_values() {
        let _guard = TEST_LOCK.lock().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let missing = temp.path().join("does-not-exist");
        assert!(load_from_dir(&missing).is_empty());
    }

    #[test]
    fn overrides_change_values_across_types() {
        let _guard = TEST_LOCK.lock().unwrap();
        let temp = tempfile::tempdir().unwrap();
        fs::write(temp.path().join("override.toml"), OVERRIDE_TOML).unwrap();
        let values = load_from_dir(temp.path());

        // usize / u64 / u32
        assert_eq!(
            lookup::<usize>(&values, "defaults.peer_agent_turn_limit"),
            Some(12)
        );
        assert_eq!(
            lookup::<u64>(&values, "defaults.service_startup_grace_seconds"),
            Some(99)
        );
        assert_eq!(
            lookup::<u32>(&values, "defaults.autonomy_tick_seconds"),
            Some(45)
        );
        // String
        assert_eq!(
            lookup::<String>(&values, "defaults.harness_split"),
            Some("custom".to_string())
        );
        // Vec<String>
        assert_eq!(
            lookup::<Vec<String>>(&values, "defaults.harness_modes"),
            Some(vec!["agg".to_string(), "deep".to_string()])
        );
        // bool
        assert_eq!(
            lookup::<bool>(&values, "defaults.python_enabled"),
            Some(false)
        );
        // f64
        assert_eq!(
            lookup::<f64>(&values, "defaults.service_backoff_multiplier"),
            Some(3.5)
        );
        assert_eq!(
            lookup::<f64>(&values, "defaults.cognition_w_recency"),
            Some(0.9)
        );
        // PathBuf
        assert_eq!(
            lookup::<PathBuf>(&values, "defaults.brain_root"),
            Some(PathBuf::from("/tmp/custom-brain"))
        );
        // Large integer (log max bytes)
        assert_eq!(
            lookup::<u64>(&values, "defaults.service_log_max_bytes"),
            Some(123_456)
        );
        // A second usize key, to confirm keys are independent.
        assert_eq!(
            lookup::<usize>(&values, "defaults.harness_max_steps"),
            Some(77)
        );
        // An unconfigured key still falls back.
        assert_eq!(
            configured_from_map(&values, "defaults.peer_pair_attempts", 5u32),
            5
        );
    }

    #[test]
    fn env_override_is_authoritative() {
        let _guard = TEST_LOCK.lock().unwrap();
        let temp = tempfile::tempdir().unwrap();
        fs::write(temp.path().join("override.toml"), OVERRIDE_TOML).unwrap();

        env::set_var(DEFAULTS_DIR_ENV, temp.path());
        let result = get::<usize>("defaults.peer_agent_turn_limit");
        env::remove_var(DEFAULTS_DIR_ENV);
        assert_eq!(result, Some(12));

        // A missing override directory must not fall back to discovery.
        let missing = temp.path().join("missing");
        env::set_var(DEFAULTS_DIR_ENV, &missing);
        let result = get::<usize>("defaults.peer_agent_turn_limit");
        let result_fallback = configured("defaults.peer_agent_turn_limit", 4usize);
        env::remove_var(DEFAULTS_DIR_ENV);
        assert_eq!(result, None);
        assert_eq!(result_fallback, 4);
    }

    #[test]
    fn generated_toml_matches_lib_rs_wrappers() {
        let _guard = TEST_LOCK.lock().unwrap();
        let crate_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let workspace = crate_dir
            .parent()
            .and_then(Path::parent)
            .expect("crate dir has two parents");
        let defaults_dir = workspace.join("config").join("defaults");
        let lib = fs::read_to_string(crate_dir.join("src").join("lib.rs")).unwrap();

        let mut from_lib = Vec::new();
        let marker = r#"crate::defaults::configured(""#;
        let mut rest = lib.as_str();
        while let Some(pos) = rest.find(marker) {
            let after = &rest[pos + marker.len()..];
            let end = after.find('"').expect("closing quote");
            from_lib.push(after[..end].to_string());
            rest = &after[end + 1..];
        }

        let mut from_toml = Vec::new();
        for entry in fs::read_dir(&defaults_dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("toml") {
                continue;
            }
            let text = fs::read_to_string(&path).unwrap();
            let parsed: toml::Value = text.parse().unwrap();
            let Some(table) = parsed.get("defaults").and_then(toml::Value::as_table) else {
                panic!("{} has no [defaults] table", path.display());
            };
            for key in table.keys() {
                from_toml.push(format!("defaults.{key}"));
            }
        }

        from_lib.sort();
        from_toml.sort();
        assert_eq!(
            from_lib.len(),
            from_toml.len(),
            "wrappers in lib.rs ({}) vs keys in TOML ({})",
            from_lib.len(),
            from_toml.len()
        );
        assert_eq!(
            from_lib, from_toml,
            "each wrapper must have exactly one TOML key"
        );
        assert!(from_lib.len() >= 190, "expected ~199 externalized defaults");

        // The intentionally-unconverted defaults must remain untouched.
        assert!(lib.contains("fn default_port() -> u16 {\n    crate::ports::phoenix_port()"));
        assert!(lib.contains(
            "fn default_service_store_bind() -> String {\n    crate::ports::service_store_bind()"
        ));
        assert!(lib.contains("const fn default_voice_max_sessions()"));
    }

    /// Value-level counterpart to `generated_toml_matches_lib_rs_wrappers`:
    /// the generated TOML files must still mirror the Rust literals handed to
    /// `crate::defaults::configured` for a representative set of keys.
    #[test]
    fn defaults_values_match_rust_literals_when_available() {
        let _guard = TEST_LOCK.lock().unwrap();
        let crate_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let workspace = crate_dir
            .parent()
            .and_then(Path::parent)
            .expect("crate dir has two parents");
        let defaults_dir = workspace.join("config").join("defaults");

        struct DefaultsDirGuard(Option<std::ffi::OsString>);
        impl Drop for DefaultsDirGuard {
            fn drop(&mut self) {
                match &self.0 {
                    Some(value) => env::set_var(DEFAULTS_DIR_ENV, value),
                    None => env::remove_var(DEFAULTS_DIR_ENV),
                }
            }
        }
        let _dir_guard = DefaultsDirGuard(env::var_os(DEFAULTS_DIR_ENV));
        env::set_var(DEFAULTS_DIR_ENV, &defaults_dir);

        fn assert_literal<T>(key: &str, literal: T)
        where
            T: DeserializeOwned + PartialEq + std::fmt::Debug + Clone,
        {
            assert_eq!(
                configured(key, literal.clone()),
                literal,
                "configured({key}) diverged from its Rust literal"
            );
            assert_eq!(
                get::<T>(key),
                Some(literal.clone()),
                "TOML has no value for {key} matching the Rust literal"
            );
        }

        assert_literal("defaults.peer_agent_turn_limit", 4usize);
        assert_literal("defaults.harness_split", "all".to_string());
        assert_literal("defaults.harness_modes", vec!["agg".to_string()]);
        assert_literal("defaults.service_enabled", true);
        assert_literal("defaults.service_backoff_multiplier", 2.0f64);
        assert_literal("defaults.brain_root", PathBuf::from("brain"));
        assert_literal("defaults.service_log_max_bytes", 64u64 * 1024 * 1024);
        assert_literal("defaults.harness_max_steps", 24usize);
    }
}
