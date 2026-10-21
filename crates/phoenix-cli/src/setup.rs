//! Shared runtime assembly for the server and non-interactive commands.
//!
//! Tool discovery stays closed unless the operator asked for it: filesystem tools require a
//! workspace root, writes require `security.read_only = false`, and the shell requires both
//! `security.allow_shell = true` and a bounded `[tools] shell_allowlist`.

use std::sync::Arc;

use phoenix_config::Config;
use phoenix_storage::Store;

/// Load the layered execpolicy `.rules` files that apply to this machine.
///
/// `--ignore-rules` skips the user and project layers while the operator (system) layer always
/// applies. Parse failures degrade to no file rules with a warning, matching Codex; failures to
/// read a rules file or directory are hard errors.
pub fn load_exec_policy(
    ignore_user_and_project: bool,
) -> Result<(phoenix_execpolicy::Policy, Vec<String>), String> {
    let root = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let dirs = phoenix_execpolicy::discover_rules_dirs(&root).selected(ignore_user_and_project);
    if dirs.is_empty() {
        return Ok((phoenix_execpolicy::Policy::empty(), Vec::new()));
    }
    let loaded = phoenix_execpolicy::load_policy_from_dirs(&dirs)
        .map_err(|error| format!("cannot load execpolicy rules: {error}"))?;
    for warning in &loaded.warnings {
        tracing::warn!("{warning}");
    }
    Ok((loaded.policy, loaded.warnings))
}

/// Translate validated configuration into the built-in tool policy.
pub fn tool_policy_config(config: &Config) -> Result<phoenix_tools::ToolPolicyConfig, String> {
    let max_auto_risk = match config.security.max_auto_risk.trim() {
        "" => None,
        value => Some(phoenix_core::RiskLevel::parse(value).ok_or_else(|| {
            format!("security.max_auto_risk `{value}` is not a valid risk level")
        })?),
    };
    Ok(phoenix_tools::ToolPolicyConfig {
        roots: config.security.workspace_roots.clone(),
        read_only: config.security.read_only,
        skill_write_approval: config.skills.write_approval,
        denied_tools: config.security.denied_tools.clone(),
        allow_shell: config.security.allow_shell,
        process_sandbox: config.security.process_sandbox,
        sandbox_policy: sandbox_policy(config)?,
        sandbox_env: Vec::new(),
        shell_allowlist: config.tools.shell_allowlist.clone(),
        default_timeout_ms: config.tools.default_timeout_ms,
        default_max_output_bytes: config.tools.default_max_output_bytes,
        max_auto_risk,
        rules: phoenix_execpolicy::Policy::empty(),
        mcp_servers: config.tools.mcp_servers.clone(),
        hooks: config.tools.hooks.clone(),
        web_search_enabled: config.tools.web_search,
        web_search_backend: phoenix_tools::web_search::SearchBackend::parse(
            &config.tools.web_search_backend,
        )
        .map_err(|error| format!("tools.web_search_backend: {error}"))?,
        image_generation_enabled: config.tools.image_generation,
        image_model: config.tools.image_model.clone(),
        image_model_id: config.tools.image_model.clone(),
        deep_research_enabled: config.tools.deep_research,
        research_model: config
            .tools
            .research_model
            .clone()
            .or_else(|| config.default_model.clone()),
        research_output_root: config
            .security
            .workspace_roots
            .first()
            .map(|root| root.join(".phoenix").join("outputs")),
        checkpoints_enabled: config.tools.checkpoints,
        mixture_models: config.tools.mixture_models.clone(),
        syntax_guard: config.security.syntax_guard,
        checkpoint_root: config
            .security
            .workspace_roots
            .first()
            .filter(|root| root.join(".git").exists())
            .cloned(),
        store: None,
        memory: None,
    })
}

/// Build the containment policy from `[security]` configuration.
///
/// Workspace-write roots are the configured `workspace_roots`, the current directory, the system
/// temp directory (unless `sandbox_exclude_tmpdir`) and any `sandbox_writable_roots`; every entry
/// is canonicalized so the platform ACLs, binds and profiles target real paths. The allowed-host
/// list is attached by [`sandbox_policy_with_proxy`] together with the running proxy.
pub fn sandbox_policy(config: &Config) -> Result<phoenix_sandbox::SandboxPolicy, String> {
    let mut policy = match config.security.sandbox_mode {
        phoenix_sandbox::SandboxScope::ReadOnly => phoenix_sandbox::SandboxPolicy::read_only(),
        phoenix_sandbox::SandboxScope::DangerFullAccess => {
            phoenix_sandbox::SandboxPolicy::unrestricted()
        }
        phoenix_sandbox::SandboxScope::WorkspaceWrite => {
            let mut roots: Vec<std::path::PathBuf> = Vec::new();
            roots.extend(config.security.workspace_roots.iter().cloned());
            if let Ok(cwd) = std::env::current_dir() {
                roots.push(cwd);
            }
            if !config.security.sandbox_exclude_tmpdir {
                roots.push(std::env::temp_dir());
            }
            roots.extend(config.security.sandbox_writable_roots.iter().cloned());
            let mut normalized: Vec<std::path::PathBuf> = Vec::new();
            for root in roots {
                let canonical = std::fs::canonicalize(&root).unwrap_or(root);
                if !normalized.contains(&canonical) {
                    normalized.push(canonical);
                }
            }
            if normalized.is_empty() {
                return Err(
                    "workspace-write sandboxing needs at least one writable root; configure \
                     [security] workspace_roots or sandbox_writable_roots"
                        .into(),
                );
            }
            phoenix_sandbox::SandboxPolicy::workspace_write(normalized)
        }
    };
    policy.deny_read = config
        .security
        .sandbox_deny_read
        .iter()
        .map(|path| std::fs::canonicalize(path).unwrap_or_else(|_| path.clone()))
        .collect();
    policy.network_access = config.security.sandbox_network_access;
    policy.seccomp = config.security.sandbox_seccomp;
    policy
        .validate()
        .map_err(|error| format!("sandbox policy: {error}"))?;
    Ok(policy)
}

/// A running proxy kept alive for the whole process; the handle owns the accept loop.
struct ProxyBundle {
    handle: phoenix_sandbox::proxy::ProxyHandle,
    env: Vec<(String, String)>,
}

static PROXY: tokio::sync::OnceCell<Option<ProxyBundle>> = tokio::sync::OnceCell::const_new();

/// The containment policy plus the environment sandboxed children need.
///
/// When `os_enforced` is active and an allowed-host list is configured, the local default-deny
/// proxy is started (once per process) and children are pointed at it through the proxy
/// environment.
///
/// The proxy's allow and deny lists are the union of the configured hosts and the
/// `network_rule` entries of the execpolicy, so a rule the operator wrote in
/// `rules.d` is enforced rather than merely recorded. `ignore_user_and_project` skips
/// the user and project rule layers, exactly as `--ignore-rules` does for the
/// per-command rules.
pub async fn sandbox_policy_with_proxy(
    config: &Config,
    ignore_user_and_project: bool,
) -> Result<(phoenix_sandbox::SandboxPolicy, Vec<(String, String)>), String> {
    let mut policy = sandbox_policy(config)?;
    let (allowed_hosts, denied_hosts) = network_hosts(config, ignore_user_and_project)?;
    let enforce = config.security.process_sandbox == phoenix_core::ProcessSandboxMode::OsEnforced;
    if !enforce || !policy.is_contained() || allowed_hosts.is_empty() {
        return Ok((policy, Vec::new()));
    }
    let bundle = PROXY
        .get_or_try_init(|| async {
            let proxy_config = phoenix_sandbox::proxy::ProxyConfig {
                enabled: true,
                allowed_hosts: allowed_hosts.clone(),
                denied_hosts: denied_hosts.clone(),
                allow_local_binding: config.security.sandbox_allow_local_binding,
            };
            let handle = phoenix_sandbox::proxy::start_proxy(proxy_config)
                .await
                .map_err(|error| format!("cannot start the sandbox network proxy: {error}"))?;
            let env = phoenix_sandbox::proxy::env::proxy_env(
                &handle.http_url,
                None,
                config.security.sandbox_allow_local_binding,
            );
            Ok::<Option<ProxyBundle>, String>(Some(ProxyBundle { handle, env }))
        })
        .await?;
    if let Some(bundle) = bundle {
        policy.allowed_hosts = allowed_hosts.clone();
        policy.proxy = Some(phoenix_sandbox::ProxySettings {
            http_url: bundle.handle.http_url.clone(),
            socks_url: None,
            allow_local_binding: config.security.sandbox_allow_local_binding,
        });
        policy
            .validate()
            .map_err(|error| format!("sandbox policy: {error}"))?;
        return Ok((policy, bundle.env.clone()));
    }
    Ok((policy, Vec::new()))
}

<<<<<<< HEAD
/// Load the enabled declarative packages from the plugin registry.
=======
/// The allow and deny lists the network proxy enforces.
///
/// The configured hosts and the execpolicy's `network_rule` entries are merged. A
/// `forbidden` network rule always wins over an allowance, so an operator who wrote
/// one can be certain it is not overridden by a broader allow.
fn network_hosts(
    config: &Config,
    ignore_user_and_project: bool,
) -> Result<(Vec<String>, Vec<String>), String> {
    // The operator layer always applies; the user and project layers do too, because a
    // network rule is a rule about the network rather than about one command.
    let root = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let dirs = phoenix_execpolicy::discover_rules_dirs(&root).selected(ignore_user_and_project);
    if dirs.is_empty() {
        return Ok((
            config.security.sandbox_allowed_hosts.clone(),
            Vec::new(),
        ));
    }
    let loaded = phoenix_execpolicy::load_policy_from_dirs(&dirs)
        .map_err(|error| format!("cannot load execpolicy rules: {error}"))?;
    for warning in &loaded.warnings {
        tracing::warn!("{warning}");
    }
    Ok(merge_network_hosts(
        &config.security.sandbox_allowed_hosts,
        &loaded.policy,
    ))
}

/// Merge the configured hosts with the execpolicy's compiled network domains.
///
/// The merge is the whole point of the feature: a `network_rule` the operator wrote
/// has to reach the proxy, and a denial has to beat an allowance.
pub(crate) fn merge_network_hosts(
    configured_allowed: &[String],
    policy: &phoenix_execpolicy::Policy,
) -> (Vec<String>, Vec<String>) {
    let (rule_allowed, rule_denied) = policy.compiled_network_domains();
    let mut allowed: Vec<String> = configured_allowed.to_vec();
    for host in rule_allowed {
        if !allowed.contains(&host) {
            allowed.push(host);
        }
    }
    let denied = rule_denied;
    // A host that is denied is removed from the allowlist, so the two lists cannot
    // contradict each other.
    allowed.retain(|host| !denied.contains(host));
    (allowed, denied)
}

/// Build the guardian's approval reviewer when the operator enabled it.
>>>>>>> 0646cbebf0925613c153ab5f3d6c7aae57982d00
///
/// A package that the operator enabled is returned with the activation it was given: the
/// grants recorded when it was enabled, and nothing more.
fn load_registry_packages() -> Vec<(
    String,
    phoenix_plugins::PackageManifest,
    phoenix_plugins::PluginActivation,
)> {
    let registry = phoenix_plugins::Registry::new(crate::plugins::registry_root());
    let Ok(packages) = registry.packages() else {
        return Vec::new();
    };
    let mut loaded = Vec::new();
    for package in packages {
        if !package.enabled {
            continue;
        }
        // A package whose permissions are not all granted is refused rather than mounted.
        // Mounting it would fail the whole host, and one broken package must not keep Phoenix
        // from starting.
        let granted: std::collections::BTreeSet<&String> =
            package.granted_permissions.iter().collect();
        let missing: Vec<&String> = package
            .manifest
            .requested_permissions
            .iter()
            .filter(|permission| !granted.contains(permission))
            .collect();
        if !missing.is_empty() {
            tracing::warn!(
                plugin = %package.manifest.id,
                "the plugin package is missing a grant and was not mounted"
            );
            continue;
        }
        let mut activation = phoenix_plugins::PluginActivation::default();
        activation.enabled = true;
        activation.grants = package.granted_permissions.iter().cloned().collect();
        loaded.push((package.manifest.id.clone(), package.manifest, activation));
    }
    loaded
}

/// Build the guardian's approval reviewer when the operator enabled it.///
/// The reviewer decides approval requests before they reach an operator, exactly like the
/// upstream guardian: an approved call runs, a rejected call is denied, and a reviewer that
/// cannot answer denies. The decision is fail-closed.
pub fn guardian_approval_reviewer(
    config: &Config,
    models: &phoenix_models::ModelRouter,
) -> Option<std::sync::Arc<dyn phoenix_agent::ApprovalReviewer>> {
    if !config.orchestrator.guardian {
        return None;
    }
    let models = models.clone();
    let reviewer = std::sync::Arc::new(phoenix_orchestrator::guardian::ModelReviewer::new(
        move |prompt: String| {
            let models = models.clone();
            async move {
                let model = models.default_model().ok_or_else(|| {
                    phoenix_core::PhoenixError::Config(
                        "the guardian reviewer needs a default model".into(),
                    )
                })?;
                let request = phoenix_models::ChatRequest::new(
                    model,
                    vec![phoenix_core::Message::user(prompt)],
                );
                let response = models.complete(&request).await?;
                Ok(response.content)
            }
        },
    ));
    let reviewer = std::sync::Arc::new(phoenix_orchestrator::guardian::AgentApprovalReviewer::new(
        reviewer,
    ));
    Some(reviewer)
}

/// Assemble the linked plugin host and the bounded tool registry for one process.
///
/// The execpolicy `.rules` layers are loaded here and travel to every registry built from the
/// same policy, so `shell_exec` decisions honor them in the server and in `exec`.
pub async fn build_tooling(
    config: &Config,
    store: Store,
    ignore_rules: bool,
) -> Result<
    (
        phoenix_tools::ToolRegistry,
        phoenix_plugins::PluginHost,
        Vec<phoenix_plugins::PluginStatus>,
    ),
    Box<dyn std::error::Error + Send + Sync>,
> {
    let (rules, _rule_warnings) = load_exec_policy(ignore_rules)?;
    let mut tool_policy = tool_policy_config(config)?;
    tool_policy.rules = rules;
    let (sandbox_policy, sandbox_env) = sandbox_policy_with_proxy(config, ignore_rules).await?;
    tool_policy.sandbox_policy = sandbox_policy;
    tool_policy.sandbox_env = sandbox_env;
    // Durable memory backs the `memory_read`/`memory_write` tools. The embedder the
    // configuration names makes the semantic half of hybrid retrieval work; the local
    // embedder is the fallback when no provider is configured.
    let memory = phoenix_memory::MemoryService::new(std::sync::Arc::new(store.clone()))
        .with_retention_days(config.memory.retention_days)
        .with_decay_enabled(config.memory.decay_enabled)
        .with_embedder(phoenix_memory::embedder_for(config));
    tool_policy.memory = Some(std::sync::Arc::new(memory));
    // The store records the artifact lineage of every write a tool makes.
    tool_policy.store = Some(std::sync::Arc::new(store.clone()));
    let filesystem_plugin_id = phoenix_tools::FilesystemPlugin::ID;
    let mut plugin_config = config.plugins.clone();
    let mut linked_plugins: Vec<Arc<dyn phoenix_plugins::PhoenixPlugin>> = Vec::new();
    if !config.security.workspace_roots.is_empty()
        || plugin_config.contains_key(filesystem_plugin_id)
    {
        linked_plugins.push(Arc::new(phoenix_tools::FilesystemPlugin::with_policy(
            &tool_policy,
        )?));
        // Workspace roots have historically enabled read-only filesystem tools. Preserve that
        // local behavior while keeping the grant narrowly scoped to registering linked tools.
        plugin_config
            .entry(filesystem_plugin_id.into())
            .or_insert_with(|| {
                let mut activation = phoenix_plugins::PluginActivation::default();
                activation.grants.insert("tools.register".into());
                activation
            });
    }
    let mut plugin_host = phoenix_plugins::PluginHost::new();
    // Declarative packages from the registry mount next to the linked plugins. A package that
    // is disabled, or whose permissions were not granted, is never mounted.
    for (id, manifest, activation) in load_registry_packages() {
        if linked_plugins
            .iter()
            .any(|plugin| plugin.manifest().id == id)
        {
            // A linked plugin and a registry package may not claim the same id.
            tracing::warn!(plugin = %id, "a linked plugin shadows the registry package");
            continue;
        }
        plugin_config.insert(id.clone(), activation);
        linked_plugins.push(std::sync::Arc::new(
            phoenix_plugins::DeclarativePlugin::new(manifest),
        ));
    }
    plugin_host.mount(linked_plugins, &plugin_config).await?;
    let mut tools = phoenix_tools::ToolRegistry::plugin_host(&tool_policy)?;
    // The image generation and deep research tools need the model router to reach a provider.
    if tool_policy.image_generation_enabled || tool_policy.deep_research_enabled {
        let usage_sink = std::sync::Arc::new(crate::usage::StoreUsageSink::new(store.clone()));
        let models = phoenix_models::build_router(config, Some(usage_sink), None)
            .map_err(|error| format!("cannot build the model router: {error}"))?;
        tools = tools.with_models(std::sync::Arc::new(models));
    }
    for tool in plugin_host.tools() {
        tools.register_plugin_tool(tool)?;
    }
    // Agent-to-agent messaging is part of the built-in workforce surface; it is policy-gated like
    // every other tool and hidden when mutated by the deny list.
    tools.register_plugin_tool(Arc::new(phoenix_tools::WorkforceMessagingTool::new(
        store.clone(),
    )))?;
    // The agent-owned skill library is a linked extension: it owns its own directories and is
    // therefore not delegated through the filesystem plugin.
    tools.register_plugin_tool(Arc::new(phoenix_tools::SkillManageTool::new(
        &config.security.workspace_roots,
    )))?;
    tools.register_plugin_tool(Arc::new(phoenix_tools::WorkforceInboxTool::reader(
        store.clone(),
    )))?;
    tools.register_plugin_tool(Arc::new(phoenix_tools::WorkforceInboxTool::acknowledger(
        store.clone(),
    )))?;
    // The agent's own view of the scheduler: it may manage automations, never anything wider.
    tools.register_plugin_tool(Arc::new(phoenix_tools::automations::AutomationManageTool::new(
        store.clone(),
    )))?;
    // MCP servers are optional: a server that cannot start is reported, never fatal.
    let mcp_warnings = tools.register_mcp_tools().await;
    for warning in mcp_warnings {
        eprintln!("warning: {warning}");
    }
    let statuses = plugin_host.statuses().to_vec();
    Ok((tools, plugin_host, statuses))
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_execpolicy::{Decision, NetworkRuleProtocol};

    #[test]
    fn a_network_rule_allowance_reaches_the_proxy_allowlist() {
        let mut policy = phoenix_execpolicy::Policy::empty();
        policy
            .add_network_rule(
                "allowed.example",
                NetworkRuleProtocol::Https,
                Decision::Allow,
                None,
            )
            .unwrap();
        let (allowed, denied) = merge_network_hosts(&["configured.example".to_string()], &policy);
        assert!(allowed.contains(&"configured.example".to_string()));
        assert!(allowed.contains(&"allowed.example".to_string()));
        assert!(denied.is_empty());
    }

    #[test]
    fn a_network_rule_denial_reaches_the_proxy_denylist_and_beats_the_allowlist() {
        let mut policy = phoenix_execpolicy::Policy::empty();
        policy
            .add_network_rule(
                "blocked.example",
                NetworkRuleProtocol::Https,
                Decision::Forbidden,
                None,
            )
            .unwrap();
        // The host is also on the configured allowlist: the denial must win.
        let (allowed, denied) = merge_network_hosts(&["blocked.example".to_string()], &policy);
        assert!(!allowed.contains(&"blocked.example".to_string()));
        assert_eq!(denied, vec!["blocked.example".to_string()]);
    }
}
