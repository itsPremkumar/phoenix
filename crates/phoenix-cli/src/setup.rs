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
        denied_tools: config.security.denied_tools.clone(),
        allow_shell: config.security.allow_shell,
        process_sandbox: config.security.process_sandbox,
        shell_allowlist: config.tools.shell_allowlist.clone(),
        default_timeout_ms: config.tools.default_timeout_ms,
        default_max_output_bytes: config.tools.default_max_output_bytes,
        max_auto_risk,
        rules: phoenix_execpolicy::Policy::empty(),
    })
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
    plugin_host.mount(linked_plugins, &plugin_config).await?;
    let mut tools = phoenix_tools::ToolRegistry::plugin_host(&tool_policy)?;
    for tool in plugin_host.tools() {
        tools.register_plugin_tool(tool)?;
    }
    // Agent-to-agent messaging is part of the built-in workforce surface; it is policy-gated like
    // every other tool and hidden when mutated by the deny list.
    tools.register_plugin_tool(Arc::new(phoenix_tools::WorkforceMessagingTool::new(store)))?;
    let statuses = plugin_host.statuses().to_vec();
    Ok((tools, plugin_host, statuses))
}
