//! `phoenix plugins` — the local plugin catalog.
//!
//! The catalog is the operator's view of what is linked, what it may do and what it was
//! granted. It is the local equivalent of the upstream plugin catalog: there is no remote
//! source, and nothing is enabled that the operator did not configure.
//!
//! The listing also shows the *external* plugins: the ones that run as their own process
//! and expose their tools over the JSON-RPC host protocol.

use anyhow::Result;
use phoenix_config::Config;
use phoenix_plugins::PluginState;

/// Run `phoenix plugins list`.
pub async fn list(json: bool) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _ephemeral) = crate::exec::open_store(&config, false)?;
    let (_tools, _host, statuses) = crate::setup::build_tooling(&config, store, false)
        .await
        .map_err(|error| anyhow::anyhow!("cannot assemble the plugin host: {error}"))?;
    let entries: Vec<_> = statuses
        .iter()
        .map(|status| {
            serde_json::json!({
                "id": status.id,
                "version": status.version,
                "state": match status.state {
                    PluginState::Active => "active",
                    PluginState::Disabled => "disabled",
                    PluginState::Failed => "failed",
                    PluginState::Stopped => "stopped",
                },
                "capabilities": status.capabilities,
                "grantedPermissions": status.granted_permissions,
            })
        })
        .collect();
    if json {
        println!("{}", serde_json::to_string_pretty(&entries)?);
        return Ok(());
    }
    if entries.is_empty() {
        println!("(no plugins are linked)");
        return Ok(());
    }
    for entry in &entries {
        println!(
            "{:<40} {:<10} {}",
            entry["id"].as_str().unwrap_or_default(),
            entry["state"].as_str().unwrap_or_default(),
            entry["capabilities"]
                .as_array()
                .map(|capabilities| {
                    capabilities
                        .iter()
                        .filter_map(|value| value.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default()
        );
    }
    // The external plugins live in their own directory and run as their own processes.
    if let Some(directory) = phoenix_plugins::default_plugin_directory() {
        if directory.is_dir() {
            let (manifests, errors) = phoenix_plugins::discover(&directory);
            if !manifests.is_empty() {
                println!("\nexternal plugins ({}):", directory.display());
                for manifest in &manifests {
                    println!(
                        "{:<40} {:<10} {}",
                        manifest.id, "process", manifest.description
                    );
                }
            }
            for error in &errors {
                eprintln!("plugin error: {error}");
            }
        }
    }
    Ok(())
}
