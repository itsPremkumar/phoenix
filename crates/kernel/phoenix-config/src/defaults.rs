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
type DirectoryCache = Mutex<HashMap<PathBuf, Arc<HashMap<String, toml::Value>>>>;

static CACHE: OnceLock<DirectoryCache> = OnceLock::new();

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
        load_file(&path, &mut values);
    }

    values
}

/// Parse one default TOML file into `values`, warning and skipping on failure.
fn load_file(path: &Path, values: &mut HashMap<String, toml::Value>) {
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) => {
            tracing::warn!(%error, file = %path.display(), "skipping unreadable default file");
            return;
        }
    };
    match toml::from_str::<toml::Value>(&contents) {
        Ok(toml::Value::Table(table)) => flatten("", &table, values),
        Ok(_) => {
            tracing::warn!(file = %path.display(), "default file is not a TOML table; skipping");
        }
        Err(error) => {
            tracing::warn!(%error, file = %path.display(), "invalid TOML in default file; skipping");
        }
    }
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
#[must_use]
pub fn get<'de, T: Deserialize<'de>>(key: &str) -> Option<T> {
    let dir = source_dir()?;
    let values = cached(&dir);
    lookup(&values, key)
}

/// Read a configured default of type `T`, falling back to `fallback` when no
/// value is configured. This is the function used by the generated
/// `#[serde(default = ...)]` bodies in `lib.rs`.
pub fn configured<T: DeserializeOwned>(key: &str, fallback: T) -> T {
    let Some(dir) = source_dir() else {
        return fallback;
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
service_startup_grace_seconds = 120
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
        assert!(configured_from_map(
            &values,
            "defaults.python_enabled",
            true
        ));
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
            Some(120)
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
        // crates/kernel/phoenix-config -> workspace root.
        let workspace = crate_dir.join("../../..");
        let defaults_dir = workspace.join("config").join("defaults");
        let lib = fs::read_to_string(crate_dir.join("src").join("lib.rs")).unwrap();

        let mut from_lib = Vec::new();
        let mut calls = Vec::new();
        extract_default_calls(&lib, &mut calls);
        from_lib.extend(calls.into_iter().map(|(key, _)| key));

        let mut from_toml = Vec::new();
        for entry in fs::read_dir(&defaults_dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("toml") {
                continue;
            }
            let text = fs::read_to_string(&path).unwrap();
            let parsed: toml::Value = toml::from_str(&text).unwrap();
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
        assert!(lib.contains("fn default_port() -> u16 {\n    ports::phoenix_port()"));
        assert!(lib.contains(
            "fn default_service_store_bind() -> String {\n    ports::service_store_bind()"
        ));
        assert!(lib.contains("const fn default_voice_max_sessions()"));
    }

    /// A type-aware value from either side of the parity check. Comparing this
    /// (rather than a key name or a raw literal string) is what makes the check
    /// value-level: `64 * 1024 * 1024` and `67108864` compare equal, while a
    /// genuine drift such as `900` vs `120` does not.
    #[derive(Debug, Clone, PartialEq)]
    enum Canon {
        Int(i128),
        Float(String),
        Bool(bool),
        Str(String),
        Array(Vec<Canon>),
        Unknown(String),
    }

    fn canon_toml(value: &toml::Value) -> Canon {
        match value {
            toml::Value::Integer(value) => Canon::Int(i128::from(*value)),
            toml::Value::Float(value) => Canon::Float(value.to_string()),
            toml::Value::Boolean(value) => Canon::Bool(*value),
            toml::Value::String(value) => Canon::Str(value.clone()),
            toml::Value::Array(values) => Canon::Array(values.iter().map(canon_toml).collect()),
            other => Canon::Unknown(format!("{other:?}")),
        }
    }

    /// Drop whitespace outside string literals so the multi-line array
    /// fallbacks used by `lib.rs` parse the same way as their single-line form.
    fn compact_rust_expr(expr: &str) -> String {
        let mut out = String::new();
        let mut in_string = false;
        let mut escaped = false;
        for ch in expr.chars() {
            if in_string {
                out.push(ch);
                if escaped {
                    escaped = false;
                } else if ch == '"' {
                    in_string = false;
                } else {
                    escaped = ch == '\\';
                }
                continue;
            }
            if ch == '"' {
                in_string = true;
            }
            if !ch.is_whitespace() {
                out.push(ch);
            }
        }
        out
    }

    fn strip_conversions(mut expr: &str) -> &str {
        loop {
            // Longest first: the array fallbacks use a three-method chain.
            if let Some(rest) = expr.strip_suffix(".into_iter().map(str::to_string).collect()") {
                expr = rest;
            } else if let Some(rest) = expr.strip_suffix(".into()") {
                expr = rest;
            } else if let Some(rest) = expr.strip_suffix(".to_string()") {
                expr = rest;
            } else if let Some(rest) = expr.strip_suffix(".to_owned()") {
                expr = rest;
            } else if let Some(rest) = expr.strip_suffix(".collect()") {
                expr = rest;
            } else if let Some(inner) = expr
                .strip_prefix("String::from(")
                .and_then(|rest| rest.strip_suffix(')'))
            {
                expr = inner;
            } else if let Some(inner) = expr
                .strip_prefix("PathBuf::from(")
                .and_then(|rest| rest.strip_suffix(')'))
            {
                expr = inner;
            } else {
                return expr;
            }
        }
    }

    fn split_items(inner: &str) -> Vec<&str> {
        let mut out = Vec::new();
        let mut depth = 0i32;
        let mut start = 0usize;
        let mut in_string = false;
        let mut escaped = false;
        for (index, ch) in inner.char_indices() {
            if in_string {
                if escaped {
                    escaped = false;
                } else if ch == '"' {
                    in_string = false;
                } else {
                    escaped = ch == '\\';
                }
                continue;
            }
            match ch {
                '"' => in_string = true,
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                ',' if depth == 0 => {
                    out.push(inner[start..index].trim());
                    start = index + 1;
                }
                _ => {}
            }
        }
        if start < inner.len() {
            out.push(inner[start..].trim());
        }
        out.into_iter().filter(|item| !item.is_empty()).collect()
    }

    fn eval_integer(expr: &str) -> Option<i128> {
        if expr.contains('.') {
            // Floats are handled by `expr.parse::<f64>()` in `canon_rust`.
            return None;
        }
        let cleaned: String = expr
            .chars()
            .filter(|ch| ch.is_ascii_digit() || matches!(ch, '_' | '+' | '-' | '*' | '/'))
            .collect();
        if cleaned.is_empty() {
            return None;
        }
        let mut value: i128 = 0;
        let mut op = '+';
        let mut digits = String::new();
        for ch in cleaned.chars() {
            if ch.is_ascii_digit() || ch == '_' {
                digits.push(ch);
                continue;
            }
            let atom = digits.replace('_', "").parse::<i128>().ok()?;
            digits.clear();
            value = match op {
                '+' => value.checked_add(atom)?,
                '-' => value.checked_sub(atom)?,
                '*' => value.checked_mul(atom)?,
                '/' => value.checked_div(atom)?,
                _ => return None,
            };
            op = ch;
        }
        let atom = digits.replace('_', "").parse::<i128>().ok()?;
        match op {
            '+' => Some(value.checked_add(atom)?),
            '-' => Some(value.checked_sub(atom)?),
            '*' => Some(value.checked_mul(atom)?),
            '/' => Some(value.checked_div(atom)?),
            _ => None,
        }
    }

    fn pascal_to_snake(value: &str) -> String {
        let mut out = String::new();
        for (index, ch) in value.chars().enumerate() {
            if ch.is_uppercase() && index > 0 {
                out.push('_');
            }
            out.extend(ch.to_lowercase());
        }
        out
    }

    fn canon_rust(expr: &str) -> Canon {
        // One fallback is a symbolic constant from another crate; evaluate it
        // with the real constant rather than treating the identifier as a value.
        const SYMBOLIC_VALUES: &[(&str, &str)] = &[(
            "phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE",
            phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
        )];
        let compact = compact_rust_expr(expr);
        let expr = strip_conversions(&compact);

        if let Some(inner) = expr.strip_prefix("vec![").and_then(|s| s.strip_suffix(']')) {
            return Canon::Array(split_items(inner).into_iter().map(canon_rust).collect());
        }
        if let Some(inner) = expr.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            return Canon::Array(split_items(inner).into_iter().map(canon_rust).collect());
        }
        if expr.starts_with('"') && expr.ends_with('"') {
            return serde_json::from_str::<String>(expr)
                .map_or_else(|_| Canon::Unknown(expr.to_string()), Canon::Str);
        }
        match expr {
            "true" => return Canon::Bool(true),
            "false" => return Canon::Bool(false),
            _ => {}
        }

        // One fallback is a symbolic constant from another crate; evaluate it
        // with the real constant rather than treating the identifier as a value.
        for (name, value) in SYMBOLIC_VALUES {
            if expr == *name {
                return Canon::Str((*value).to_string());
            }
        }
        if expr == "phoenix_security::credential_pool::UNAUTHORIZED_COOLDOWN.as_secs()" {
            return Canon::Int(i128::from(
                phoenix_security::credential_pool::UNAUTHORIZED_COOLDOWN.as_secs(),
            ));
        }
        if let Some((_, variant)) = expr.rsplit_once("::") {
            // serde renames enum variants with `rename_all = "snake_case"`.
            return Canon::Str(pascal_to_snake(variant));
        }
        if let Some(value) = eval_integer(expr) {
            return Canon::Int(value);
        }
        if let Ok(value) = expr.parse::<f64>() {
            return Canon::Float(value.to_string());
        }
        Canon::Unknown(expr.to_string())
    }

    /// Extract `(key, fallback expression)` from every
    /// `defaults::configured("defaults.key", <literal>)` call site.
    fn extract_default_calls(source: &str, out: &mut Vec<(String, String)>) {
        const MARKER: &str = "defaults::configured(";
        let mut rest = source;
        while let Some(position) = rest.find(MARKER) {
            // rustfmt may put the key on the line after the call's `(`, so
            // skip whitespace before requiring the opening quote.
            let after = rest[position + MARKER.len()..].trim_start();
            let Some(after) = after.strip_prefix('"') else {
                rest = after;
                continue;
            };
            let Some(end) = after.find('"') else { break };
            let key = &after[..end];
            let after_key = &after[end + 1..];
            let Some(comma) = after_key.find(',') else {
                break;
            };
            if !key.starts_with("defaults.") {
                rest = &after_key[comma + 1..];
                continue;
            }
            let raw_expr = &after_key[comma + 1..];
            let mut depth = 1i32;
            let mut in_string = false;
            let mut escaped = false;
            let mut close = None;
            for (offset, ch) in raw_expr.char_indices() {
                if in_string {
                    if escaped {
                        escaped = false;
                    } else if ch == '"' {
                        in_string = false;
                    } else {
                        escaped = ch == '\\';
                    }
                    continue;
                }
                match ch {
                    '"' => in_string = true,
                    '(' | '[' | '{' => depth += 1,
                    ')' | ']' | '}' => {
                        depth -= 1;
                        if depth == 0 {
                            close = Some(offset);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let Some(close) = close else { break };
            // A trailing comma before the closing paren is punctuation, not
            // part of the fallback expression.
            let expr = raw_expr[..close].trim();
            let expr = expr.strip_suffix(',').unwrap_or(expr).trim();
            out.push((key.to_string(), expr.to_string()));
            rest = &raw_expr[close + 1..];
        }
    }

    /// Value-level counterpart to `generated_toml_matches_lib_rs_wrappers`.
    /// Every generated key is compared to the *value* of its Rust fallback
    /// literal, not just to its name. `config/defaults` is the source of truth:
    /// if this test fails, update the Rust literal in `lib.rs`, never the TOML.
    #[test]
    fn defaults_values_match_rust_literals_for_all_keys() {
        let _guard = TEST_LOCK.lock().unwrap();
        let crate_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        // crates/kernel/phoenix-config -> workspace root.
        let workspace = crate_dir.join("../../..");
        let defaults_dir = workspace.join("config").join("defaults");
        let src_dir = crate_dir.join("src");

        let mut from_rust: Vec<(String, String)> = Vec::new();
        let mut sources: Vec<PathBuf> = fs::read_dir(&src_dir)
            .expect("read crate src")
            .map(|entry| entry.expect("read src entry").path())
            .filter(|path| {
                path.extension().and_then(|ext| ext.to_str()) == Some("rs")
                    && path.file_name().and_then(|name| name.to_str()) != Some("defaults.rs")
            })
            .collect();
        sources.sort();
        for source in sources {
            let text = fs::read_to_string(&source).expect("read Rust source");
            extract_default_calls(&text, &mut from_rust);
        }
        from_rust.sort_by(|left, right| left.0.cmp(&right.0));

        let mut from_toml: Vec<(String, Canon)> = Vec::new();
        for entry in fs::read_dir(&defaults_dir).expect("read config/defaults") {
            let path = entry.expect("read defaults entry").path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("toml") {
                continue;
            }
            let parsed: toml::Value =
                toml::from_str(&fs::read_to_string(&path).expect("read default file"))
                    .expect("parse default file");
            let table = parsed
                .get("defaults")
                .and_then(toml::Value::as_table)
                .unwrap_or_else(|| panic!("{} has no [defaults] table", path.display()));
            for (key, value) in table {
                from_toml.push((format!("defaults.{key}"), canon_toml(value)));
            }
        }
        from_toml.sort_by(|left, right| left.0.cmp(&right.0));

        assert_eq!(
            from_rust.len(),
            from_toml.len(),
            "Rust fallback call sites vs config/defaults keys"
        );
        assert!(
            from_toml.len() >= 190,
            "expected ~201 externalized defaults, found {}",
            from_toml.len()
        );

        for ((key, expr), (toml_key, toml_value)) in from_rust.iter().zip(from_toml.iter()) {
            assert_eq!(key, toml_key, "key sets diverged at {key}");
            assert_eq!(
                &canon_rust(expr),
                toml_value,
                "{key}: Rust literal `{expr}` disagrees with config/defaults"
            );
        }
    }
}
