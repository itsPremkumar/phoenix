//! Provider credential env names.
//!
//! The historical literal table below is kept verbatim as a compatibility
//! shim. At runtime the canonical registry is read from `config/providers.toml`
//! (`api_key_env`, `[shared_env]` and `extra_env`); canonical names win and the
//! legacy names are retained so existing `.env` files keep working.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// This standalone crate intentionally has no `tracing` dependency. The local
/// shim keeps the `tracing::warn!` call shape used by the rest of the workspace
/// without adding one, so legacy-alias diagnostics stay visible on stderr.
mod tracing {
    macro_rules! warn {
        ($($arg:tt)*) => {
            eprintln!("WARN {}", format_args!($($arg)*))
        };
    }
    pub(crate) use warn;
}

#[must_use]
pub fn get_api_key_env_vars(provider: &str) -> Option<Vec<&'static str>> {
    let canonical = canonical_env_vars(provider);
    let legacy = legacy_api_key_env_vars(provider);

    match (canonical, legacy) {
        (Some(canonical), Some(legacy)) => {
            let mut resolved: Vec<&'static str> = Vec::new();
            for name in &canonical {
                if !resolved.contains(name) {
                    resolved.push(*name);
                }
            }
            for name in legacy {
                if resolved.contains(&name) {
                    continue;
                }
                if !canonical.contains(&name) {
                    warn_legacy_once(provider, name, &canonical);
                }
                resolved.push(name);
            }
            Some(resolved)
        }
        (Some(canonical), None) => Some(canonical),
        (None, legacy) => legacy,
    }
}

/// Emits the legacy-alias diagnostic once per provider/name pair so per-request
/// credential lookups do not flood stderr.
fn warn_legacy_once(provider: &str, name: &str, canonical: &[&'static str]) {
    static WARNED: OnceLock<std::sync::Mutex<BTreeMap<String, ()>>> = OnceLock::new();
    let key = format!("{provider}\0{name}");
    let mut seen = WARNED
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if seen.insert(key, ()).is_none() {
        let names = canonical
            .iter()
            .copied()
            .collect::<Vec<_>>()
            .join(", ");
        tracing::warn!(
            "provider `{provider}` uses legacy env name `{name}`; canonical `{names}` from config/providers.toml takes precedence"
        );
    }
}

/// Canonical env names from the runtime authority, keyed by provider id and by
/// declared alias. Values are interned once when the registry is first built.
#[derive(Debug, Default)]
struct EnvRegistry {
    by_provider: BTreeMap<String, Vec<&'static str>>,
}

static ENV_REGISTRY: OnceLock<EnvRegistry> = OnceLock::new();

fn canonical_env_vars(provider: &str) -> Option<Vec<&'static str>> {
    ENV_REGISTRY
        .get_or_init(load_env_registry)
        .by_provider
        .get(provider)
        .cloned()
}

/// Runtime strings are leaked once, when the authority is parsed, so the public
/// `Vec<&'static str>` signature can stay unchanged.
fn env_static(name: &str) -> &'static str {
    Box::leak(name.to_owned().into_boxed_str())
}

fn add_env(registry: &mut BTreeMap<String, Vec<&'static str>>, provider: &str, name: &str) {
    if name.is_empty() {
        return;
    }
    let names = registry.entry(provider.to_string()).or_default();
    let leaked = env_static(name);
    if !names.contains(&leaked) {
        names.push(leaked);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Other,
    Providers,
    SharedEnv,
}

/// Locates the editable authority at runtime. `PHOENIX_PROVIDERS_CONFIG_FILE`
/// is authoritative (including when it points at a missing file, which simply
/// leaves the registry empty); otherwise cwd, executable and manifest ancestors
/// are searched. No config bytes are embedded in the binary.
fn find_providers_toml() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("PHOENIX_PROVIDERS_CONFIG_FILE") {
        let path = PathBuf::from(path);
        if !path.as_os_str().is_empty() {
            return Some(path);
        }
    }
    let mut roots = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        roots.extend(cwd.ancestors().map(Path::to_path_buf));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            roots.extend(parent.ancestors().map(Path::to_path_buf));
        }
    }
    roots.extend(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .map(Path::to_path_buf),
    );
    roots
        .into_iter()
        .map(|root| root.join("config").join("providers.toml"))
        .find(|candidate| candidate.is_file())
}

/// Minimal line reader for the three env-bearing parts of the authority. It is
/// intentionally not a full TOML parser: `providers.toml` uses one-line arrays
/// throughout, and this keeps the standalone crate dependency-free.
fn load_env_registry() -> EnvRegistry {
    let mut registry = EnvRegistry::default();
    let Some(path) = find_providers_toml() else {
        return registry;
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return registry;
    };

    let mut section = Section::Other;
    let mut aliases: Vec<(String, String)> = Vec::new();
    let mut current_id: Option<String> = None;

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[[providers]]" {
            section = Section::Providers;
            current_id = None;
            continue;
        }
        if line == "[shared_env]" {
            section = Section::SharedEnv;
            continue;
        }
        if line.starts_with('[') {
            section = Section::Other;
            continue;
        }
        let Some((key, value)) = split_key_value(line) else {
            continue;
        };
        match section {
            Section::Providers => match key {
                "id" => current_id = parse_string(value),
                "api_key_env" => {
                    if let (Some(id), Some(name)) = (current_id.as_deref(), parse_string(value)) {
                        add_env(&mut registry.by_provider, id, &name);
                    }
                }
                "extra_env" => {
                    if let Some(id) = current_id.as_deref() {
                        for name in parse_string_array(value) {
                            add_env(&mut registry.by_provider, id, &name);
                        }
                    }
                }
                "aliases" => {
                    if let Some(id) = current_id.as_deref() {
                        for alias in parse_string_array(value) {
                            aliases.push((alias, id.to_string()));
                        }
                    }
                }
                _ => {}
            },
            Section::SharedEnv => {
                for provider in parse_string_array(value) {
                    add_env(&mut registry.by_provider, &provider, key);
                }
            }
            Section::Other => {}
        }
    }

    for (alias, id) in aliases {
        if let Some(names) = registry.by_provider.get(&id).cloned() {
            registry.by_provider.entry(alias).or_insert(names);
        }
    }
    registry
}

fn split_key_value(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.split_once('=')?;
    Some((key.trim(), value.trim()))
}

fn parse_string(value: &str) -> Option<String> {
    let value = value.trim();
    let body = value.strip_prefix('"')?.strip_suffix('"')?;
    if body.is_empty() {
        None
    } else {
        Some(body.replace("\\\"", "\"").replace("\\\\", "\\"))
    }
}

fn parse_string_array(value: &str) -> Vec<String> {
    let (Some(start), Some(end)) = (value.find('['), value.rfind(']')) else {
        return Vec::new();
    };
    if end <= start {
        return Vec::new();
    }
    value[start + 1..end]
        .split(',')
        .filter_map(parse_string)
        .collect()
}

/// The compatibility shim: the original literal env table, unchanged.
fn legacy_api_key_env_vars(provider: &str) -> Option<Vec<&'static str>> {
    match provider {
        "github-copilot" => Some(vec!["COPILOT_GITHUB_TOKEN", "GH_TOKEN", "GITHUB_TOKEN"]),
        "anthropic" => Some(vec!["ANTHROPIC_OAUTH_TOKEN", "ANTHROPIC_API_KEY"]),
        other => {
            let env_var = match other {
                "openai" => "OPENAI_API_KEY",
                "azure-openai-responses" => "AZURE_OPENAI_API_KEY",
                "phoenix-inference" => "PHOENIX_API_KEY",
                "deepseek" => "DEEPSEEK_API_KEY",
                "google" => "GEMINI_API_KEY",
                "google-vertex" => "GOOGLE_CLOUD_API_KEY",
                "groq" => "GROQ_API_KEY",
                "cerebras" => "CEREBRAS_API_KEY",
                "xai" => "XAI_API_KEY",
                "openrouter" => "OPENROUTER_API_KEY",
                "vercel-ai-gateway" => "AI_GATEWAY_API_KEY",
                "zai" => "ZAI_API_KEY",
                "mistral" => "MISTRAL_API_KEY",
                "minimax" => "MINIMAX_API_KEY",
                "minimax-cn" => "MINIMAX_CN_API_KEY",
                "moonshotai" | "moonshotai-cn" => "MOONSHOT_API_KEY",
                "huggingface" => "HF_TOKEN",
                "fireworks" => "FIREWORKS_API_KEY",
                "opencode" | "opencode-go" => "OPENCODE_API_KEY",
                "kimi-coding" => "KIMI_API_KEY",
                "cloudflare-workers-ai" | "cloudflare-ai-gateway" => "CLOUDFLARE_API_KEY",
                "xiaomi" => "XIAOMI_API_KEY",
                "xiaomi-token-plan-cn" => "XIAOMI_TOKEN_PLAN_CN_API_KEY",
                "xiaomi-token-plan-ams" => "XIAOMI_TOKEN_PLAN_AMS_API_KEY",
                "xiaomi-token-plan-sgp" => "XIAOMI_TOKEN_PLAN_SGP_API_KEY",
                _ => return None,
            };
            Some(vec![env_var])
        }
    }
}

pub fn find_env_keys(provider: &str) -> Option<Vec<String>> {
    let env_vars = get_api_key_env_vars(provider)?;
    let found: Vec<String> = env_vars
        .into_iter()
        .filter(|env_var| std::env::var_os(env_var).is_some_and(|v| !v.is_empty()))
        .map(std::string::ToString::to_string)
        .collect();
    if found.is_empty() {
        None
    } else {
        Some(found)
    }
}

#[must_use]
pub fn get_env_api_key(provider: &str) -> Option<String> {
    if let Some(keys) = find_env_keys(provider) {
        if let Some(first) = keys.first() {
            if let Ok(value) = std::env::var(first) {
                if !value.is_empty() {
                    return Some(value);
                }
            }
        }
    }

    if provider == "google-vertex" {
        let has_credentials = has_vertex_adc_credentials();
        let has_project = ["GOOGLE_CLOUD_PROJECT", "GCLOUD_PROJECT"]
            .iter()
            .any(|var| std::env::var(var).is_ok_and(|v| !v.is_empty()));
        let has_location = std::env::var("GOOGLE_CLOUD_LOCATION").is_ok_and(|v| !v.is_empty());
        if has_credentials && has_project && has_location {
            return Some("<authenticated>".to_string());
        }
    }

    if provider == "amazon-bedrock" {
        let env = |name: &str| std::env::var(name).is_ok_and(|v| !v.is_empty());
        if env("AWS_PROFILE")
            || (env("AWS_ACCESS_KEY_ID") && env("AWS_SECRET_ACCESS_KEY"))
            || env("AWS_BEARER_TOKEN_BEDROCK")
            || env("AWS_CONTAINER_CREDENTIALS_RELATIVE_URI")
            || env("AWS_CONTAINER_CREDENTIALS_FULL_URI")
            || env("AWS_WEB_IDENTITY_TOKEN_FILE")
        {
            return Some("<authenticated>".to_string());
        }
    }

    None
}

fn has_vertex_adc_credentials() -> bool {
    if let Ok(gac_path) = std::env::var("GOOGLE_APPLICATION_CREDENTIALS") {
        if !gac_path.is_empty() {
            return std::path::Path::new(&gac_path).exists();
        }
    }
    default_adc_path().exists()
}

fn default_adc_path() -> PathBuf {
    let home = phoenix_agent_types::platform::home_dir().unwrap_or_else(|| PathBuf::from("/"));
    home.join(".config")
        .join("gcloud")
        .join("application_default_credentials.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_provider_env_vars() {
        assert_eq!(
            get_api_key_env_vars("phoenix-inference").unwrap(),
            vec!["PHOENIX_API_KEY"]
        );
        assert_eq!(
            get_api_key_env_vars("anthropic").unwrap(),
            vec!["ANTHROPIC_OAUTH_TOKEN", "ANTHROPIC_API_KEY"]
        );
        assert!(get_api_key_env_vars("unknown-provider").is_none());
    }
}
