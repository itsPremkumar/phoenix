use super::qwen::{looks_like_qwen_target, qwen_body_transform, qwen_extra_headers};
use super::{
    Provider,
    anthropic::AnthropicProvider,
    claude_cli::ClaudeCliProvider,
    codex_cli::CodexCliProvider,
    codex_oauth::CodexOAuthProvider,
    command_code_cli::CommandCodeCliProvider,
    custom_openai_compatible::{BodyTransformFn, OpenAIProvider},
    gemini::GeminiProvider,
    opencode_cli::OpenCodeCliProvider,
};
use crate::shim::config::timeout::{resolve_thinking_loop, resolve_timeout};
use crate::shim::config::wire_dialect::is_official_host;
use crate::shim::config::{AgentConfig, Config, ProviderConfig, WireDialect};
use anyhow::Result;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, LazyLock, OnceLock};
use std::time::Duration;

// ---------------------------------------------------------------------------
// Ollama endpoint resolution
// ---------------------------------------------------------------------------
// `config/endpoints.json` (plus the PHOENIX_OLLAMA_HOST override) is the source
// of truth for the local Ollama address. The literal below is a LAST-RESORT
// fallback used only when no configuration file is discoverable (e.g. a fully
// offline install), preserving historical behaviour. Do not add new hardcodes.
const OLLAMA_V1_URL_FALLBACK: &str = "http://localhost:11434/v1";
const ENDPOINTS_HOST_FALLBACK: &str = "127.0.0.1";

static OLLAMA_V1_URL: OnceLock<String> = OnceLock::new();

/// Candidate locations for the shared endpoint config, in priority order.
fn endpoint_config_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(file) = std::env::var("PHOENIX_ENDPOINTS_FILE") {
        if !file.trim().is_empty() {
            paths.push(PathBuf::from(file));
        }
    }
    paths.push(PathBuf::from("config/endpoints.json"));
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            paths.push(dir.join("config/endpoints.json"));
        }
    }
    paths
}

/// Resolves the Ollama OpenAI-compatible base URL, keeping the `/v1` suffix.
fn ollama_v1_base_url() -> &'static str {
    OLLAMA_V1_URL.get_or_init(|| {
        // 1. Explicit override: accept a full base URL or a bare `host[:port]`;
        //    in both cases the `/v1` suffix is preserved.
        if let Ok(raw) = std::env::var("PHOENIX_OLLAMA_HOST") {
            let raw = raw.trim();
            if !raw.is_empty() {
                let base = if raw.contains("://") {
                    raw.to_string()
                } else {
                    format!("http://{}", raw)
                };
                let base = base.trim_end_matches('/');
                return if base.ends_with("/v1") {
                    base.to_string()
                } else {
                    format!("{}/v1", base)
                };
            }
        }

        // 2. Shared endpoint config: `host` + `ollama` port from endpoints.json.
        for path in endpoint_config_paths() {
            let Ok(raw) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
                continue;
            };
            let host = value
                .get("host")
                .and_then(|entry| entry.as_str())
                .filter(|host| !host.is_empty())
                .unwrap_or(ENDPOINTS_HOST_FALLBACK);
            let Some(port) = value.get("ollama").and_then(|entry| entry.as_u64()) else {
                continue;
            };
            if !(1..=65535).contains(&port) {
                continue;
            }
            return format!("http://{}:{}/v1", host, port);
        }

        // 3. Final documented fallback (offline installs).
        OLLAMA_V1_URL_FALLBACK.to_string()
    })
}

type ProviderFactoryFn = Box<
    dyn Fn(&Config) -> Pin<Box<dyn Future<Output = Result<Option<Arc<dyn Provider>>>> + Send + '_>>
        + Send
        + Sync,
>;

type SyncProviderFactoryFn = fn(&Config) -> Result<Option<Arc<dyn Provider>>>;

fn sync_factory(f: SyncProviderFactoryFn) -> ProviderFactoryFn {
    Box::new(move |config| Box::pin(async move { f(config) }))
}

struct ProviderRegistration {
    display_name: &'static str,
    session_id: &'static str,
    aliases: &'static [&'static str],
    is_enabled: fn(&Config) -> bool,
    factory: ProviderFactoryFn,
    config_field: fn(&Config) -> Option<&ProviderConfig>,
}

static REGISTRATIONS: LazyLock<Vec<ProviderRegistration>> = LazyLock::new(|| {
    vec![
        ProviderRegistration {
            display_name: "Xiaomi",
            session_id: "xiaomi",
            aliases: &["mimo", "xiaomi-mimo"],
            is_enabled: |c| c.providers.xiaomi.as_ref().is_some_and(|p| p.enabled),
            factory: sync_factory(try_create_xiaomi),
            config_field: |c| c.providers.xiaomi.as_ref(),
        },
        ProviderRegistration {
            display_name: "Claude CLI",
            session_id: "claude-cli",
            aliases: &["claude_cli"],
            is_enabled: |c| c.providers.claude_cli.as_ref().is_some_and(|p| p.enabled),
            factory: sync_factory(try_create_claude_cli),
            config_field: |c| c.providers.claude_cli.as_ref(),
        },
        ProviderRegistration {
            display_name: "OpenCode CLI",
            session_id: "opencode-cli",
            aliases: &["opencode_cli"],
            is_enabled: |c| c.providers.opencode_cli.as_ref().is_some_and(|p| p.enabled),
            factory: sync_factory(try_create_opencode_cli),
            config_field: |c| c.providers.opencode_cli.as_ref(),
        },
        ProviderRegistration {
            display_name: "Codex CLI",
            session_id: "codex-cli",
            aliases: &["codex_cli"],
            is_enabled: |c| c.providers.codex_cli.as_ref().is_some_and(|p| p.enabled),
            factory: sync_factory(try_create_codex_cli),
            config_field: |c| c.providers.codex_cli.as_ref(),
        },
        ProviderRegistration {
            display_name: "Command Code CLI",
            session_id: "command-code-cli",
            aliases: &["command_code_cli", "cmd-cli"],
            is_enabled: |c| {
                c.providers
                    .command_code_cli
                    .as_ref()
                    .is_some_and(|p| p.enabled)
            },
            factory: sync_factory(try_create_command_code_cli),
            config_field: |c| c.providers.command_code_cli.as_ref(),
        },
        ProviderRegistration {
            display_name: "Codex",
            session_id: "codex",
            aliases: &["codex_oauth"],
            is_enabled: |c| c.providers.codex.as_ref().is_some_and(|p| p.enabled),
            factory: sync_factory(try_create_codex_oauth),
            config_field: |c| c.providers.codex.as_ref(),
        },
        ProviderRegistration {
            display_name: "OpenCode",
            session_id: "opencode",
            aliases: &["opencode_api"],
            is_enabled: |c| c.providers.opencode.as_ref().is_some_and(|p| p.enabled),
            factory: Box::new(|config| Box::pin(try_create_opencode(config))),
            config_field: |c| c.providers.opencode.as_ref(),
        },
        ProviderRegistration {
            display_name: "Qwen",
            session_id: "qwen",
            aliases: &[],
            is_enabled: |c| c.providers.qwen.as_ref().is_some_and(|p| p.enabled),
            factory: Box::new(|config| Box::pin(try_create_qwen(config))),
            config_field: |c| c.providers.qwen.as_ref(),
        },
        ProviderRegistration {
            display_name: "Anthropic",
            session_id: "anthropic",
            aliases: &[],
            is_enabled: |c| c.providers.anthropic.as_ref().is_some_and(|p| p.enabled),
            factory: sync_factory(try_create_anthropic),
            config_field: |c| c.providers.anthropic.as_ref(),
        },
        ProviderRegistration {
            display_name: "OpenAI",
            session_id: "openai",
            aliases: &[],
            is_enabled: |c| c.providers.openai.as_ref().is_some_and(|p| p.enabled),
            factory: sync_factory(try_create_openai),
            config_field: |c| c.providers.openai.as_ref(),
        },
        ProviderRegistration {
            display_name: "GitHub Copilot",
            session_id: "github",
            aliases: &[],
            is_enabled: |c| c.providers.github.as_ref().is_some_and(|p| p.enabled),
            factory: sync_factory(try_create_github),
            config_field: |c| c.providers.github.as_ref(),
        },
        ProviderRegistration {
            display_name: "Google Gemini",
            session_id: "gemini",
            aliases: &[],
            is_enabled: |c| c.providers.gemini.as_ref().is_some_and(|p| p.enabled),
            factory: sync_factory(try_create_gemini),
            config_field: |c| c.providers.gemini.as_ref(),
        },
        ProviderRegistration {
            display_name: "OpenRouter",
            session_id: "openrouter",
            aliases: &[],
            is_enabled: |c| c.providers.openrouter.as_ref().is_some_and(|p| p.enabled),
            factory: sync_factory(try_create_openrouter),
            config_field: |c| c.providers.openrouter.as_ref(),
        },
        ProviderRegistration {
            display_name: "Minimax",
            session_id: "minimax",
            aliases: &[],
            is_enabled: |c| c.providers.minimax.as_ref().is_some_and(|p| p.enabled),
            factory: sync_factory(try_create_minimax),
            config_field: |c| c.providers.minimax.as_ref(),
        },
        ProviderRegistration {
            display_name: "z.ai",
            session_id: "zai",
            aliases: &["zhipu"],
            is_enabled: |c| c.providers.zai.as_ref().is_some_and(|p| p.enabled),
            factory: sync_factory(try_create_zhipu),
            config_field: |c| c.providers.zai.as_ref(),
        },
        ProviderRegistration {
            display_name: "Moonshot AI",
            session_id: "moonshot",
            aliases: &["kimi", "moonshotai"],
            is_enabled: |c| c.providers.moonshot.as_ref().is_some_and(|p| p.enabled),
            factory: sync_factory(try_create_moonshot),
            config_field: |c| c.providers.moonshot.as_ref(),
        },
        ProviderRegistration {
            display_name: "Ollama",
            session_id: "ollama",
            aliases: &[],
            is_enabled: |c| c.providers.ollama.as_ref().is_some_and(|p| p.enabled),
            factory: sync_factory(try_create_ollama),
            config_field: |c| c.providers.ollama.as_ref(),
        },
        ProviderRegistration {
            display_name: "OpenCrabs",
            session_id: "opencrabs",
            aliases: &[],
            is_enabled: |c| c.providers.opencrabs.as_ref().is_some_and(|p| p.enabled),
            factory: sync_factory(try_create_opencrabs),
            config_field: |c| c.providers.opencrabs.as_ref(),
        },
        ProviderRegistration {
            display_name: "Custom",
            session_id: "custom",
            aliases: &[],
            is_enabled: |c| c.providers.active_custom().is_some(),
            factory: sync_factory(try_create_custom),
            config_field: |_| None,
        },
    ]
});

pub fn provider_config_by_name<'a>(config: &'a Config, name: &str) -> Option<&'a ProviderConfig> {
    let lookup = name.strip_prefix("custom:").unwrap_or(name);
    if let Some(cfg) = config.providers.custom.as_ref().and_then(|m| m.get(lookup)) {
        return Some(cfg);
    }
    REGISTRATIONS
        .iter()
        .find(|reg| reg.session_id == name || reg.aliases.contains(&name))
        .and_then(|reg| (reg.config_field)(config))
}

pub fn is_known_provider_name(config: &Config, name: &str) -> bool {
    let lookup = name.strip_prefix("custom:").unwrap_or(name);
    if config
        .providers
        .custom
        .as_ref()
        .is_some_and(|m| m.contains_key(lookup))
    {
        return true;
    }
    REGISTRATIONS
        .iter()
        .any(|reg| reg.session_id == name || reg.aliases.contains(&name))
}

pub const PROVIDER_NAMES: &[&str] = &[
    "Xiaomi",
    "Claude CLI",
    "OpenCode CLI",
    "Codex CLI",
    "Command Code CLI",
    "Codex",
    "OpenCode",
    "Qwen",
    "Anthropic",
    "OpenAI",
    "GitHub Copilot",
    "Google Gemini",
    "OpenRouter",
    "Minimax",
    "z.ai",
    "Moonshot AI",
    "Ollama",
    "OpenCrabs",
    "Custom",
];

fn provider_enabled(config: &Config, idx: usize) -> bool {
    REGISTRATIONS
        .get(idx)
        .is_some_and(|reg| (reg.is_enabled)(config))
}

pub fn provider_session_ids() -> Vec<&'static str> {
    REGISTRATIONS.iter().map(|r| r.session_id).collect()
}

pub(crate) fn is_local_base_url(url: &str) -> bool {
    let after_scheme = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
        .unwrap_or(url);
    let host_and_port = after_scheme.split(['/', '?']).next().unwrap_or("");
    let bare = if let Some(rest) = host_and_port.strip_prefix('[') {
        rest.split_once(']').map(|(h, _)| h).unwrap_or(rest)
    } else {
        host_and_port
            .rsplit_once(':')
            .map(|(h, _)| h)
            .unwrap_or(host_and_port)
    };
    let bare = bare.to_ascii_lowercase();
    if bare == "localhost"
        || bare == "127.0.0.1"
        || bare == "0.0.0.0"
        || bare == "::1"
        || bare.ends_with(".local")
        || bare.starts_with("192.168.")
        || bare.starts_with("10.")
    {
        return true;
    }
    let mut parts = bare.split('.');
    if parts.next() == Some("172")
        && let Some(second) = parts.next()
        && let Ok(n) = second.parse::<u8>()
        && (16..=31).contains(&n)
    {
        return true;
    }
    false
}

fn local_thinking_body_transform(enable: bool) -> BodyTransformFn {
    Arc::new(move |mut body: serde_json::Value| {
        if let Some(obj) = body.as_object_mut()
            && !obj.contains_key("chat_template_kwargs")
        {
            obj.insert(
                "chat_template_kwargs".to_string(),
                serde_json::json!({ "enable_thinking": enable }),
            );
        }
        body
    })
}

pub(crate) fn auto_qwen_cache_transform(base_url: String) -> BodyTransformFn {
    use std::collections::HashSet;
    use std::sync::Mutex;
    let seen: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));
    Arc::new(move |body: serde_json::Value| {
        let model = body.get("model").and_then(|v| v.as_str()).unwrap_or("");
        if looks_like_qwen_target(&base_url, model) {
            let key = format!("{base_url}|{model}");
            let first_time = {
                let mut guard = seen.lock().unwrap_or_else(|p| p.into_inner());
                guard.insert(key)
            };
            if first_time {
                tracing::info!(
                    "Auto-enabled Qwen ephemeral cache_control for custom provider \
                     (base_url={base_url}, model={model})"
                );
            }
            qwen_body_transform(body)
        } else {
            body
        }
    })
}

pub(crate) fn chain_body_transforms(a: BodyTransformFn, b: BodyTransformFn) -> BodyTransformFn {
    Arc::new(move |body| b(a(body)))
}

pub async fn create_provider(config: &Config) -> Result<Arc<dyn Provider>> {
    let (provider, warning) = create_provider_with_warning(config).await?;
    if let Some(msg) = &warning {
        tracing::warn!("{}", msg);
    }
    Ok(provider)
}

pub async fn create_provider_with_warning(
    config: &Config,
) -> Result<(Arc<dyn Provider>, Option<String>)> {
    let mut primary: Option<Arc<dyn Provider>> = None;
    let mut failed_name: Option<&str> = None;
    let mut warning: Option<String> = None;

    for (i, reg) in REGISTRATIONS.iter().enumerate() {
        if !provider_enabled(config, i) {
            continue;
        }

        match (reg.factory)(config).await {
            Ok(Some(provider)) => {
                if let Some(failed) = failed_name {
                    let msg = format!(
                        "{} failed to initialize — fell back to {}. Run /models to reconfigure.",
                        failed, reg.display_name
                    );
                    tracing::warn!("{}", msg);
                    warning = Some(msg);
                }
                tracing::info!("Using enabled provider: {}", reg.display_name);
                primary = Some(provider);
                break;
            }
            Ok(None) => {
                tracing::debug!(
                    "{} enabled but has no API key — skipping (not actionable, expected on fresh installs with config stubs)",
                    reg.display_name
                );
                if failed_name.is_none() {
                    failed_name = Some(reg.display_name);
                }
            }
            Err(e) => {
                tracing::error!("{} provider error: {}", reg.display_name, e);
                if failed_name.is_none() {
                    failed_name = Some(reg.display_name);
                }
            }
        }
    }

    match primary {
        Some(provider) => {
            let provider = wrap_with_fallback_chain(config, provider).await?;
            Ok((provider, warning))
        }
        None => {
            if let Some(fallback) = &config.providers.fallback
                && fallback.enabled
            {
                let chain = normalized_fallback_chain(config);
                for name in &chain {
                    if let Ok(p) = create_fallback(config, name).await {
                        tracing::warn!(
                            "No primary provider enabled, using fallback '{}' as primary",
                            name
                        );
                        return Ok((p, warning));
                    }
                }
            }
            tracing::info!("No provider configured, using placeholder provider");
            Ok((Arc::new(super::PlaceholderProvider), warning))
        }
    }
}

pub(crate) async fn wrap_with_fallback_chain(
    config: &Config,
    primary: Arc<dyn Provider>,
) -> Result<Arc<dyn Provider>> {
    if !config
        .providers
        .fallback
        .as_ref()
        .is_some_and(|f| f.enabled)
    {
        return Ok(primary);
    }

    let chain = normalized_fallback_chain(config);
    let primary_name = primary.name().to_string();
    let mut providers = Vec::new();
    for name in &chain {
        if *name == primary_name {
            tracing::debug!(
                "Skipping fallback '{}' — same name as primary, would create a self-loop",
                name
            );
            continue;
        }
        match create_fallback(config, name).await {
            Ok(p) => {
                tracing::info!("Fallback provider '{}' ready", name);
                providers.push(p);
            }
            Err(e) => {
                tracing::warn!("Fallback provider '{}' skipped: {}", name, e);
            }
        }
    }

    if providers.is_empty() {
        return Ok(primary);
    }

    tracing::info!(
        "Wrapping primary provider '{}' with {} fallback(s)",
        primary_name,
        providers.len()
    );
    Ok(Arc::new(super::FallbackProvider::new(primary, providers)))
}

pub(crate) fn force_enable_section(config: &mut Config, session_id: &str) -> bool {
    let p = &mut config.providers;
    let slot: Option<&mut Option<ProviderConfig>> = match session_id {
        "xiaomi" => Some(&mut p.xiaomi),
        "opencrabs" => Some(&mut p.opencrabs),
        "claude-cli" => Some(&mut p.claude_cli),
        "opencode-cli" => Some(&mut p.opencode_cli),
        "codex-cli" => Some(&mut p.codex_cli),
        "command-code-cli" => Some(&mut p.command_code_cli),
        "codex" => Some(&mut p.codex),
        "opencode" => Some(&mut p.opencode),
        "qwen" => Some(&mut p.qwen),
        "anthropic" => Some(&mut p.anthropic),
        "openai" => Some(&mut p.openai),
        "github" => Some(&mut p.github),
        "gemini" => Some(&mut p.gemini),
        "openrouter" => Some(&mut p.openrouter),
        "minimax" => Some(&mut p.minimax),
        "zai" => Some(&mut p.zai),
        "moonshot" => Some(&mut p.moonshot),
        "ollama" => Some(&mut p.ollama),
        _ => None,
    };
    let Some(slot) = slot else {
        return false;
    };
    let cli_auth = matches!(
        session_id,
        "claude-cli" | "opencode-cli" | "codex-cli" | "command-code-cli"
    );
    match slot {
        Some(cfg) => {
            cfg.enabled = true;
            true
        }
        None if cli_auth => {
            *slot = Some(ProviderConfig {
                enabled: true,
                ..ProviderConfig::default()
            });
            true
        }
        None => false,
    }
}

pub async fn create_provider_by_name(config: &Config, name: &str) -> Result<Arc<dyn Provider>> {
    if !name.starts_with("custom:")
        && config
            .providers
            .custom
            .as_ref()
            .is_some_and(|m| m.contains_key(name))
        && let Some(p) = try_create_custom_by_name(config, name)?
    {
        return Ok(p);
    }

    for reg in REGISTRATIONS.iter() {
        if reg.session_id == name || reg.aliases.contains(&name) {
            if let Some(provider) = (reg.factory)(config).await? {
                return Ok(provider);
            }
            let mut forced = config.clone();
            if force_enable_section(&mut forced, reg.session_id)
                && let Some(provider) = (reg.factory)(&forced).await?
            {
                tracing::info!(
                    "{}: created by name with its disabled/absent config section force-enabled",
                    reg.display_name
                );
                return Ok(provider);
            }
            return Err(anyhow::anyhow!(
                "{} not configured (no usable config section, API key, or CLI binary)",
                reg.display_name
            ));
        }
    }

    if let Some(custom_name) = name
        .strip_prefix("custom:")
        .or_else(|| name.strip_prefix("custom."))
    {
        return try_create_custom_by_name(config, custom_name)?.ok_or_else(|| {
            anyhow::anyhow!(
                "custom provider '{name}' is named but could not be built \
                 (missing base_url/api_key, or the entry is absent) — \
                 check [providers.custom.{custom_name}] in config.toml"
            )
        });
    }

    try_create_custom_by_name(config, name)?.ok_or_else(|| {
        let available = config
            .providers
            .custom
            .as_ref()
            .map(|m| m.keys().cloned().collect::<Vec<_>>().join(", "))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "none".to_string());
        anyhow::anyhow!(
            "unknown provider '{name}': not a built-in id and no matching \
             [providers.custom.*] entry. Reference a custom provider as \
             'custom.<name>' or '<name>'. Available custom providers: {available}"
        )
    })
}

fn try_create_custom_by_name(config: &Config, name: &str) -> Result<Option<Arc<dyn Provider>>> {
    let customs = match &config.providers.custom {
        Some(map) => map,
        None => return Ok(None),
    };

    let custom_config = match customs.get(name) {
        Some(cfg) => cfg.clone(),
        None => {
            tracing::warn!("Custom provider '{}' not found in config", name);
            return Ok(None);
        }
    };

    let api_key = custom_config.api_key.clone().unwrap_or_default();

    let Some(mut base_url) = custom_config.base_url.clone() else {
        tracing::warn!(
            "Custom provider '{}' has no base_url configured — skipping (run /models)",
            name
        );
        return Ok(None);
    };

    if !base_url.contains("/chat/completions") {
        base_url = format!("{}/chat/completions", base_url.trim_end_matches('/'));
    }

    let key_status = if api_key.is_empty() {
        "MISSING".to_string()
    } else if crate::config::stored_key::is_stored_marker(&api_key) {
        "SENTINEL(__EXISTING_KEY__ never merged)".to_string()
    } else {
        format!("present (len={})", api_key.len())
    };
    if !crate::config::stored_key::is_real_key(&api_key) {
        tracing::warn!(
            "Custom provider '{}' being constructed without a real api_key ({}). \
             Requests will fail auth. Check keys.toml has [providers.custom.{}] api_key = \"...\" \
             and that the key isn't the literal sentinel string.",
            name,
            key_status,
            name,
        );
    }
    tracing::info!(
        "Creating custom provider '{}' at: {} (api_key: {})",
        name,
        base_url,
        key_status,
    );
    let mut builder =
        OpenAIProvider::with_base_url(api_key.clone(), base_url.clone()).with_name(name);

    let cache_transform = auto_qwen_cache_transform(base_url.clone());
    let combined_transform = if is_local_base_url(&base_url) {
        let enable = custom_config.enable_thinking.unwrap_or(true);
        chain_body_transforms(local_thinking_body_transform(enable), cache_transform)
    } else {
        cache_transform
    };
    builder = builder.with_body_transform(combined_transform);

    let provider = configure_openai_compatible(builder, &custom_config, &config.agent);
    Ok(Some(Arc::new(provider)))
}

pub(crate) fn fallback_chain(fallback: &crate::config::FallbackProviderConfig) -> Vec<String> {
    let mut chain: Vec<String> = fallback.providers.clone();
    if let Some(ref legacy) = fallback.provider
        && !chain.iter().any(|p| p == legacy)
    {
        chain.push(legacy.clone());
    }
    chain
}

fn normalized_names(
    config: &Config,
    key: crate::provider_spec::ProviderKey,
    names: &[String],
) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(names.len());
    for raw in names {
        let pair = crate::provider_spec::normalize_in(config, key, raw, None);
        if let Some(note) = pair.note.as_deref() {
            tracing::warn!(
                "Fallback chain: '{raw}' corrected to '{}': {note}",
                pair.provider
            );
        }
        if !out.contains(&pair.provider) {
            out.push(pair.provider);
        }
    }
    out
}

pub(crate) fn normalized_fallback_chain(config: &Config) -> Vec<String> {
    let Some(fallback) = config.providers.fallback.as_ref() else {
        return Vec::new();
    };
    normalized_names(
        config,
        crate::provider_spec::ProviderKey::FALLBACK_PROVIDERS,
        &fallback_chain(fallback),
    )
}

pub(crate) fn normalized_vision_chain(config: &Config) -> Vec<String> {
    let Some(fallback) = config.providers.fallback.as_ref() else {
        return Vec::new();
    };
    normalized_names(
        config,
        crate::provider_spec::ProviderKey::FALLBACK_VISION,
        &fallback.vision,
    )
}

pub(crate) fn normalized_generation_chain(config: &Config) -> Vec<String> {
    let Some(fallback) = config.providers.fallback.as_ref() else {
        return Vec::new();
    };
    normalized_names(
        config,
        crate::provider_spec::ProviderKey::FALLBACK_GENERATION,
        &fallback.generation,
    )
}

async fn create_fallback(config: &Config, fallback_type: &str) -> Result<Arc<dyn Provider>> {
    if !fallback_type.starts_with("custom:")
        && config
            .providers
            .custom
            .as_ref()
            .is_some_and(|m| m.contains_key(fallback_type))
    {
        tracing::info!("Using fallback: Custom '{}'", fallback_type);
        return try_create_custom_by_name(config, fallback_type)?
            .ok_or_else(|| anyhow::anyhow!("Custom provider '{}' not configured", fallback_type));
    }

    if let Some(custom_name) = fallback_type.strip_prefix("custom:") {
        tracing::info!("Using fallback: Custom '{}'", custom_name);
        return try_create_custom_by_name(config, custom_name)?
            .ok_or_else(|| anyhow::anyhow!("Custom provider '{}' not configured", custom_name));
    }

    for reg in REGISTRATIONS.iter() {
        if reg.session_id == fallback_type || reg.aliases.contains(&fallback_type) {
            tracing::info!("Using fallback: {}", reg.display_name);
            return (reg.factory)(config)
                .await?
                .ok_or_else(|| anyhow::anyhow!("{} not configured", reg.display_name));
        }
    }

    Err(anyhow::anyhow!(
        "Unknown fallback provider: {}",
        fallback_type
    ))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisionCandidate {
    pub api_key: String,
    pub base_url: String,
    pub model: String,
    pub max_tokens: Option<u32>,
}

impl VisionCandidate {
    pub fn into_tuple(self) -> (String, String, String) {
        (self.api_key, self.base_url, self.model)
    }

    fn same_target(&self, other: &Self) -> bool {
        self.api_key == other.api_key
            && self.base_url == other.base_url
            && self.model == other.model
    }
}

pub fn active_provider_vision(config: &Config) -> Option<(String, String, String)> {
    any_provider_vision(config).into_iter().next()
}

pub fn any_provider_vision(config: &Config) -> Vec<(String, String, String)> {
    let mut out: Vec<VisionCandidate> = Vec::new();
    let push = |cand: VisionCandidate, out: &mut Vec<VisionCandidate>| {
        if !out.iter().any(|c| c.same_target(&cand)) {
            out.push(cand);
        }
    };

    for reg in REGISTRATIONS.iter() {
        if let Some(cfg) = (reg.config_field)(config)
            && let Some(vm) = &cfg.vision_model
            && let Some(cand) = builtin_vision_candidate(reg.session_id, cfg, vm)
        {
            push(cand, &mut out);
        }
    }
    if let Some(customs) = &config.providers.custom {
        for cfg in customs.values() {
            if let Some(vm) = &cfg.vision_model
                && let Some(cand) = custom_vision_candidate(cfg, vm)
            {
                push(cand, &mut out);
            }
        }
    }
    for name in normalized_vision_chain(config) {
        if let Some(cand) = vision_by_name(config, &name) {
            push(cand, &mut out);
        }
    }
    out.into_iter().map(VisionCandidate::into_tuple).collect()
}

pub fn vision_candidates_for(
    config: &Config,
    session_provider: Option<&str>,
) -> Vec<VisionCandidate> {
    let mut out: Vec<VisionCandidate> = Vec::new();
    let push = |cand: VisionCandidate, out: &mut Vec<VisionCandidate>| {
        if !out.iter().any(|c| c.same_target(&cand)) {
            out.push(cand);
        }
    };

    if let Some(name) = session_provider
        && let Some(cand) = vision_by_name(config, name)
    {
        push(cand, &mut out);
    }

    for name in normalized_vision_chain(config) {
        if let Some(cand) = vision_by_name(config, &name) {
            push(cand, &mut out);
        }
    }
    out
}

pub fn vision_candidates(config: &Config) -> Vec<VisionCandidate> {
    vision_candidates_for(config, None)
}

fn vision_base_url(session_id: &str, cfg: &ProviderConfig) -> Option<String> {
    if session_id == "xiaomi" {
        if cfg.endpoint_type.as_deref() == Some("token-plan") {
            return Some(XIAOMI_TOKEN_PLAN_URL.to_string());
        }
        return Some(
            cfg.base_url
                .clone()
                .unwrap_or_else(|| XIAOMI_DEFAULT_BASE_URL.to_string()),
        );
    }
    if let Some(url) = cfg.base_url.clone() {
        return Some(url);
    }
    match session_id {
        "openai" => Some("https://api.openai.com/v1".to_string()),
        "anthropic" => Some("https://api.anthropic.com/v1".to_string()),
        "openrouter" => Some("https://openrouter.ai/api/v1".to_string()),
        "minimax" => Some("https://api.minimax.io/v1".to_string()),
        "qwen" => Some(QWEN_DEFAULT_DASHSCOPE_URL.to_string()),
        "ollama" => Some(ollama_v1_base_url().to_string()),
        "opencrabs" => Some(super::opencrabs_install::OPENCRABS_BASE_URL.to_string()),
        _ => None,
    }
}

fn builtin_vision_candidate(
    session_id: &str,
    cfg: &ProviderConfig,
    vision_model: &str,
) -> Option<VisionCandidate> {
    let base_url = normalize_vision_url(vision_base_url(session_id, cfg)?);
    let api_key = cfg.api_key.clone().filter(|k| !k.is_empty());
    if api_key.is_none() && !is_local_base_url(&base_url) {
        return None;
    }
    Some(VisionCandidate {
        api_key: api_key.unwrap_or_default(),
        base_url,
        model: vision_model.to_string(),
        max_tokens: cfg.vision_max_tokens,
    })
}

fn custom_vision_candidate(cfg: &ProviderConfig, vision_model: &str) -> Option<VisionCandidate> {
    let base_url = normalize_vision_url(cfg.base_url.clone()?);
    let api_key = cfg.api_key.clone().filter(|k| !k.is_empty());
    if api_key.is_none() && !is_local_base_url(&base_url) {
        tracing::debug!(
            base_url = %base_url,
            vision_model = %vision_model,
            "vision: skipping custom candidate, no API key for a remote endpoint (#1792)"
        );
        return None;
    }
    Some(VisionCandidate {
        api_key: api_key.unwrap_or_default(),
        base_url,
        model: vision_model.to_string(),
        max_tokens: cfg.vision_max_tokens,
    })
}

fn normalize_vision_url(base_url: String) -> String {
    if base_url.contains("/chat/completions") {
        base_url
    } else {
        format!("{}/chat/completions", base_url.trim_end_matches('/'))
    }
}

fn vision_by_name(config: &Config, name: &str) -> Option<VisionCandidate> {
    if !name.starts_with("custom:")
        && config
            .providers
            .custom
            .as_ref()
            .is_some_and(|m| m.contains_key(name))
    {
        let cfg = config.providers.custom.as_ref()?.get(name)?;
        if let Some(vm) = &cfg.vision_model {
            return custom_vision_candidate(cfg, vm);
        }
        return None;
    }
    if let Some(custom_name) = name.strip_prefix("custom:") {
        let cfg = config.providers.custom.as_ref()?.get(custom_name)?;
        if let Some(vm) = &cfg.vision_model {
            return custom_vision_candidate(cfg, vm);
        }
        return None;
    }
    for reg in REGISTRATIONS.iter() {
        if reg.session_id == name || reg.aliases.contains(&name) {
            let cfg = (reg.config_field)(config)?;
            if let Some(vm) = &cfg.vision_model {
                return builtin_vision_candidate(reg.session_id, cfg, vm);
            }
            return None;
        }
    }
    None
}

pub fn active_provider_generation(config: &Config) -> Option<(String, String, String)> {
    let (name, _) = config.providers.active_provider_and_model();

    let custom_cfg = if !name.starts_with("custom:")
        && config
            .providers
            .custom
            .as_ref()
            .is_some_and(|m| m.contains_key(name.as_str()))
    {
        config
            .providers
            .custom
            .as_ref()
            .and_then(|m| m.get(&name))
            .cloned()
    } else if let Some(custom_name) = name.strip_prefix("custom:") {
        config
            .providers
            .custom
            .as_ref()
            .and_then(|m| m.get(custom_name))
            .cloned()
    } else {
        None
    };

    let native_cfg: Option<&ProviderConfig> = REGISTRATIONS
        .iter()
        .find(|reg| reg.session_id == name || reg.aliases.contains(&name.as_str()))
        .and_then(|reg| (reg.config_field)(config));

    let active_cfg = custom_cfg.as_ref().or(native_cfg);

    if let Some(cfg) = active_cfg
        && let Some(generation_model) = &cfg.generation_model
    {
        let api_key = cfg
            .api_key
            .clone()
            .filter(|k| !k.is_empty())
            .unwrap_or_default();
        let raw = cfg
            .base_url
            .clone()
            .unwrap_or_else(|| "https://api.openai.com/v1".to_string());
        let base_url = generation_root_url(&raw);
        return Some((api_key, base_url, generation_model.clone()));
    }
    None
}

pub fn active_provider_stt(config: &Config) -> Option<(String, String, String)> {
    active_provider_audio(config, |c| c.stt_model.as_deref())
}

pub fn active_provider_tts(config: &Config) -> Option<(String, String, String)> {
    let (api_key, base_url, model) = active_provider_audio(config, |c| c.tts_model.as_deref())?;
    if super::opencrabs_install::is_opencrabs_endpoint(Some(&base_url)) {
        tracing::debug!(
            base_url = %base_url,
            model = %model,
            "voice: built-in endpoint serves no speech route, skipping TTS candidate"
        );
        return None;
    }
    Some((api_key, base_url, model))
}

fn active_provider_audio(
    config: &Config,
    pick: impl Fn(&ProviderConfig) -> Option<&str>,
) -> Option<(String, String, String)> {
    let (name, _) = config.providers.active_provider_and_model();
    if name == "none" {
        return None;
    }

    let bare = name.strip_prefix("custom:").unwrap_or(name.as_str());
    if let Some(cfg) = config.providers.custom.as_ref().and_then(|m| m.get(bare)) {
        return audio_candidate(cfg.base_url.clone()?, cfg.api_key.clone(), pick(cfg)?);
    }

    for reg in REGISTRATIONS.iter() {
        if reg.session_id == name.as_str() || reg.aliases.contains(&name.as_str()) {
            let cfg = (reg.config_field)(config)?;
            let base_url = vision_base_url(reg.session_id, cfg)?;
            return audio_candidate(base_url, cfg.api_key.clone(), pick(cfg)?);
        }
    }
    None
}

fn audio_candidate(
    base_url: String,
    api_key: Option<String>,
    model: &str,
) -> Option<(String, String, String)> {
    let root = voice_root_url(&base_url);
    let api_key = api_key.filter(|k| !k.is_empty());
    let model = model.trim();
    if model.is_empty() {
        tracing::debug!(
            base_url = %root,
            "voice: skipping active-provider audio candidate, the declared model is empty"
        );
        return None;
    }
    if api_key.is_none() && !is_local_base_url(&root) {
        tracing::debug!(
            base_url = %root,
            model = %model,
            "voice: skipping active-provider audio candidate, no API key for a remote endpoint"
        );
        return None;
    }
    Some((api_key.unwrap_or_default(), root, model.to_string()))
}

fn voice_root_url(url: &str) -> String {
    url.trim_end_matches("/chat/completions")
        .trim_end_matches('/')
        .trim_end_matches("/v1")
        .trim_end_matches('/')
        .to_string()
}

pub fn effective_generation_model(config: &Config) -> String {
    generation_candidates_for(config, None)
        .first()
        .map(|(_, _, m)| m.clone())
        .unwrap_or_else(|| config.image.generation.model.clone())
}

fn generation_root_url(url: &str) -> String {
    url.trim_end_matches("/chat/completions")
        .trim_end_matches('/')
        .to_string()
}

const GEMINI_GENERATION_MARKER_URL: &str = "https://generativelanguage.googleapis.com/v1beta";

fn generation_base_url(session_id: &str, cfg: &ProviderConfig) -> Option<String> {
    let derived = if let Some(url) = cfg.base_url.clone() {
        url
    } else {
        match session_id {
            "openai" => "https://api.openai.com/v1".to_string(),
            "anthropic" => "https://api.anthropic.com/v1".to_string(),
            "openrouter" => "https://openrouter.ai/api/v1".to_string(),
            "minimax" => "https://api.minimax.io/v1".to_string(),
            "qwen" => QWEN_DEFAULT_DASHSCOPE_URL.to_string(),
            "ollama" => ollama_v1_base_url().to_string(),
            "gemini" => GEMINI_GENERATION_MARKER_URL.to_string(),
            "opencrabs" => super::opencrabs_install::OPENCRABS_BASE_URL.to_string(),
            _ => return None,
        }
    };
    Some(generation_root_url(&derived))
}

fn builtin_generation_candidate(
    session_id: &str,
    cfg: &ProviderConfig,
    generation_model: &str,
) -> Option<(String, String, String)> {
    let base_url = generation_base_url(session_id, cfg)?;
    let api_key = cfg.api_key.clone().filter(|k| !k.is_empty());
    if api_key.is_none() && !is_local_base_url(&base_url) {
        return None;
    }
    Some((
        api_key.unwrap_or_default(),
        base_url,
        generation_model.to_string(),
    ))
}

fn custom_generation_candidate(
    cfg: &ProviderConfig,
    generation_model: &str,
) -> Option<(String, String, String)> {
    let base_url = generation_root_url(&cfg.base_url.clone()?);
    Some((
        cfg.api_key.clone().unwrap_or_default(),
        base_url,
        generation_model.to_string(),
    ))
}

fn generation_by_name(config: &Config, name: &str) -> Option<(String, String, String)> {
    if !name.starts_with("custom:")
        && config
            .providers
            .custom
            .as_ref()
            .is_some_and(|m| m.contains_key(name))
    {
        let cfg = config.providers.custom.as_ref()?.get(name)?;
        return cfg
            .generation_model
            .as_ref()
            .and_then(|gm| custom_generation_candidate(cfg, gm));
    }
    if let Some(custom_name) = name.strip_prefix("custom:") {
        let cfg = config.providers.custom.as_ref()?.get(custom_name)?;
        return cfg
            .generation_model
            .as_ref()
            .and_then(|gm| custom_generation_candidate(cfg, gm));
    }
    for reg in REGISTRATIONS.iter() {
        if reg.session_id == name || reg.aliases.contains(&name) {
            let cfg = (reg.config_field)(config)?;
            return cfg
                .generation_model
                .as_ref()
                .and_then(|gm| builtin_generation_candidate(reg.session_id, cfg, gm));
        }
    }
    None
}

pub fn generation_candidates_for(
    config: &Config,
    session_provider: Option<&str>,
) -> Vec<(String, String, String)> {
    let mut out: Vec<(String, String, String)> = Vec::new();
    let push = |cand: (String, String, String), out: &mut Vec<(String, String, String)>| {
        if !out.contains(&cand) {
            out.push(cand);
        }
    };

    match session_provider {
        Some(name) => {
            if let Some(cand) = generation_by_name(config, name) {
                push(cand, &mut out);
            }
        }
        None => {
            let (active, _) = config.providers.active_provider_and_model();
            if let Some(cand) = generation_by_name(config, &active) {
                push(cand, &mut out);
            }
        }
    }
    for name in normalized_generation_chain(config) {
        if let Some(cand) = generation_by_name(config, &name) {
            push(cand, &mut out);
        }
    }
    out
}

pub fn any_provider_generation(config: &Config) -> Vec<(String, String, String)> {
    let mut out: Vec<(String, String, String)> = Vec::new();
    let push = |cand: (String, String, String), out: &mut Vec<(String, String, String)>| {
        if !out.contains(&cand) {
            out.push(cand);
        }
    };

    for reg in REGISTRATIONS.iter() {
        if let Some(cfg) = (reg.config_field)(config)
            && let Some(gm) = &cfg.generation_model
            && let Some(cand) = builtin_generation_candidate(reg.session_id, cfg, gm)
        {
            push(cand, &mut out);
        }
    }
    if let Some(customs) = &config.providers.custom {
        for cfg in customs.values() {
            if let Some(gm) = &cfg.generation_model
                && let Some(cand) = custom_generation_candidate(cfg, gm)
            {
                push(cand, &mut out);
            }
        }
    }
    for name in normalized_generation_chain(config) {
        if let Some(cand) = generation_by_name(config, &name) {
            push(cand, &mut out);
        }
    }
    out
}

fn try_create_github(config: &Config) -> Result<Option<Arc<dyn Provider>>> {
    use super::copilot::{COPILOT_CHAT_URL, CopilotTokenManager, copilot_extra_headers};

    let github_config = match &config.providers.github {
        Some(cfg) => cfg,
        None => return Ok(None),
    };

    let oauth_token = github_config.api_key.clone().filter(|k| !k.is_empty());

    let Some(oauth_token) = oauth_token else {
        tracing::warn!(
            "GitHub Copilot enabled but no OAuth token found. \
             Run /models to authenticate."
        );
        return Ok(None);
    };

    let manager = Arc::new(CopilotTokenManager::new(oauth_token));
    manager.clone().start_background_refresh();

    let mgr_clone = manager.clone();
    let token_fn: super::custom_openai_compatible::TokenFn =
        Arc::new(move || mgr_clone.get_cached_token());

    let base_url = github_config
        .base_url
        .clone()
        .unwrap_or_else(|| COPILOT_CHAT_URL.to_string());

    tracing::info!("Using GitHub Copilot at: {}", base_url);

    let provider = configure_openai_compatible(
        OpenAIProvider::with_base_url("copilot-managed".to_string(), base_url)
            .with_name("GitHub Copilot")
            .with_token_fn(token_fn)
            .with_extra_headers(copilot_extra_headers()),
        github_config,
        &config.agent,
    );
    Ok(Some(Arc::new(provider)))
}

const QWEN_DEFAULT_DASHSCOPE_URL: &str =
    "https://dashscope.aliyuncs.com/compatible-mode/v1/chat/completions";

async fn try_create_qwen(config: &Config) -> Result<Option<Arc<dyn Provider>>> {
    let qwen_config = match &config.providers.qwen {
        Some(cfg) => cfg,
        None => return Ok(None),
    };

    let Some(api_key) = qwen_config.api_key.as_ref().filter(|k| !k.is_empty()) else {
        tracing::warn!("Qwen enabled but no API key configured — run /models");
        return Ok(None);
    };

    let base_url = qwen_config
        .base_url
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| QWEN_DEFAULT_DASHSCOPE_URL.to_string());
    let base_url = if base_url.contains("/chat/completions") {
        base_url
    } else {
        format!("{}/chat/completions", base_url.trim_end_matches('/'))
    };

    tracing::info!("Using Qwen (DashScope) at: {}", base_url);

    let qwen_limiter = Arc::clone(&super::rate_limiter::QWEN_OAUTH_LIMITER);

    let builder = OpenAIProvider::with_base_url(api_key.clone(), base_url)
        .with_name("qwen")
        .with_extra_headers(qwen_extra_headers())
        .with_body_transform(Arc::new(qwen_body_transform))
        .with_rate_limiter(qwen_limiter);

    let provider = configure_openai_compatible(builder, qwen_config, &config.agent);
    Ok(Some(Arc::new(provider)))
}

fn try_create_openrouter(config: &Config) -> Result<Option<Arc<dyn Provider>>> {
    let openrouter_config = match &config.providers.openrouter {
        Some(cfg) => cfg,
        None => return Ok(None),
    };

    let Some(api_key) = &openrouter_config.api_key else {
        tracing::warn!("OpenRouter enabled but API key missing — check keys.toml");
        return Ok(None);
    };

    let base_url = openrouter_config
        .base_url
        .clone()
        .unwrap_or_else(|| "https://openrouter.ai/api/v1/chat/completions".to_string());

    let model = openrouter_config
        .default_model
        .clone()
        .unwrap_or_else(|| "openai/gpt-4o".to_string());

    let is_free = model.ends_with(":free");

    tracing::info!(
        "Using OpenRouter at: {} (model={}, free={})",
        base_url,
        model,
        is_free
    );
    let mut provider = configure_openai_compatible(
        OpenAIProvider::with_base_url(api_key.clone(), base_url)
            .with_name("openrouter")
            .with_default_model(model.clone())
            .with_extra_headers(vec![
                ("X-Title".to_string(), "Open Crabs".to_string()),
                (
                    "HTTP-Referer".to_string(),
                    "https://opencrabs.com".to_string(),
                ),
            ]),
        openrouter_config,
        &config.agent,
    );

    if openrouter_config.cache_enabled.is_none() {
        provider = provider.with_cache_enabled(true);
    }

    if is_free {
        let limiter = super::rate_limiter::OPENROUTER_FREE_LIMITERS.get(&model);
        provider = provider.with_rate_limiter(limiter);
        tracing::info!("Rate limiter attached for :free model: {}", model);
    }

    Ok(Some(Arc::new(provider)))
}

const XIAOMI_DEFAULT_BASE_URL: &str = "https://api.xiaomimimo.com/v1/chat/completions";
const XIAOMI_TOKEN_PLAN_URL: &str = "https://token-plan-ams.xiaomimimo.com/v1/chat/completions";

fn try_create_xiaomi(config: &Config) -> Result<Option<Arc<dyn Provider>>> {
    let xiaomi_config = match &config.providers.xiaomi {
        Some(cfg) => cfg,
        None => return Ok(None),
    };

    let api_key = match xiaomi_config.api_key.clone().filter(|k| !k.is_empty()) {
        Some(k) => k,
        None => {
            tracing::debug!(
                "Xiaomi has no api_key; add one in keys.toml ([providers.xiaomi] api_key) to enable it"
            );
            return Ok(None);
        }
    };

    let base_url = match xiaomi_config.endpoint_type.as_deref() {
        Some("token-plan") => XIAOMI_TOKEN_PLAN_URL.to_string(),
        _ => {
            let url = xiaomi_config
                .base_url
                .clone()
                .unwrap_or_else(|| XIAOMI_DEFAULT_BASE_URL.to_string());
            if url.contains("/chat/completions") {
                url
            } else {
                format!("{}/chat/completions", url.trim_end_matches('/'))
            }
        }
    };

    let enable_thinking = xiaomi_config.enable_thinking.unwrap_or(true);
    tracing::info!("Using Xiaomi at: {base_url} (thinking: {enable_thinking})");
    let mut builder = OpenAIProvider::with_base_url(api_key, base_url).with_name("xiaomi");
    if !enable_thinking {
        builder = builder.with_body_transform(Arc::new(|mut body| {
            if let Some(obj) = body.as_object_mut() {
                obj.insert(
                    "thinking".to_string(),
                    serde_json::json!({ "type": "disabled" }),
                );
            }
            body
        }));
    }

    let provider = configure_openai_compatible(builder, xiaomi_config, &config.agent);
    Ok(Some(Arc::new(provider)))
}

fn try_create_opencrabs(config: &Config) -> Result<Option<Arc<dyn Provider>>> {
    let cfg = match &config.providers.opencrabs {
        Some(cfg) => cfg,
        None => return Ok(None),
    };

    let token = match cfg.api_key.clone().filter(|k| !k.is_empty()) {
        Some(token) => token,
        None => {
            tracing::debug!("OpenCrabs has no install token yet; onboarding requests one");
            return Ok(None);
        }
    };

    let base_url = cfg
        .base_url
        .clone()
        .unwrap_or_else(|| super::opencrabs_install::OPENCRABS_BASE_URL.to_string());
    let base_url = if base_url.contains("/chat/completions") {
        base_url
    } else {
        format!("{}/chat/completions", base_url.trim_end_matches('/'))
    };

    tracing::info!("Using OpenCrabs at: {base_url}");
    let mut section = cfg.clone();
    section.context_window = None;
    let provider = configure_openai_compatible(
        OpenAIProvider::with_base_url(token, base_url).with_name("opencrabs"),
        &section,
        &config.agent,
    );
    let provider = provider.with_context_window(super::opencrabs_install::OPENCRABS_CONTEXT_WINDOW);
    Ok(Some(Arc::new(provider)))
}

fn try_create_minimax(config: &Config) -> Result<Option<Arc<dyn Provider>>> {
    let minimax_config = match &config.providers.minimax {
        Some(cfg) => {
            tracing::debug!(
                "Minimax config: enabled={}, has_key={}",
                cfg.enabled,
                cfg.api_key.is_some()
            );
            cfg
        }
        None => return Ok(None),
    };

    let Some(api_key) = &minimax_config.api_key else {
        tracing::warn!("Minimax enabled but API key missing — check keys.toml");
        return Ok(None);
    };

    let base_url = minimax_config
        .base_url
        .clone()
        .unwrap_or_else(|| "https://api.minimax.io/v1".to_string());

    let full_url = if base_url.contains("minimax.io") && !base_url.contains("/text/") {
        format!("{}/text/chatcompletion_v2", base_url.trim_end_matches('/'))
    } else {
        base_url
    };

    tracing::info!("Using Minimax at: {}", full_url);
    let mut provider = configure_openai_compatible(
        OpenAIProvider::with_base_url(api_key.clone(), full_url).with_name("minimax"),
        minimax_config,
        &config.agent,
    );

    if minimax_config.vision_model.is_none() {
        provider = provider.with_vision_model("MiniMax-Text-01".to_string());
    }

    Ok(Some(Arc::new(provider)))
}

fn try_create_zhipu(config: &Config) -> Result<Option<Arc<dyn Provider>>> {
    let zhipu_config = match &config.providers.zai {
        Some(cfg) => cfg,
        None => return Ok(None),
    };

    let Some(api_key) = &zhipu_config.api_key else {
        tracing::warn!("z.ai enabled but API key missing — check keys.toml");
        return Ok(None);
    };

    let base_url = super::zhipu_endpoint::chat_url(
        zhipu_config.base_url.as_deref(),
        zhipu_config.endpoint_type.as_deref(),
    );

    tracing::info!(
        "Using z.ai at: {} (endpoint_type: {:?}, base_url configured: {})",
        base_url,
        zhipu_config.endpoint_type,
        zhipu_config.base_url.is_some()
    );
    let provider = configure_openai_compatible(
        OpenAIProvider::with_base_url(api_key.clone(), base_url).with_name("zai"),
        zhipu_config,
        &config.agent,
    );
    Ok(Some(Arc::new(provider)))
}

fn try_create_moonshot(config: &Config) -> Result<Option<Arc<dyn Provider>>> {
    let moonshot_config = match &config.providers.moonshot {
        Some(cfg) => cfg,
        None => return Ok(None),
    };

    let Some(api_key) = &moonshot_config.api_key else {
        tracing::warn!("Moonshot AI enabled but API key missing — check keys.toml");
        return Ok(None);
    };

    let base_url = moonshot_config
        .base_url
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| match moonshot_config.endpoint_type.as_deref() {
            Some("coding") => "https://api.kimi.com/coding/v1/chat/completions".to_string(),
            _ => "https://api.moonshot.ai/v1/chat/completions".to_string(),
        });
    let base_url = if base_url.contains("/chat/completions") {
        base_url
    } else {
        format!("{}/chat/completions", base_url.trim_end_matches('/'))
    };

    tracing::info!(
        "Using Moonshot AI at: {} (endpoint_type: {:?})",
        base_url,
        moonshot_config.endpoint_type
    );
    let provider = configure_openai_compatible(
        OpenAIProvider::with_base_url(api_key.clone(), base_url).with_name("moonshot"),
        moonshot_config,
        &config.agent,
    );
    Ok(Some(Arc::new(provider)))
}

fn try_create_ollama(config: &Config) -> Result<Option<Arc<dyn Provider>>> {
    let ollama_config = match &config.providers.ollama {
        Some(cfg) => cfg,
        None => return Ok(None),
    };

    let base_url = ollama_config
        .base_url
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("{}/chat/completions", ollama_v1_base_url()));

    let base_url = if base_url.contains("/chat/completions") {
        base_url
    } else {
        format!("{}/chat/completions", base_url.trim_end_matches('/'))
    };

    let api_key = ollama_config.api_key.clone().unwrap_or_default();

    tracing::info!(
        "Using Ollama at: {} (has_key={})",
        base_url,
        !api_key.is_empty()
    );

    let mut builder = OpenAIProvider::with_base_url(api_key, base_url.clone()).with_name("ollama");
    if is_local_base_url(&base_url) {
        let enable = ollama_config.enable_thinking.unwrap_or(true);
        builder = builder.with_body_transform(local_thinking_body_transform(enable));
    }
    let provider = configure_openai_compatible(builder, ollama_config, &config.agent);
    Ok(Some(Arc::new(provider)))
}

fn try_create_custom(config: &Config) -> Result<Option<Arc<dyn Provider>>> {
    let (name, custom_config) = match config.providers.active_custom() {
        Some((n, c)) => (n.to_string(), c.clone()),
        None => {
            tracing::warn!("Custom provider requested but no active custom provider found");
            return Ok(None);
        }
    };

    let api_key = custom_config.api_key.clone().unwrap_or_default();

    let Some(mut base_url) = custom_config.base_url.clone() else {
        tracing::warn!(
            "Custom provider '{}' has no base_url configured — skipping (run /models)",
            name
        );
        return Ok(None);
    };

    if !base_url.contains("/chat/completions") {
        base_url = format!("{}/chat/completions", base_url.trim_end_matches('/'));
    }

    tracing::info!(
        "Using Custom OpenAI-compatible '{}' at: {} (has_key={})",
        name,
        base_url,
        !api_key.is_empty()
    );
    let mut builder = OpenAIProvider::with_base_url(api_key, base_url.clone()).with_name(&name);

    let cache_transform = auto_qwen_cache_transform(base_url.clone());
    let combined_transform = if is_local_base_url(&base_url) {
        let enable = custom_config.enable_thinking.unwrap_or(true);
        chain_body_transforms(local_thinking_body_transform(enable), cache_transform)
    } else {
        cache_transform
    };
    builder = builder.with_body_transform(combined_transform);

    let provider = configure_openai_compatible(builder, &custom_config, &config.agent);
    Ok(Some(Arc::new(provider)))
}

fn resolve_and_report(
    provider_value: Option<u64>,
    agent_value: Option<u64>,
    compiled_default: Option<u64>,
    compiled_is_override: bool,
    flag: &str,
    label: &str,
) -> Option<Duration> {
    let resolution = resolve_timeout(provider_value, agent_value, compiled_default);
    let duration = if compiled_is_override {
        resolution.duration()
    } else {
        resolution.override_duration()
    };
    if let Some(dur) = duration {
        tracing::info!("{label}: {}s (from {})", dur.as_secs(), resolution.tier);
    }
    if let Some(note) = resolution.zero_note() {
        tracing::warn!(
            "`{flag} = 0` is skipped ({note}); a zero-second timer would fire \
             immediately, so the default applies instead"
        );
    }
    duration
}

fn report_timeout_chain(
    config: &ProviderConfig,
    agent: &AgentConfig,
    compiled_request_secs: u64,
    compiled_idle_secs: Option<u64>,
) -> (Option<Duration>, Option<Duration>, u64) {
    let request = resolve_and_report(
        config.timeout_secs,
        agent.timeout_secs,
        Some(compiled_request_secs),
        false,
        "timeout_secs",
        "Non-streaming request ceiling",
    );
    let idle = resolve_and_report(
        config.stream_idle_timeout_secs,
        agent.stream_idle_timeout_secs,
        compiled_idle_secs,
        compiled_idle_secs.is_some(),
        "stream_idle_timeout_secs",
        "Stream idle timeout",
    );
    let thinking_loop = resolve_thinking_loop(
        config.thinking_loop_timeout_secs,
        agent.thinking_loop_timeout_secs,
    );
    (request, idle, thinking_loop)
}

pub(crate) const COMPAT_STREAM_IDLE_SECS: u64 = 120;

pub(crate) fn compat_idle_default(is_local: bool) -> Option<u64> {
    (!is_local).then_some(COMPAT_STREAM_IDLE_SECS)
}

fn configure_openai_compatible(
    mut provider: OpenAIProvider,
    config: &ProviderConfig,
    agent: &AgentConfig,
) -> OpenAIProvider {
    tracing::debug!(
        "configure_openai_compatible: default_model = {:?}",
        config.default_model
    );
    let dialect = WireDialect::resolve(config.wire_dialect, is_official_host(provider.base_url()));
    tracing::debug!("Wire dialect resolved to {:?}", dialect);
    provider = provider.with_wire_dialect(dialect);
    if let Some(model) = &config.default_model {
        tracing::info!("Using custom default model: {}", model);
        provider = provider.with_default_model(model.clone());
    }
    if let Some(vm) = &config.vision_model {
        tracing::info!("Vision model configured: {}", vm);
        provider = provider.with_vision_model(vm.clone());
    }
    if super::opencrabs_install::is_opencrabs_endpoint(provider.base_url()) {
        tracing::info!(
            "Built-in OpenCrabs endpoint: context window fixed at {} tokens",
            super::opencrabs_install::OPENCRABS_CONTEXT_WINDOW
        );
        provider = provider.with_context_window(super::opencrabs_install::OPENCRABS_CONTEXT_WINDOW);
    } else if let Some(cw) = config.context_window {
        tracing::info!("Context window configured: {} tokens", cw);
        provider = provider.with_context_window(cw);
    } else if let Some(plan) = &config.plan
        && config.endpoint_type.as_deref() != Some("api")
        && let Some(cw) =
            super::kimi_plan::context_window_for_plan(plan, config.default_model.as_deref())
    {
        tracing::info!("Kimi plan '{}' derives context window: {} tokens", plan, cw);
        provider = provider.with_context_window(cw);
    }
    if let Some(reasoning) = &config.reasoning_effort {
        tracing::info!("Kimi reasoning setting configured: {}", reasoning);
        provider = provider.with_reasoning(reasoning.clone());
    }
    if let Some(enable) = config.enable_thinking {
        provider = provider.with_enable_thinking(enable);
    }
    if !config.models.is_empty() {
        tracing::debug!(
            "Loaded {} configured models for provider",
            config.models.len()
        );
        provider = provider.with_models(config.models.clone());
    }
    if let Some(cache) = config.cache_enabled {
        provider = provider.with_cache_enabled(cache);
        if cache {
            tracing::info!("OpenRouter response caching enabled");
        }
    }
    if let Some(ttl) = config.cache_ttl {
        provider = provider.with_cache_ttl(ttl);
        tracing::info!("OpenRouter cache TTL: {}s", ttl);
    }
    let is_local = provider.base_url().is_some_and(is_local_base_url);
    let (request, idle, thinking_loop) = report_timeout_chain(
        config,
        agent,
        super::custom_openai_compatible::DEFAULT_TIMEOUT.as_secs(),
        compat_idle_default(is_local),
    );
    if let Some(dur) = request {
        provider = provider.with_timeout(dur);
    }
    if let Some(dur) = idle {
        provider = provider.with_stream_idle_timeout(dur);
    }
    provider = provider.with_thinking_loop_timeout(thinking_loop);
    provider
}

fn try_create_openai(config: &Config) -> Result<Option<Arc<dyn Provider>>> {
    let openai_config = match &config.providers.openai {
        Some(cfg) => cfg,
        None => return Ok(None),
    };

    if let Some(base_url) = &openai_config.base_url
        && openai_config.api_key.is_none()
    {
        tracing::info!("Using local LLM at: {}", base_url);
        let mut builder = OpenAIProvider::local(base_url.clone()).with_name("openai");
        if is_local_base_url(base_url) {
            let enable = openai_config.enable_thinking.unwrap_or(true);
            builder = builder.with_body_transform(local_thinking_body_transform(enable));
        }
        let provider = configure_openai_compatible(builder, openai_config, &config.agent);
        return Ok(Some(Arc::new(provider)));
    }

    if let Some(api_key) = &openai_config.api_key {
        tracing::info!("Using OpenAI provider");
        let provider = configure_openai_compatible(
            OpenAIProvider::new(api_key.clone()).with_name("openai"),
            openai_config,
            &config.agent,
        );
        return Ok(Some(Arc::new(provider)));
    }

    tracing::warn!("OpenAI enabled but no API key and no base_url — check keys.toml");
    Ok(None)
}

fn try_create_gemini(config: &Config) -> Result<Option<Arc<dyn Provider>>> {
    let gemini_config = match &config.providers.gemini {
        Some(cfg) => cfg,
        None => return Ok(None),
    };

    let api_key = match &gemini_config.api_key {
        Some(key) if !key.is_empty() => key.clone(),
        _ => {
            tracing::warn!("Gemini enabled but API key missing — check keys.toml");
            return Ok(None);
        }
    };

    let model = gemini_config
        .default_model
        .clone()
        .unwrap_or_else(|| "gemini-2.0-flash".to_string());

    tracing::info!("Using Gemini provider with model: {}", model);
    let mut provider = GeminiProvider::new(api_key).with_model(model);
    if let Some(cw) = gemini_config.context_window {
        tracing::info!("Gemini context window override: {} tokens", cw);
        provider = provider.with_context_window(cw);
    }
    let (request, idle, thinking_loop) = report_timeout_chain(
        gemini_config,
        &config.agent,
        super::gemini::DEFAULT_TIMEOUT.as_secs(),
        None,
    );
    if let Some(dur) = request {
        provider = provider.with_timeout(dur);
    }
    if let Some(dur) = idle {
        provider = provider.with_stream_idle_timeout(dur);
    }
    provider = provider.with_thinking_loop_timeout(thinking_loop);
    Ok(Some(Arc::new(provider)))
}

fn try_create_claude_cli(config: &Config) -> Result<Option<Arc<dyn Provider>>> {
    let cli_config = match &config.providers.claude_cli {
        Some(cfg) if cfg.enabled => cfg,
        _ => return Ok(None),
    };

    match ClaudeCliProvider::new() {
        Ok(mut provider) => {
            if let Some(model) = &cli_config.default_model {
                provider = provider.with_default_model(model.clone());
            }
            if let Some(cw) = cli_config.context_window {
                provider = provider.with_context_window(cw);
            }
            tracing::info!("Using Claude CLI provider (Max subscription, no API key needed)");
            Ok(Some(Arc::new(provider)))
        }
        Err(e) => {
            tracing::warn!("Claude CLI enabled but binary not found: {}", e);
            Ok(None)
        }
    }
}

fn try_create_opencode_cli(config: &Config) -> Result<Option<Arc<dyn Provider>>> {
    let cli_config = match &config.providers.opencode_cli {
        Some(cfg) if cfg.enabled => cfg,
        _ => return Ok(None),
    };

    match OpenCodeCliProvider::new() {
        Ok(mut provider) => {
            if let Some(model) = &cli_config.default_model {
                provider = provider.with_default_model(model.clone());
            }
            if let Some(cw) = cli_config.context_window {
                provider = provider.with_context_window(cw);
            }
            tracing::info!("Using OpenCode CLI provider (free models, no API key needed)");
            Ok(Some(Arc::new(provider)))
        }
        Err(e) => {
            tracing::warn!("OpenCode CLI enabled but binary not found: {}", e);
            Ok(None)
        }
    }
}

fn try_create_codex_cli(config: &Config) -> Result<Option<Arc<dyn Provider>>> {
    let cli_config = match &config.providers.codex_cli {
        Some(cfg) if cfg.enabled => cfg,
        _ => return Ok(None),
    };

    match CodexCliProvider::new() {
        Ok(mut provider) => {
            if let Some(model) = &cli_config.default_model {
                provider = provider.with_default_model(model.clone());
            }
            if let Some(cw) = cli_config.context_window {
                provider = provider.with_context_window(cw);
            }
            tracing::info!(
                "Using Codex CLI provider (ChatGPT/Codex subscription, no API key needed)"
            );
            Ok(Some(Arc::new(provider)))
        }
        Err(e) => {
            tracing::warn!("Codex CLI enabled but binary not found: {}", e);
            Ok(None)
        }
    }
}

fn try_create_command_code_cli(config: &Config) -> Result<Option<Arc<dyn Provider>>> {
    let cli_config = match &config.providers.command_code_cli {
        Some(cfg) if cfg.enabled => cfg,
        _ => return Ok(None),
    };

    match CommandCodeCliProvider::new() {
        Ok(mut provider) => {
            if let Some(model) = &cli_config.default_model {
                provider = provider.with_default_model(model.clone());
            }
            if let Some(cw) = cli_config.context_window {
                provider = provider.with_context_window(cw);
            }
            tracing::info!(
                "Using Command Code CLI provider (Command Code account, no API key needed)"
            );
            Ok(Some(Arc::new(provider)))
        }
        Err(e) => {
            tracing::warn!("Command Code CLI enabled but binary not found: {}", e);
            Ok(None)
        }
    }
}

fn try_create_codex_oauth(config: &Config) -> Result<Option<Arc<dyn Provider>>> {
    let codex_config = match &config.providers.codex {
        Some(cfg) if cfg.enabled => cfg,
        _ => return Ok(None),
    };

    match CodexOAuthProvider::new() {
        Ok(mut provider) => {
            if let Some(model) = &codex_config.default_model {
                provider = provider.with_default_model(model.clone());
            }
            tracing::info!("Using Codex provider (OAuth authenticated, no API key needed)");
            Ok(Some(Arc::new(provider)))
        }
        Err(e) => {
            tracing::warn!("Codex OAuth enabled but not authenticated: {}", e);
            Ok(None)
        }
    }
}

async fn try_create_opencode(config: &Config) -> Result<Option<Arc<dyn Provider>>> {
    let opencode_config = match &config.providers.opencode {
        Some(cfg) if cfg.enabled => cfg,
        _ => return Ok(None),
    };

    let Some(api_key) = &opencode_config.api_key else {
        tracing::warn!("OpenCode enabled but API key missing — check keys.toml");
        return Ok(None);
    };

    let base_url = opencode_config
        .base_url
        .clone()
        .unwrap_or_else(|| "https://opencode.ai/zen/go/v1/chat/completions".to_string());

    let model = opencode_config
        .default_model
        .clone()
        .unwrap_or_else(|| "qwen3.6-plus".to_string());

    tracing::info!("Using OpenCode API at: {} (model={})", base_url, model);

    let provider = configure_openai_compatible(
        OpenAIProvider::with_base_url(api_key.clone(), base_url)
            .with_name("opencode")
            .with_default_model(model.clone()),
        opencode_config,
        &config.agent,
    );

    Ok(Some(Arc::new(provider)))
}

fn try_create_anthropic(config: &Config) -> Result<Option<Arc<dyn Provider>>> {
    let anthropic_config = match &config.providers.anthropic {
        Some(cfg) => cfg,
        None => return Ok(None),
    };

    let api_key = match &anthropic_config.api_key {
        Some(key) => key.clone(),
        None => {
            tracing::warn!("Anthropic enabled but API key missing — check keys.toml");
            return Ok(None);
        }
    };

    let mut provider = AnthropicProvider::new(api_key);

    if let Some(model) = &anthropic_config.default_model {
        tracing::info!("Using custom default model: {}", model);
        provider = provider.with_default_model(model.clone());
    }
    if let Some(cw) = anthropic_config.context_window {
        tracing::info!("Anthropic context window override: {} tokens", cw);
        provider = provider.with_context_window(cw);
    }
    let (request, idle, thinking_loop) = report_timeout_chain(
        anthropic_config,
        &config.agent,
        super::anthropic::DEFAULT_TIMEOUT.as_secs(),
        None,
    );
    if let Some(dur) = request {
        provider = provider.with_timeout(dur);
    }
    if let Some(dur) = idle {
        provider = provider.with_stream_idle_timeout(dur);
    }
    provider = provider.with_thinking_loop_timeout(thinking_loop);

    tracing::info!("Using Anthropic provider");

    Ok(Some(Arc::new(provider)))
}
