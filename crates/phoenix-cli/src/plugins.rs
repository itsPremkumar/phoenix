//! `phoenix plugins` — the local plugin catalog and the package registry.
//!
//! Two surfaces live behind one command:
//!
//! * `list` reports what is *linked* into the running binary: the plugins the host mounted,
//!   the permissions they were granted and their state.
//! * `packages`, `search`, `install`, `enable`, `disable` and `remove` manage the *registry*:
//!   the declarative packages the operator installed. A package is validated against the same
//!   rules as a linked plugin, and it starts disabled.
//! The catalog is the operator's view of what is linked, what it may do and what it was
//! granted. It is the local equivalent of the upstream plugin catalog: there is no remote
//! source, and nothing is enabled that the operator did not configure.
//!
//! The listing also shows the *external* plugins: the ones that run as their own process
//! and expose their tools over the JSON-RPC host protocol.

use anyhow::Result;
use phoenix_config::Config;
use phoenix_plugins::{PluginState, Registry};

use crate::cli::{PluginsArgs, PluginsSubcommand};

/// The registry root.
///
/// The registry lives beside the Phoenix home so it survives a workspace change, and falls
/// back to the working directory when no home is configured.
pub fn registry_root() -> std::path::PathBuf {
    if let Ok(home) = std::env::var("PHOENIX_HOME") {
        return std::path::PathBuf::from(home).join("plugins");
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        return std::path::PathBuf::from(appdata)
            .join("phoenix")
            .join("plugins");
    }
    if let Ok(home) = std::env::var("HOME") {
        return std::path::PathBuf::from(home)
            .join(".config")
            .join("phoenix")
            .join("plugins");
    }
    std::path::PathBuf::from(".phoenix").join("plugins")
}

/// Run `phoenix plugins`.
pub async fn run(args: PluginsArgs) -> Result<()> {
    let command = args
        .command
        .unwrap_or(PluginsSubcommand::List(crate::cli::PluginsListArgs {
            json: false,
        }));
    match command {
        PluginsSubcommand::List(list) => list_linked(list.json).await,
        PluginsSubcommand::Packages { json } => {
            list_packages(&Registry::new(registry_root()), None, json)
        }
        PluginsSubcommand::Search { query, json } => {
            list_packages(&Registry::new(registry_root()), Some(&query), json)
        }
        PluginsSubcommand::Install { path } => {
            let registry = Registry::new(registry_root());
            let package = registry
                .install(&path)
                .map_err(|error| anyhow::anyhow!(error.to_string()))?;
            println!(
                "Installed plugin package {} (version {}).",
                package.manifest.id, package.manifest.version
            );
            println!(
                "It is disabled. Enable it with `phoenix plugins enable {}`.",
                package.manifest.id
            );
            Ok(())
        }
        PluginsSubcommand::Enable { id } => set_enabled(&id, true),
        PluginsSubcommand::Disable { id } => set_enabled(&id, false),
        PluginsSubcommand::Upgrade { id, path } => upgrade(&id, &path),
        PluginsSubcommand::Remove { id } => {
            let registry = Registry::new(registry_root());
            registry
                .remove(&id)
                .map_err(|error| anyhow::anyhow!(error.to_string()))?;
            println!("Removed plugin package {id}");
            Ok(())
        }
    }
}

/// Upgrade an installed plugin package from a directory.
///
/// The upgrade keeps the enabled state but does not widen the grants: a package whose
/// new manifest asks for a permission the operator has not granted is left disabled and
/// the permission is named.
fn upgrade(id: &str, path: &std::path::Path) -> Result<()> {
    let registry = Registry::new(registry_root());
    let report = registry
        .upgrade(id, path)
        .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    println!(
        "Upgraded plugin package {} from version {} to version {}.",
        report.id, report.from_version, report.to_version
    );
    if report.missing_permissions.is_empty() {
        println!(
            "Granted permissions: {}",
            if report.granted_permissions.is_empty() {
                "(none)".to_string()
            } else {
                report.granted_permissions.join(", ")
            }
        );
        if report.enabled {
            println!("It is still enabled. Restart Phoenix to mount the new version.");
        } else {
            println!(
                "It is disabled. Enable it with `phoenix plugins enable {}`.",
                report.id
            );
        }
        return Ok(());
    }
    println!(
        "The new version asks for permissions the operator has not granted: {}.",
        report.missing_permissions.join(", ")
    );
    println!(
        "The package was left disabled. Grant them with `phoenix plugins enable {}`.",
        report.id
    );
    Ok(())
}

fn set_enabled(id: &str, enabled: bool) -> Result<()> {
    let registry = Registry::new(registry_root());
    let package = registry
        .set_enabled(id, enabled)
        .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    println!(
        "Plugin package {} is now {}.",
        package.manifest.id,
        if enabled { "enabled" } else { "disabled" }
    );
    if enabled {
        println!(
            "Granted permissions: {}",
            if package.granted_permissions.is_empty() {
                "(none)".to_string()
            } else {
                package.granted_permissions.join(", ")
            }
        );
        println!("Restart Phoenix to mount it.");
    }
    Ok(())
}

fn list_packages(registry: &Registry, query: Option<&str>, json: bool) -> Result<()> {
    let packages = match query {
        Some(query) => registry
            .search(query)
            .map_err(|error| anyhow::anyhow!(error.to_string()))?,
        None => registry
            .packages()
            .map_err(|error| anyhow::anyhow!(error.to_string()))?,
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&packages)?);
        return Ok(());
    }
    if packages.is_empty() {
        match query {
            Some(query) => println!("No installed plugin package matches `{query}`."),
            None => println!(
                "No plugin package is installed. Install one with `phoenix plugins install <dir>`."
            ),
        }
        return Ok(());
    }
    println!(
        "{:<32} {:<10} {:<10} {}",
        "ID", "VERSION", "STATE", "DESCRIPTION"
    );
    for package in &packages {
        println!(
            "{:<32} {:<10} {:<10} {}",
            package.manifest.id,
            package.manifest.version,
            if package.enabled {
                "enabled"
            } else {
                "disabled"
            },
            package.manifest.description
        );
    }
    Ok(())
}

/// Report the linked plugin catalog.
pub async fn list_linked(json: bool) -> Result<()> {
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
