use std::collections::BTreeMap;
use std::sync::OnceLock;

use anyhow::{bail, Context, Result};
use phoenix_config::ports;
use phoenix_config::{Config, ModelConfig, ProviderConfig};
use phoenix_core::{Message, ProviderKind};

use crate::cli::OnboardArgs;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct KnownProvider {
    id: &'static str,
    env: &'static str,
    kind: ProviderKind,
    base_url: &'static str,
    default_model: &'static str,
}

const KNOWN_PROVIDERS: &[KnownProvider] = &[
    KnownProvider {
        id: "openai",
        env: "OPENAI_API_KEY",
        kind: ProviderKind::OpenAiCompatible,
        base_url: "https://api.openai.com",
        default_model: "gpt-4o-mini",
    },
    KnownProvider {
        id: "anthropic",
        env: "ANTHROPIC_API_KEY",
        kind: ProviderKind::Anthropic,
        base_url: "https://api.anthropic.com",
        default_model: "claude-sonnet-4-5",
    },
    KnownProvider {
        id: "openrouter",
        env: "OPENROUTER_API_KEY",
        kind: ProviderKind::OpenAiCompatible,
        base_url: "https://openrouter.ai/api",
        default_model: "openai/gpt-4o-mini",
    },
    KnownProvider {
        id: "google",
        env: "GEMINI_API_KEY",
        kind: ProviderKind::Gemini,
        base_url: "https://generativelanguage.googleapis.com",
        default_model: "gemini-2.0-flash",
    },
    KnownProvider {
        id: "deepseek",
        env: "DEEPSEEK_API_KEY",
        kind: ProviderKind::OpenAiCompatible,
        base_url: "https://api.deepseek.com",
        default_model: "deepseek-chat",
    },
    KnownProvider {
        id: "xai",
        env: "XAI_API_KEY",
        kind: ProviderKind::OpenAiCompatible,
        base_url: "https://api.x.ai",
        default_model: "grok-4",
    },
    KnownProvider {
        id: "groq",
        env: "GROQ_API_KEY",
        kind: ProviderKind::OpenAiCompatible,
        base_url: "https://api.groq.com/openai",
        default_model: "llama-3.3-70b-versatile",
    },
    KnownProvider {
        id: "mistral",
        env: "MISTRAL_API_KEY",
        kind: ProviderKind::OpenAiCompatible,
        base_url: "https://api.mistral.ai",
        default_model: "mistral-large-latest",
    },
];

/// The subset of `config/providers.toml` the onboard wizard can consume. Only
/// fields that have a literal counterpart in [`KnownProvider`] are kept; the
/// authority never stores a value, only an env NAME and wire metadata.
#[derive(Debug, Clone, Default)]
struct AuthorityProvider {
    env: Option<String>,
    base_url: Option<String>,
    kind: Option<ProviderKind>,
}

#[derive(Debug, Default)]
struct ProviderAuthority {
    by_id: BTreeMap<String, AuthorityProvider>,
}

/// Reads the editable authority at runtime (discovery follows
/// `phoenix_config::model_config::locator`, including the `PHOENIX_PROVIDERS_CONFIG_FILE`
/// override), never at compile time. Parsing as `toml::Value` is deliberately
/// tolerant of authority keys the typed model-config schema has not modelled
/// yet (`extra_env`, `[shared_env]`).
fn provider_authority() -> &'static ProviderAuthority {
    static AUTHORITY: OnceLock<ProviderAuthority> = OnceLock::new();
    AUTHORITY.get_or_init(|| {
        let mut authority = ProviderAuthority::default();
        let Ok(sources) = phoenix_config::model_config::locator::discover() else {
            return authority;
        };
        let Ok(text) = std::fs::read_to_string(&sources.providers) else {
            return authority;
        };
        let Ok(document) = toml::from_str::<toml::Value>(&text) else {
            return authority;
        };
        let Some(providers) = document.get("providers").and_then(toml::Value::as_array) else {
            return authority;
        };
        for provider in providers {
            let Some(id) = provider.get("id").and_then(toml::Value::as_str) else {
                continue;
            };
            let entry = AuthorityProvider {
                env: provider
                    .get("api_key_env")
                    .and_then(toml::Value::as_str)
                    .filter(|name| !name.is_empty())
                    .map(str::to_string),
                base_url: provider
                    .get("base_url")
                    .and_then(toml::Value::as_str)
                    .filter(|url| !url.is_empty())
                    .map(str::to_string),
                kind: provider
                    .get("wire_protocol")
                    .and_then(toml::Value::as_str)
                    .map(onboard_kind),
            };
            authority.by_id.insert(id.to_string(), entry.clone());
            let aliases = provider
                .get("aliases")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(toml::Value::as_str);
            for alias in aliases {
                authority.by_id.insert(alias.to_string(), entry.clone());
            }
        }
        authority
    })
}

fn onboard_kind(protocol: &str) -> ProviderKind {
    match protocol {
        value if value.starts_with("anthropic") => ProviderKind::Anthropic,
        "gemini" => ProviderKind::Gemini,
        "ollama" => ProviderKind::Ollama,
        _ => ProviderKind::OpenAiCompatible,
    }
}

/// `KnownProvider` keeps its `&'static str` shape. Runtime strings are leaked
/// once when the authority is first read and cached by [`provider_authority`],
/// so the wizard can keep returning borrowed values without changing its API.
fn onboard_static(value: &str) -> &'static str {
    Box::leak(value.to_owned().into_boxed_str())
}

/// The eight wizard candidates, with `env`, `base_url` and `kind` overlaid from
/// the runtime authority when it has a record. Ids and `default_model` values
/// stay exactly as in [`KNOWN_PROVIDERS`]: the authority has no per-provider
/// default-model field and the wizard's verification flow is unchanged.
fn known_providers() -> Vec<KnownProvider> {
    let authority = provider_authority();
    KNOWN_PROVIDERS
        .iter()
        .map(|base| {
            let Some(overlay) = authority.by_id.get(base.id) else {
                return *base;
            };
            let mut resolved = *base;
            if let Some(env) = overlay.env.as_deref() {
                resolved.env = onboard_static(env);
            }
            if let Some(url) = overlay.base_url.as_deref() {
                resolved.base_url = onboard_static(url);
            }
            if let Some(kind) = overlay.kind {
                resolved.kind = kind;
            }
            resolved
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LocalServer {
    id: &'static str,
    kind: ProviderKind,
    base_url: String,
    models_path: &'static str,
}

fn local_servers() -> Vec<LocalServer> {
    vec![
        LocalServer {
            id: "ollama",
            kind: ProviderKind::Ollama,
            base_url: ports::ollama_base_url(),
            models_path: "/api/tags",
        },
        LocalServer {
            id: "lmstudio",
            kind: ProviderKind::OpenAiCompatible,
            base_url: ports::lm_studio_base_url(),
            models_path: "/models",
        },
    ]
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Candidate {
    provider_id: String,
    kind: ProviderKind,
    base_url: String,
    api_key_ref: Option<String>,
    model: String,
    source: String,
}

pub async fn run(args: OnboardArgs) -> Result<()> {
    let output = &args.output;
    if output.exists() && !args.force && !args.dry_run {
        bail!(
            "`{}` already exists; pass --force to replace it",
            output.display()
        );
    }

    println!("Looking for AI access on this machine...\n");
    let mut candidates = detect_from_environment(|name| std::env::var(name).ok());
    let local = detect_local_servers().await;
    candidates.extend(local);

    if candidates.is_empty() {
        bail!(
            "no AI access was found.\n\
             Set one of the provider environment variables (for example OPENAI_API_KEY or \
             ANTHROPIC_API_KEY) or start a local Ollama or LM Studio server, then run \
             `phoenix onboard` again."
        );
    }

    println!("Found {} option(s):", candidates.len());
    for (index, candidate) in candidates.iter().enumerate() {
        println!(
            "  {}. {} — {} (model {})",
            index + 1,
            candidate.provider_id,
            candidate.source,
            candidate.model
        );
    }

    let interactive = args.wizard && std::io::IsTerminal::is_terminal(&std::io::stdin());
    let mut chosen: Option<Candidate> = None;
    if interactive {
        println!();
        let choice = ask_choice(
            "Which provider should Phoenix use?",
            &candidates
                .iter()
                .map(|candidate| {
                    format!(
                        "{} — {} (model {})",
                        candidate.provider_id, candidate.source, candidate.model
                    )
                })
                .collect::<Vec<_>>(),
        )?;
        let candidate = candidates[choice].clone();
        println!("  Chosen: {}", candidate.provider_id);
        chosen = Some(candidate);
    }

    while chosen.is_none() {
        for candidate in &candidates {
            println!(
                "\nTrying {} ({} model)...",
                candidate.provider_id, candidate.model
            );
            if args.no_verify {
                println!("  verification skipped (--no-verify)");
                chosen = Some(candidate.clone());
                break;
            }
            match verify(candidate).await {
                Ok(()) => {
                    println!("  verified");
                    chosen = Some(candidate.clone());
                    break;
                }
                Err(error) => {
                    println!("  failed: {error}");
                }
            }
        }
    }

    let Some(chosen) = chosen else {
        bail!("none of the detected options answered a live completion; nothing was written");
    };

    let mut workspace = ".".to_string();
    let mut consent: Vec<String> = Vec::new();
    if interactive {
        if let Some(answer) = ask_line("Which directory should Phoenix work in? [.]:")? {
            let answer = answer.trim();
            if !answer.is_empty() {
                workspace = answer.to_string();
            }
        }
        let packages = match crate::plugins::open_registry().await {
            Ok(registry) => detect_plugin_packages(&registry),
            Err(error) => {
                println!("\nInstalled plugin packages were not listed: {error}");
                Vec::new()
            }
        };
        if !packages.is_empty() {
            println!("\nInstalled plugin packages:");
            for package in &packages {
                println!("  {} — {}", package.id, package.description);
            }
            for package in &packages {
                let question = format!("Enable the plugin package {}? [y/N]", package.id);
                if let Some(answer) = ask_line(&question)? {
                    if answer.trim().eq_ignore_ascii_case("y")
                        || answer.trim().eq_ignore_ascii_case("yes")
                    {
                        consent.push(package.id.clone());
                    }
                }
            }
        }
    }

    let document = render_toml_with(&chosen, &workspace, ports::host(), ports::phoenix_port());
    if args.dry_run {
        println!("\n--dry-run: nothing was written. The configuration would be:\n");
        println!("{document}");
        return Ok(());
    }

    std::fs::write(output, &document)
        .with_context(|| format!("cannot write `{}`", output.display()))?;
    println!(
        "\nWrote `{}` for provider `{}` and model `{}`.",
        output.display(),
        chosen.provider_id,
        chosen.model
    );
    if !consent.is_empty() {
        // Opened after the configuration was written so the enablement goes to
        // the same store the server will read on its next start.
        match crate::plugins::open_registry().await {
            Ok(registry) => {
                for id in &consent {
                    match registry.set_enabled(id, true) {
                        Ok(package) => println!(
                            "  enabled the plugin package {} (granted: {})",
                            id,
                            if package.granted_permissions.is_empty() {
                                "none".to_string()
                            } else {
                                package.granted_permissions.join(", ")
                            }
                        ),
                        Err(error) => {
                            println!("  could not enable the plugin package {id}: {error}")
                        }
                    }
                }
            }
            Err(error) => println!("  could not enable plugin packages: {error}"),
        }
    }
    println!("Next: `phoenix doctor` to check the installation, then `phoenix` to start it.");
    Ok(())
}

struct DetectedPackage {
    id: String,
    description: String,
}

fn detect_plugin_packages(registry: &phoenix_plugins::Registry) -> Vec<DetectedPackage> {
    let Ok(packages) = registry.packages() else {
        return Vec::new();
    };
    packages
        .into_iter()
        .map(|package| DetectedPackage {
            id: package.manifest.id,
            description: package.manifest.description,
        })
        .collect()
}

fn ask_choice(question: &str, options: &[String]) -> Result<usize> {
    loop {
        for (index, option) in options.iter().enumerate() {
            println!("  {}. {option}", index + 1);
        }
        let Some(answer) = ask_line(&format!("{question} [1-{}]:", options.len()))? else {
            bail!("the wizard needs an answer");
        };
        let answer = answer.trim();
        if let Ok(index) = answer.parse::<usize>() {
            if index >= 1 && index <= options.len() {
                return Ok(index - 1);
            }
        }
        println!("  pick a number between 1 and {}", options.len());
    }
}

fn ask_line(question: &str) -> Result<Option<String>> {
    use std::io::Write;
    print!("{question} ");
    std::io::stdout()
        .flush()
        .context("cannot write to the terminal")?;
    let mut buffer = String::new();
    let read = std::io::stdin()
        .read_line(&mut buffer)
        .context("cannot read from the terminal")?;
    if read == 0 {
        return Ok(None);
    }
    Ok(Some(buffer))
}

fn detect_from_environment(get_env: impl Fn(&str) -> Option<String>) -> Vec<Candidate> {
    let mut candidates = Vec::new();
    for provider in known_providers() {
        let Some(value) = get_env(provider.env) else {
            continue;
        };
        if value.trim().is_empty() {
            continue;
        }
        candidates.push(Candidate {
            provider_id: provider.id.to_string(),
            kind: provider.kind,
            base_url: provider.base_url.to_string(),
            api_key_ref: Some(format!("env:{}", provider.env)),
            model: provider.default_model.to_string(),
            source: format!("{} is set", provider.env),
        });
    }
    candidates
}

async fn detect_local_servers() -> Vec<Candidate> {
    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(2))
        .build()
    {
        Ok(client) => client,
        Err(_) => return Vec::new(),
    };
    let mut candidates = Vec::new();
    for server in local_servers() {
        let url = format!("{}{}", server.base_url, server.models_path);
        let Ok(response) = client.get(&url).send().await else {
            continue;
        };
        if !response.status().is_success() {
            continue;
        }
        let Ok(body) = response.json::<serde_json::Value>().await else {
            continue;
        };
        let Some(model) = first_model_name(&body, server.kind) else {
            continue;
        };
        candidates.push(Candidate {
            provider_id: server.id.to_string(),
            kind: server.kind,
            base_url: server.base_url.to_string(),
            api_key_ref: None,
            model,
            source: format!("a local {} server is running", server.id),
        });
    }
    candidates
}

fn first_model_name(body: &serde_json::Value, kind: ProviderKind) -> Option<String> {
    let names: Vec<&str> = match kind {
        ProviderKind::Ollama => body
            .get("models")?
            .as_array()?
            .iter()
            .filter_map(|entry| entry.get("name").and_then(serde_json::Value::as_str))
            .collect(),
        _ => body
            .get("data")?
            .as_array()?
            .iter()
            .filter_map(|entry| entry.get("id").and_then(serde_json::Value::as_str))
            .collect(),
    };
    names
        .into_iter()
        .map(str::trim)
        .find(|name| !name.is_empty())
        .map(|name| name.to_string())
}

async fn verify(candidate: &Candidate) -> Result<()> {
    let config = build_config(candidate)?;
    let router = phoenix_models::build_router(&config, None, None)
        .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    let model_id = config
        .default_model
        .clone()
        .ok_or_else(|| anyhow::anyhow!("onboard config is missing default_model"))?;
    let mut request = phoenix_models::ChatRequest::new(
        model_id,
        vec![Message::user("Reply with the single word: ready")],
    );
    request.max_tokens = Some(16);
    let response = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        router.complete(&request),
    )
    .await
    .map_err(|_| anyhow::anyhow!("the request timed out"))?
    .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    if response.content.trim().is_empty() {
        bail!("the model answered with an empty message");
    }
    Ok(())
}

fn build_config(candidate: &Candidate) -> Result<Config> {
    let mut provider = ProviderConfig {
        id: candidate.provider_id.clone(),
        enabled: true,
        kind: candidate.kind,
        base_url: candidate.base_url.clone(),
        ..Default::default()
    };
    if let Some(reference) = candidate.api_key_ref.as_deref() {
        provider.api_key = phoenix_security::Secret::resolve(reference)
            .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    }
    let model = ModelConfig {
        id: "default-chat".into(),
        provider: candidate.provider_id.clone(),
        model: candidate.model.clone(),
        display_name: "Default chat model".into(),
        aliases: vec!["default".into()],
        context_window: Some(128_000),
        max_output_tokens: Some(4_096),
        tags: vec!["chat".into()],
        ..Default::default()
    };
    Ok(Config {
        default_model: Some("default-chat".into()),
        providers: vec![provider],
        models: vec![model],
        ..Default::default()
    })
}

#[cfg(test)]
fn render_toml(candidate: &Candidate) -> String {
    render_toml_with(candidate, ".", ports::host(), ports::phoenix_port())
}

fn render_toml_with(candidate: &Candidate, workspace: &str, host: &str, port: u16) -> String {
    let kind = match candidate.kind {
        ProviderKind::OpenAiCompatible => "open_ai_compatible",
        ProviderKind::Anthropic => "anthropic",
        ProviderKind::Gemini => "gemini",
        ProviderKind::Ollama => "ollama",
    };
    let api_key = match candidate.api_key_ref.as_deref() {
        Some(reference) => format!("api_key = \"{reference}\"\n"),
        None => String::new(),
    };
    format!(
        "# Phoenix configuration written by `phoenix onboard`.\n\
         #\n\
         # One provider and one model were detected and verified on this machine. The\n\
         # listener stays on loopback and the workspace starts read-only; widen both\n\
         # deliberately.\n\
         \n\
         default_model = \"default-chat\"\n\
         \n\
         [server]\n\
         bind = \"{host}\"\n\
         port = {port}\n\
         \n\
         [security]\n\
         workspace_roots = [\"{workspace}\"]\n\
         read_only = true\n\
         allow_shell = false\n\
         process_sandbox = \"disabled\"\n\
         \n\
         [[providers]]\n\
         id = \"{provider_id}\"\n\
         enabled = true\n\
         kind = \"{kind}\"\n\
         base_url = \"{base_url}\"\n\
         {api_key}\n\
         [[models]]\n\
         id = \"default-chat\"\n\
         provider = \"{provider_id}\"\n\
         model = \"{model}\"\n\
         display_name = \"Default chat model\"\n\
         aliases = [\"default\"]\n\
         context_window = 128000\n\
         max_output_tokens = 4096\n\
         tags = [\"chat\"]\n",
        provider_id = candidate.provider_id,
        kind = kind,
        base_url = candidate.base_url,
        api_key = api_key,
        model = candidate.model,
        workspace = workspace,
        host = host,
        port = port,
    )
}

pub fn known_credential_sources() -> Vec<(&'static str, &'static str)> {
    let mut sources: Vec<(&'static str, &'static str)> = known_providers()
        .iter()
        .map(|provider| (provider.env, provider.id))
        .collect();
    sources.sort_unstable();
    sources
}

pub fn detected_credential_sources() -> Vec<(&'static str, &'static str)> {
    known_credential_sources()
        .into_iter()
        .filter(|(env, _)| {
            std::env::var(env)
                .map(|value| !value.trim().is_empty())
                .unwrap_or(false)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_credential_in_the_environment_becomes_a_candidate() {
        let candidates = detect_from_environment(|name| {
            if name == "OPENAI_API_KEY" {
                Some("sk-test".into())
            } else {
                None
            }
        });
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].provider_id, "openai");
        assert_eq!(
            candidates[0].api_key_ref.as_deref(),
            Some("env:OPENAI_API_KEY")
        );
        assert_eq!(candidates[0].model, "gpt-4o-mini");
    }

    #[test]
    fn an_empty_credential_is_not_a_candidate() {
        let candidates = detect_from_environment(|name| {
            if name == "OPENAI_API_KEY" {
                Some("   ".into())
            } else {
                None
            }
        });
        assert!(candidates.is_empty());
    }

    #[test]
    fn every_known_provider_is_detected() {
        let candidates = detect_from_environment(|_| Some("value".into()));
        assert_eq!(candidates.len(), KNOWN_PROVIDERS.len());
    }

    #[test]
    fn the_written_configuration_never_contains_a_credential() {
        let candidate = Candidate {
            provider_id: "openai".into(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: "https://api.openai.com".into(),
            api_key_ref: Some("env:OPENAI_API_KEY".into()),
            model: "gpt-4o-mini".into(),
            source: "test".into(),
        };
        let document = render_toml(&candidate);
        assert!(document.contains("api_key = \"env:OPENAI_API_KEY\""));
        assert!(!document.contains("sk-"));
        assert!(document.contains(&format!("bind = \"{}\"", ports::host())));
        assert!(document.contains(&format!("port = {}", ports::phoenix_port())));
        assert!(document.contains("read_only = true"));
        assert!(document.contains("allow_shell = false"));
        assert!(!document.contains("phoenix.db"));
        assert!(!document.contains("[database]"));
    }

    #[test]
    fn a_keyless_local_provider_writes_no_api_key_line() {
        let candidate = Candidate {
            provider_id: "ollama".into(),
            kind: ProviderKind::Ollama,
            base_url: ports::ollama_base_url(),
            api_key_ref: None,
            model: "llama3.2:latest".into(),
            source: "test".into(),
        };
        let document = render_toml(&candidate);
        assert!(!document.contains("api_key"));
        assert!(document.contains("kind = \"ollama\""));
    }

    #[test]
    fn an_ollama_listing_yields_its_first_model() {
        let body = serde_json::json!({"models": [{"name": "llama3.2:latest"}, {"name": "qwen"}]});
        assert_eq!(
            first_model_name(&body, ProviderKind::Ollama),
            Some("llama3.2:latest".into())
        );
    }

    #[test]
    fn an_openai_compatible_listing_yields_its_first_model() {
        let body = serde_json::json!({"data": [{"id": "local-model"}]});
        assert_eq!(
            first_model_name(&body, ProviderKind::OpenAiCompatible),
            Some("local-model".into())
        );
    }

    #[test]
    fn an_empty_listing_yields_no_model() {
        let body = serde_json::json!({"data": []});
        assert_eq!(
            first_model_name(&body, ProviderKind::OpenAiCompatible),
            None
        );
    }

    #[test]
    fn the_verification_configuration_resolves_the_credential() {
        std::env::set_var("PHOENIX_ONBOARD_TEST_KEY", "sk-resolved");
        let candidate = Candidate {
            provider_id: "openai".into(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: "https://api.openai.com".into(),
            api_key_ref: Some("env:PHOENIX_ONBOARD_TEST_KEY".into()),
            model: "gpt-4o-mini".into(),
            source: "test".into(),
        };
        let config = build_config(&candidate).unwrap();
        assert_eq!(
            config.providers[0].api_key.expose(),
            "sk-resolved".to_string()
        );
        assert_eq!(config.default_model.as_deref(), Some("default-chat"));
        assert_eq!(config.models[0].provider, "openai");
    }

    #[test]
    fn a_keyless_local_provider_builds_without_a_credential() {
        let candidate = Candidate {
            provider_id: "ollama".into(),
            kind: ProviderKind::Ollama,
            base_url: ports::ollama_base_url(),
            api_key_ref: None,
            model: "llama3.2:latest".into(),
            source: "test".into(),
        };
        let config = build_config(&candidate).unwrap();
        assert!(config.providers[0].api_key.is_empty());
    }
}
