use crate::shim::config::{ProviderConfig, ProviderConfigs};

pub struct ProviderMeta {
    pub id: &'static str,
    pub display_name: &'static str,
    pub config_section: &'static str,
    pub needs_api_key: bool,
}

pub const KNOWN_PROVIDERS: &[ProviderMeta] = &[
    ProviderMeta {
        id: "anthropic",
        display_name: "Anthropic",
        config_section: "providers.anthropic",
        needs_api_key: true,
    },
    ProviderMeta {
        id: "claude-cli",
        display_name: "Claude CLI",
        config_section: "providers.claude_cli",
        needs_api_key: false,
    },
    ProviderMeta {
        id: "codex-cli",
        display_name: "Codex CLI",
        config_section: "providers.codex_cli",
        needs_api_key: false,
    },
    ProviderMeta {
        id: "command-code-cli",
        display_name: "Command Code CLI",
        config_section: "providers.command_code_cli",
        needs_api_key: false,
    },
    ProviderMeta {
        id: "codex",
        display_name: "Codex",
        config_section: "providers.codex",
        needs_api_key: false,
    },
    ProviderMeta {
        id: "gemini",
        display_name: "Gemini",
        config_section: "providers.gemini",
        needs_api_key: true,
    },
    ProviderMeta {
        id: "github",
        display_name: "GitHub Copilot",
        config_section: "providers.github",
        needs_api_key: true,
    },
    ProviderMeta {
        id: "minimax",
        display_name: "MiniMax",
        config_section: "providers.minimax",
        needs_api_key: true,
    },
    ProviderMeta {
        id: "xiaomi",
        display_name: "Xiaomi",
        config_section: "providers.xiaomi",
        needs_api_key: true,
    },
    ProviderMeta {
        id: "openai",
        display_name: "OpenAI",
        config_section: "providers.openai",
        needs_api_key: true,
    },
    ProviderMeta {
        id: "ollama",
        display_name: "Ollama",
        config_section: "providers.ollama",
        needs_api_key: false,
    },
    ProviderMeta {
        id: "opencode",
        display_name: "OpenCode",
        config_section: "providers.opencode",
        needs_api_key: true,
    },
    ProviderMeta {
        id: "opencode-cli",
        display_name: "OpenCode CLI",
        config_section: "providers.opencode_cli",
        needs_api_key: false,
    },
    ProviderMeta {
        id: "opencrabs",
        display_name: "OpenCrabs",
        config_section: "providers.opencrabs",
        needs_api_key: true,
    },
    ProviderMeta {
        id: "openrouter",
        display_name: "OpenRouter",
        config_section: "providers.openrouter",
        needs_api_key: true,
    },
    ProviderMeta {
        id: "qwen",
        display_name: "Qwen",
        config_section: "providers.qwen",
        needs_api_key: true,
    },
    ProviderMeta {
        id: "zai",
        display_name: "z.ai",
        config_section: "providers.zai",
        needs_api_key: true,
    },
    ProviderMeta {
        id: "moonshot",
        display_name: "Moonshot AI",
        config_section: "providers.moonshot",
        needs_api_key: true,
    },
];

pub fn find_provider_meta(name: &str) -> Option<&'static ProviderMeta> {
    let n = name.trim().to_lowercase();
    KNOWN_PROVIDERS.iter().find(|p| {
        p.id == n
            || p.display_name.to_lowercase() == n
            || match p.id {
                "github" => n == "github copilot",
                "gemini" => n == "google" || n == "google gemini",
                "zai" => n == "zhipu" || n == "z.ai glm",
                "moonshot" => n == "kimi" || n == "moonshotai" || n == "moonshot ai",
                "claude-cli" => n == "claude_cli",
                "codex-cli" => n == "codex_cli",
                "command-code-cli" => n == "command_code_cli" || n == "cmd-cli",
                "codex" => n == "codex_oauth",
                "opencode-cli" => n == "opencode_cli",
                "opencode" => n == "opencode_api" || n == "opencode-ai",
                "ollama" => n == "ollama_local" || n == "ollama-cloud",
                _ => false,
            }
    })
}

pub fn normalize_provider_name(name: &str) -> String {
    if let Some(meta) = find_provider_meta(name) {
        return meta.id.to_string();
    }
    let lowered = name.trim().to_lowercase();
    if lowered.starts_with("custom:") {
        return lowered;
    }
    if let Some(inner) = lowered
        .strip_prefix("custom(")
        .and_then(|s| s.strip_suffix(')'))
    {
        return format!("custom:{}", inner);
    }
    lowered
}

pub fn display_name(name: &str) -> &str {
    if let Some(meta) = find_provider_meta(name) {
        return meta.display_name;
    }
    if let Some(custom_name) = name.strip_prefix("custom:") {
        return custom_name;
    }
    name
}

pub fn config_section(name: &str) -> Option<String> {
    if let Some(meta) = find_provider_meta(name) {
        return Some(meta.config_section.to_string());
    }
    let custom_name = name.strip_prefix("custom:").or_else(|| {
        name.strip_prefix("custom(")
            .and_then(|s| s.strip_suffix(')'))
    })?;
    Some(format!("providers.custom.{}", custom_name))
}

pub fn config_for<'a>(providers: &'a ProviderConfigs, name: &str) -> Option<&'a ProviderConfig> {
    let meta = find_provider_meta(name);
    match meta.map(|m| m.id) {
        Some("anthropic") => providers.anthropic.as_ref(),
        Some("openai") => providers.openai.as_ref(),
        Some("github") => providers.github.as_ref(),
        Some("gemini") => providers.gemini.as_ref(),
        Some("openrouter") => providers.openrouter.as_ref(),
        Some("minimax") => providers.minimax.as_ref(),
        Some("moonshot") => providers.moonshot.as_ref(),
        Some("zai") => providers.zai.as_ref(),
        Some("xiaomi") => providers.xiaomi.as_ref(),
        Some("claude-cli") => providers.claude_cli.as_ref(),
        Some("codex-cli") => providers.codex_cli.as_ref(),
        Some("command-code-cli") => providers.command_code_cli.as_ref(),
        Some("opencode-cli") => providers.opencode_cli.as_ref(),
        Some("opencode") => providers.opencode.as_ref(),
        Some("ollama") => providers.ollama.as_ref(),
        Some("opencrabs") => providers.opencrabs.as_ref(),
        Some("qwen") => providers.qwen.as_ref(),
        _ => {
            let custom_name = name.strip_prefix("custom:")?;
            providers.custom.as_ref()?.get(custom_name)
        }
    }
}

pub fn configured_providers(providers: &ProviderConfigs) -> Vec<(String, String)> {
    let mut result = Vec::new();
    for meta in KNOWN_PROVIDERS {
        let cfg = config_for(providers, meta.id);
        let is_configured = if meta.needs_api_key {
            cfg.is_some_and(|c| c.api_key.is_some())
        } else {
            true
        };
        if is_configured {
            result.push((meta.id.to_string(), meta.display_name.to_string()));
        }
    }
    if let Some(ref customs) = providers.custom {
        for (name, cfg) in customs {
            if cfg.api_key.is_some() {
                result.push((format!("custom:{}", name), format!("Custom ({})", name)));
            }
        }
    }
    result
}

pub fn all_known_providers_with_status(providers: &ProviderConfigs) -> Vec<(String, String, bool)> {
    let mut result: Vec<(String, String, bool)> = KNOWN_PROVIDERS
        .iter()
        .map(|meta| {
            let configured = if meta.needs_api_key {
                config_for(providers, meta.id).is_some_and(|c| c.api_key.is_some())
            } else {
                true
            };
            (
                meta.id.to_string(),
                meta.display_name.to_string(),
                configured,
            )
        })
        .collect();
    result.sort_by_key(|p| p.1.to_ascii_lowercase());

    if let Some(ref customs) = providers.custom {
        for (name, cfg) in customs {
            let configured = cfg.api_key.is_some();
            result.push((
                format!("custom:{}", name),
                format!("Custom ({})", name),
                configured,
            ));
        }
    }
    result
}

pub fn keys_toml_path_hint() -> String {
    let dir = crate::config::profile::base_opencrabs_dir();
    let collapsed = crate::utils::string::tilde_home(&dir.display().to_string());
    format!("{collapsed}/keys.toml")
}

pub fn cli_supported_models(name: &str) -> Option<(Vec<String>, &'static str)> {
    use crate::provider::{claude_cli, command_code_cli, opencode_cli};
    match name {
        "claude-cli" | "claude_cli" => {
            Some((claude_cli::available_models(), claude_cli::DEFAULT_MODEL))
        }
        "opencode-cli" | "opencode_cli" => Some((
            opencode_cli::SUPPORTED_MODELS
                .iter()
                .map(|s| s.to_string())
                .collect(),
            opencode_cli::DEFAULT_MODEL,
        )),
        "command-code-cli" | "command_code_cli" | "cmd-cli" => Some((
            command_code_cli::SUPPORTED_MODELS
                .iter()
                .map(|s| s.to_string())
                .collect(),
            command_code_cli::DEFAULT_MODEL,
        )),
        _ => None,
    }
}

pub fn tui_index_for_id(name: &str) -> Option<usize> {
    use crate::shim::tui::onboarding::PROVIDERS;
    let normalized = normalize_provider_name(name);
    PROVIDERS
        .iter()
        .position(|p| !p.id.is_empty() && p.id == normalized)
}

pub fn all_config_sections(providers: &ProviderConfigs) -> Vec<String> {
    let mut sections: Vec<String> = KNOWN_PROVIDERS
        .iter()
        .map(|p| p.config_section.to_string())
        .collect();
    if let Some(ref customs) = providers.custom {
        for name in customs.keys() {
            sections.push(format!("providers.custom.{}", name));
        }
    }
    sections
}
