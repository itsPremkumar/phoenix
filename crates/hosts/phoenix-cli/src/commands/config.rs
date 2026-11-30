//! `phoenix config ...` — validate and inspect configuration files.
//!
//! Kept dependency-light: everything here uses crates that `phoenix-cli`
//! already depends on (`serde_json`, `toml`, `phoenix-config`).

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::Value;

use crate::cli::{ConfigArgs, ConfigDumpArgs, ConfigSubcommand, ConfigValidateArgs};

mod models;

const OWNER_FIELDS: [&str; 4] = [
    "local_owner_scope",
    "legacy_owner",
    "owner_role",
    "session_cookie",
];

pub fn run(args: ConfigArgs) -> Result<i32> {
    match args.command {
        ConfigSubcommand::Validate(args) => validate(args),
        ConfigSubcommand::Dump(args) => dump(args),
        ConfigSubcommand::Models(args) => models::run(args),
    }
}

/// The `--profile` flag is populated from `PHOENIX_PROFILE` by clap.
fn profile_name(explicit: Option<&str>) -> Result<String> {
    let name = explicit
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or("local")
        .to_string();
    if name.contains(['/', '\\']) || name == "." || name == ".." {
        anyhow::bail!("profile name must be a simple identifier (no path separators)");
    }
    Ok(name)
}

fn config_root() -> PathBuf {
    if let Ok(dir) = std::env::var("PHOENIX_CONFIG_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    if Path::new("config").is_dir() {
        return PathBuf::from("config");
    }
    if let Ok(home) = std::env::var("PHOENIX_HOME") {
        let path = Path::new(&home).join("config");
        if path.is_dir() {
            return path;
        }
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let path = Path::new(&appdata).join("phoenix").join("config");
        if path.is_dir() {
            return path;
        }
    }
    PathBuf::from("config")
}

/// Mirrors the candidate used by `phoenix-config::ports` so the dump's source
/// attribution matches the value returned by the port accessors.
fn endpoints_path() -> PathBuf {
    if let Ok(file) = std::env::var("PHOENIX_ENDPOINTS_FILE") {
        if !file.trim().is_empty() {
            return PathBuf::from(file);
        }
    }
    config_root().join("endpoints.json")
}

fn profile_path(root: &Path, name: &str) -> PathBuf {
    root.join("profiles").join(format!("{name}.toml"))
}

// ---------------------------------------------------------------------------
// validate
// ---------------------------------------------------------------------------

enum Check {
    Pass(String),
    Fail(String),
    Skip(String),
}

fn record(label: &str, result: Check, counts: &mut (usize, usize, usize)) {
    let (tag, detail) = match &result {
        Check::Pass(detail) => ("PASS", detail),
        Check::Fail(detail) => ("FAIL", detail),
        Check::Skip(detail) => ("SKIP", detail),
    };
    println!("  [{tag}] {label} — {detail}");
    match result {
        Check::Pass(_) => counts.0 += 1,
        Check::Fail(_) => counts.1 += 1,
        Check::Skip(_) => counts.2 += 1,
    }
}

fn validate(args: ConfigValidateArgs) -> Result<i32> {
    let profile = profile_name(args.profile.as_deref())?;
    let root = config_root();
    println!("Phoenix config validation (profile: {profile})");
    let mut counts = (0usize, 0usize, 0usize);

    let endpoints = endpoints_path();
    let result = match fs::read_to_string(&endpoints) {
        Ok(raw) => match phoenix_config::validate_endpoints_json(&raw) {
            Ok(()) => Check::Pass("all required keys and ports are valid".into()),
            Err(error) => Check::Fail(error),
        },
        Err(error) => Check::Fail(format!("cannot read file: {error}")),
    };
    record(&endpoints.display().to_string(), result, &mut counts);

    let owner = root.join("owner.json");
    let result = if !owner.is_file() {
        Check::Skip("not present (optional)".into())
    } else {
        match fs::read_to_string(&owner) {
            Ok(raw) => match validate_owner_json(&raw) {
                Ok(detail) => Check::Pass(detail),
                Err(error) => Check::Fail(error),
            },
            Err(error) => Check::Fail(format!("cannot read file: {error}")),
        }
    };
    record(&owner.display().to_string(), result, &mut counts);

    let quota = root.join("catalogs").join("quota-claims.json");
    let result = if !quota.is_file() {
        Check::Skip("not present (optional)".into())
    } else {
        match fs::read_to_string(&quota) {
            Ok(raw) => match validate_quota_claims_json(&raw) {
                Ok(detail) => Check::Pass(detail),
                Err(error) => Check::Fail(error),
            },
            Err(error) => Check::Fail(format!("cannot read file: {error}")),
        }
    };
    record(&quota.display().to_string(), result, &mut counts);

    let profile_file = profile_path(&root, &profile);
    let result = if !profile_file.is_file() {
        Check::Skip("not found — built-in defaults apply".into())
    } else {
        match fs::read_to_string(&profile_file) {
            Ok(raw) => match toml::from_str::<toml::Value>(&raw) {
                Ok(value) if value.as_table().is_some() => Check::Pass("valid TOML profile".into()),
                Ok(_) => Check::Fail("profile must be a TOML table".into()),
                Err(error) => Check::Fail(format!("invalid TOML: {error}")),
            },
            Err(error) => Check::Fail(format!("cannot read file: {error}")),
        }
    };
    record(&profile_file.display().to_string(), result, &mut counts);

    let defaults_dir = root.join("defaults");
    if !defaults_dir.is_dir() {
        record(
            &defaults_dir.display().to_string(),
            Check::Skip("directory not present (optional)".into()),
            &mut counts,
        );
    } else {
        match files_with_extension(&defaults_dir, "toml") {
            Ok(paths) if paths.is_empty() => record(
                &defaults_dir.display().to_string(),
                Check::Skip("no *.toml files found".into()),
                &mut counts,
            ),
            Ok(paths) => {
                for path in paths {
                    let result = match fs::read_to_string(&path) {
                        Ok(raw) => match validate_defaults_toml(&raw) {
                            Ok(detail) => Check::Pass(detail),
                            Err(error) => Check::Fail(error),
                        },
                        Err(error) => Check::Fail(format!("cannot read file: {error}")),
                    };
                    record(&path.display().to_string(), result, &mut counts);
                }
            }
            Err(error) => record(
                &defaults_dir.display().to_string(),
                Check::Fail(error),
                &mut counts,
            ),
        }
    }

    let providers_dir = root.join("catalogs").join("providers");
    if !providers_dir.is_dir() {
        record(
            &providers_dir.display().to_string(),
            Check::Skip("directory not present (optional)".into()),
            &mut counts,
        );
    } else {
        match files_with_extension(&providers_dir, "json") {
            Ok(paths) if paths.is_empty() => record(
                &providers_dir.display().to_string(),
                Check::Skip("no *.json files found".into()),
                &mut counts,
            ),
            Ok(paths) => {
                for path in paths {
                    let result = match fs::read_to_string(&path) {
                        Ok(raw) => match validate_provider_json(&raw) {
                            Ok(detail) => Check::Pass(detail),
                            Err(error) => Check::Fail(error),
                        },
                        Err(error) => Check::Fail(format!("cannot read file: {error}")),
                    };
                    record(&path.display().to_string(), result, &mut counts);
                }
            }
            Err(error) => record(
                &providers_dir.display().to_string(),
                Check::Fail(error),
                &mut counts,
            ),
        }
    }

    println!(
        "Summary: {} passed, {} failed, {} skipped",
        counts.0, counts.1, counts.2
    );
    Ok(if counts.1 == 0 { 0 } else { 1 })
}

fn validate_owner_json(raw: &str) -> Result<String, String> {
    let parsed: Value = serde_json::from_str(raw).map_err(|error| format!("invalid JSON: {error}"))?;
    let object = parsed
        .as_object()
        .ok_or_else(|| "owner config must be a JSON object".to_string())?;
    for key in OWNER_FIELDS {
        let value = object
            .get(key)
            .ok_or_else(|| format!("missing required key `{key}`"))?;
        let text = value
            .as_str()
            .ok_or_else(|| format!("`{key}` must be a string"))?;
        if text.trim().is_empty() {
            return Err(format!("`{key}` must not be empty"));
        }
    }
    Ok(format!("{} owner settings validated", OWNER_FIELDS.len()))
}

fn validate_quota_claims_json(raw: &str) -> Result<String, String> {
    let parsed: Value = serde_json::from_str(raw).map_err(|error| format!("invalid JSON: {error}"))?;
    let object = parsed
        .as_object()
        .ok_or_else(|| "quota-claims catalog must be a JSON object".to_string())?;
    let providers = object
        .get("providers")
        .and_then(Value::as_array)
        .ok_or_else(|| "`providers` must be an array".to_string())?;
    for (index, provider) in providers.iter().enumerate() {
        let entry = provider
            .as_object()
            .ok_or_else(|| format!("providers[{index}] must be an object"))?;
        for key in ["id", "label", "claim", "tier"] {
            let value = entry
                .get(key)
                .ok_or_else(|| format!("providers[{index}] is missing `{key}`"))?;
            if value.as_str().is_none() {
                return Err(format!("providers[{index}].{key} must be a string"));
            }
        }
    }
    if let Some(labels) = object.get("tierLabels") {
        let labels = labels
            .as_object()
            .ok_or_else(|| "`tierLabels` must be an object".to_string())?;
        for (tier, label) in labels {
            if label.as_str().is_none() {
                return Err(format!("tierLabels.{tier} must be a string"));
            }
        }
    }
    Ok(format!("{} provider claim(s) validated", providers.len()))
}

/// Sorted, file-only listing of `dir` entries with the given extension.
/// Sorting keeps the PASS/FAIL lines stable across runs.
fn files_with_extension(dir: &Path, extension: &str) -> Result<Vec<PathBuf>, String> {
    let entries = fs::read_dir(dir).map_err(|error| format!("cannot list directory: {error}"))?;
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| format!("cannot read directory entry: {error}"))?;
        let path = entry.path();
        if path.is_file() && path.extension().and_then(|ext| ext.to_str()) == Some(extension) {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}

/// Generated TOML defaults are tables with a `[defaults]` section holding the
/// externalized `fn default_*` values. The Rust fallbacks remain the last
/// resort, so only the table and the presence of values are required here.
fn validate_defaults_toml(raw: &str) -> Result<String, String> {
    let parsed: toml::Value =
        toml::from_str(raw).map_err(|error| format!("invalid TOML: {error}"))?;
    let root = parsed
        .as_table()
        .ok_or_else(|| "defaults config must be a TOML table".to_string())?;
    let defaults = root
        .get("defaults")
        .and_then(toml::Value::as_table)
        .ok_or_else(|| "missing required table `[defaults]`".to_string())?;
    if defaults.is_empty() {
        return Err("`[defaults]` has no values".to_string());
    }
    Ok(format!("{} default value(s) validated", defaults.len()))
}

/// Provider catalog files declare an OpenAI/Anthropic-compatible engine and a
/// (possibly empty) static model list; URLs may contain `${ENV_VAR}` tokens.
fn validate_provider_json(raw: &str) -> Result<String, String> {
    let parsed: Value = serde_json::from_str(raw).map_err(|error| format!("invalid JSON: {error}"))?;
    let object = parsed
        .as_object()
        .ok_or_else(|| "provider catalog must be a JSON object".to_string())?;
    for key in ["name", "engine", "display_name", "base_url"] {
        let value = object
            .get(key)
            .ok_or_else(|| format!("missing required key `{key}`"))?;
        if !value.as_str().is_some_and(|text| !text.trim().is_empty()) {
            return Err(format!("`{key}` must be a non-empty string"));
        }
    }
    if !object
        .get("supports_streaming")
        .is_some_and(Value::is_boolean)
    {
        return Err("`supports_streaming` must be a boolean".to_string());
    }
    let models = object
        .get("models")
        .and_then(Value::as_array)
        .ok_or_else(|| "`models` must be an array".to_string())?;
    for (index, model) in models.iter().enumerate() {
        let entry = model
            .as_object()
            .ok_or_else(|| format!("models[{index}] must be an object"))?;
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("models[{index}].name must be a string"))?;
        if name.trim().is_empty() {
            return Err(format!("models[{index}].name must not be empty"));
        }
    }
    Ok(format!("{} provider model(s) validated", models.len()))
}

// ---------------------------------------------------------------------------
// dump --effective
// ---------------------------------------------------------------------------

struct EndpointRow {
    key: &'static str,
    rendered: String,
    source: String,
}

fn endpoint_rows(json: Option<&Value>, config_label: &str) -> Vec<EndpointRow> {
    vec![
        endpoint_row(
            "host",
            &["PHOENIX_HOST"],
            toml_string(phoenix_config::ports::host()),
            false,
            json,
            config_label,
        ),
        endpoint_row(
            "phoenix",
            &["PHOENIX_PORT"],
            phoenix_config::ports::phoenix_port().to_string(),
            true,
            json,
            config_label,
        ),
        endpoint_row(
            "dev_ui",
            &["PHOENIX_DEV_UI_PORT"],
            phoenix_config::ports::dev_ui_port().to_string(),
            true,
            json,
            config_label,
        ),
        endpoint_row(
            "surreal",
            &["SURREAL_PORT"],
            phoenix_config::ports::surreal_port().to_string(),
            true,
            json,
            config_label,
        ),
        endpoint_row(
            "ollama",
            &["OLLAMA_PORT"],
            phoenix_config::ports::ollama_port().to_string(),
            true,
            json,
            config_label,
        ),
        endpoint_row(
            "lm_studio",
            &["LM_STUDIO_PORT"],
            phoenix_config::ports::lm_studio_port().to_string(),
            true,
            json,
            config_label,
        ),
        endpoint_row(
            "vllm",
            &["VLLM_PORT", "PHOENIX_VLLM_PORT"],
            phoenix_config::ports::vllm_port().to_string(),
            true,
            json,
            config_label,
        ),
        endpoint_row(
            "peer_hints",
            &["PEER_HINTS_PORT"],
            phoenix_config::ports::peer_hints_port().to_string(),
            true,
            json,
            config_label,
        ),
        endpoint_row(
            "otlp",
            &["OTLP_PORT"],
            phoenix_config::ports::otlp_port().to_string(),
            true,
            json,
            config_label,
        ),
    ]
}

fn endpoint_row(
    key: &'static str,
    env_vars: &[&str],
    rendered: String,
    is_port: bool,
    json: Option<&Value>,
    config_label: &str,
) -> EndpointRow {
    // Apply in reverse so the last env override wins, matching ports.rs.
    let from_env = env_vars.iter().rev().copied().find(|name| {
        std::env::var(name)
            .map(|raw| {
                let raw = raw.trim();
                !raw.is_empty() && (!is_port || raw.parse::<u16>().is_ok())
            })
            .unwrap_or(false)
    });
    let source = if let Some(name) = from_env {
        format!("env ({name})")
    } else if json
        .and_then(|value| value.get(key))
        .map(|value| {
            if is_port {
                value.as_u64().is_some()
            } else {
                value.as_str().is_some()
            }
        })
        .unwrap_or(false)
    {
        config_label.to_string()
    } else {
        "fallback".to_string()
    };
    EndpointRow {
        key,
        rendered,
        source,
    }
}

/// JSON string literals are valid TOML basic strings, so serde_json gives us
/// escaping for free without adding a dependency.
fn toml_string(value: &str) -> String {
    serde_json::to_string(value)
        .unwrap_or_else(|_| format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\"")))
}

fn dump(args: ConfigDumpArgs) -> Result<i32> {
    let profile = profile_name(args.profile.as_deref())?;
    let root = config_root();
    let profile_file = profile_path(&root, &profile);

    let endpoints_file = endpoints_path();
    let endpoints_raw = fs::read_to_string(&endpoints_file).ok();
    let endpoints_json = endpoints_raw
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok());
    let endpoints_label = endpoints_file.display().to_string();

    let mut doc = String::new();
    doc.push_str("# Phoenix effective configuration\n");
    doc.push_str("# Generated by `phoenix config dump --effective`.\n");
    // --profile is metadata-only: the profile TOML has no defined override
    // relationship with the endpoint/owner/catalog sections below, so merging
    // arbitrary profile keys would be misleading. State that plainly rather
    // than implying the profile values were applied.
    doc.push_str("# NOTE: --profile is metadata-only here; the profile TOML is NOT merged\n");
    doc.push_str("# into the sections below and none of its values override them.\n");
    if profile_file.is_file() {
        doc.push_str(&format!(
            "# Profile metadata: {profile} ({})\n",
            profile_file.display()
        ));
    } else {
        doc.push_str(&format!(
            "# Profile metadata: {profile} — {} not found (no values were applied).\n",
            profile_file.display()
        ));
    }
    doc.push('\n');

    doc.push_str("[endpoints]\n");
    for row in endpoint_rows(endpoints_json.as_ref(), &endpoints_label) {
        doc.push_str(&format!(
            "{} = {} # source: {}\n",
            row.key, row.rendered, row.source
        ));
    }
    doc.push('\n');

    let owner = root.join("owner.json");
    doc.push_str("[owner]\n");
    match fs::read_to_string(&owner) {
        Ok(raw) => match serde_json::from_str::<Value>(&raw) {
            Ok(Value::Object(settings)) => {
                doc.push_str(&format!("# from {}\n", owner.display()));
                for key in OWNER_FIELDS {
                    if let Some(value) = settings.get(key).and_then(Value::as_str) {
                        doc.push_str(&format!("{key} = {}\n", toml_string(value)));
                    }
                }
            }
            Ok(_) => doc.push_str(&format!(
                "# {} is not a JSON object; owner settings unavailable.\n",
                owner.display()
            )),
            Err(error) => doc.push_str(&format!(
                "# {} is invalid JSON: {error}\n",
                owner.display()
            )),
        },
        Err(_) => doc.push_str("# owner.json not found; owner identity is supplied at runtime.\n"),
    }
    doc.push('\n');

    let quota = root.join("catalogs").join("quota-claims.json");
    doc.push_str("[catalogs]\n");
    doc.push_str(&format!(
        "quota_claims = {}\n",
        toml_string(&quota.display().to_string())
    ));
    doc.push_str(if quota.is_file() {
        "# catalog file present\n"
    } else {
        "# catalog file not found\n"
    });
    doc.push('\n');

    doc.push_str("[profile]\n");
    doc.push_str("# Metadata only — reported for provenance; these keys are NOT applied\n");
    doc.push_str("# to the [endpoints], [owner] or [catalogs] sections above.\n");
    doc.push_str(&format!("name = {}\n", toml_string(&profile)));
    doc.push_str(&format!(
        "file = {}\n",
        toml_string(&profile_file.display().to_string())
    ));
    doc.push_str(&format!("found = {}\n", profile_file.is_file()));

    print!("{doc}");

    if let Some(output) = args.output {
        if let Some(parent) = output.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("cannot create `{}`", parent.display()))?;
            }
        }
        fs::write(&output, &doc)
            .with_context(|| format!("cannot write `{}`", output.display()))?;
        eprintln!("Wrote effective configuration to `{}`.", output.display());
    }

    Ok(0)
}
