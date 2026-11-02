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
use phoenix_plugins::{PluginState, PluginStatus, Registry};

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
        PluginsSubcommand::Verify { id, root, catalog } => {
            verify_external_plugin(&id, root.as_deref(), catalog.as_deref())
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

fn verify_external_plugin(
    id: &str,
    root: Option<&std::path::Path>,
    catalog_path: Option<&std::path::Path>,
) -> Result<()> {
    let default_root = phoenix_plugins::default_plugin_directory()
        .unwrap_or_else(|| registry_root());
    let root = root.unwrap_or(&default_root);
    let default_catalog = phoenix_plugins::default_catalog_path(root);
    let catalog_path = catalog_path.unwrap_or(&default_catalog);
    let catalog = phoenix_plugins::load_catalog(catalog_path)
        .map_err(|error| anyhow::anyhow!("cannot load plugin catalog: {error}"))?;
    let verified = catalog
        .verify_installed(root, id)
        .map_err(|error| anyhow::anyhow!("plugin verification failed: {error}"))?;
    println!(
        "Verified external plugin {} (version {}) against SHA-256 {}.",
        verified.manifest.id, verified.manifest.version, verified.actual_sha256
    );
    println!("Plugin directory: {}", verified.plugin_directory.display());
    Ok(())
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

/// Report the runtime plugin inventory.
pub async fn list_linked(json: bool) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _ephemeral) = crate::exec::open_store(&config, false).await?;
    let (_tools, _host, statuses) = crate::setup::build_tooling(&config, store, false)
        .await
        .map_err(|error| anyhow::anyhow!("cannot assemble the plugin host: {error}"))?;
    let mut entries: Vec<_> = statuses.iter().map(plugin_status_json).collect();
    // Process-plugin descriptions are carried by their external manifests. Join them into
    // the same inventory rows so mounted and failed plugins are not printed a second time.
    let mut external_descriptions = std::collections::BTreeMap::new();
    if let Some(directory) = phoenix_plugins::default_plugin_directory() {
        let (manifests, issues) = phoenix_plugins::discover_report(&directory);
        external_descriptions.extend(
            manifests
                .into_iter()
                .map(|manifest| (manifest.id, manifest.description)),
        );
        for issue in issues {
            let plugin = issue.plugin_id.as_deref().unwrap_or("unknown");
            let path = issue
                .path
                .as_deref()
                .map(|path| path.display().to_string())
                .unwrap_or_else(|| "unknown".into());
            eprintln!("plugin error [{plugin}] at {path}: {}", issue.error);
        }
    }
    for entry in &mut entries {
        if let Some(id) = entry["id"].as_str() {
            if let Some(description) = external_descriptions.get(id) {
                entry["description"] = serde_json::Value::String(description.clone());
            }
        }
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&entries)?);
        return Ok(());
    }
    if entries.is_empty() {
        println!("(no plugins are mounted)");
    } else {
        println!(
            "{:<40} {:<24} {:<10} {:<36} {}",
            "ID", "CATEGORY", "STATE", "CAPABILITIES", "DETAILS"
        );
    }
    for entry in &entries {
        println!(
            "{:<40} {:<24} {:<10} {:<36} {}",
            entry["id"].as_str().unwrap_or_default(),
            entry["category"]["category"]
                .as_str()
                .map(|category| match entry["category"]["subcategory"].as_str() {
                    Some(subcategory) => format!("{category}/{subcategory}"),
                    None => category.to_owned(),
                })
                .unwrap_or_else(|| "uncategorized".to_owned()),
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
                .chars()
                .take(36)
                .collect::<String>(),
            plugin_status_details(entry)
        );
    }
    Ok(())
}

fn plugin_status_details(entry: &serde_json::Value) -> String {
    let mut details = Vec::new();
    if let Some(reason) = entry["failureReason"].as_str() {
        details.push(format!("failure: {reason}"));
    }
    if let Some(description) = entry["description"].as_str() {
        details.push(description.to_owned());
    }
    if let Some(dependencies) = entry["dependencies"].as_array() {
        let dependencies = dependencies
            .iter()
            .filter_map(serde_json::Value::as_str)
            .collect::<Vec<_>>();
        if !dependencies.is_empty() {
            details.push(format!("depends on: {}", dependencies.join(", ")));
        }
    }
    details.join("; ")
}

fn plugin_status_json(status: &PluginStatus) -> serde_json::Value {
    serde_json::json!({
        "id": status.id,
        "version": status.version,
        "category": status.category,
        "dependencies": status.dependencies,
        "state": match status.state {
            PluginState::Active => "active",
            PluginState::Disabled => "disabled",
            PluginState::Failed => "failed",
            PluginState::Stopped => "stopped",
        },
        "capabilities": status.capabilities,
        "requestedPermissions": status.requested_permissions,
        "grantedPermissions": status.granted_permissions,
        "failureReason": status.failure_reason,
    })
}

#[cfg(test)]
mod tests {
    use super::{plugin_status_details, plugin_status_json};
    use phoenix_plugins::{PluginCategory, PluginState, PluginStatus};

    #[test]
    fn linked_plugin_inventory_keeps_category_and_lifecycle_metadata() {
        let status = PluginStatus {
            id: "memory.vector".into(),
            version: "1.2.0".into(),
            category: Some(PluginCategory::new("memory", "vector")),
            dependencies: vec!["storage.surreal".into()],
            capabilities: vec!["memory.search".into()],
            requested_permissions: vec!["database.read".into()],
            granted_permissions: vec!["database.read".into()],
            state: PluginState::Active,
            failure_reason: None,
        };

        let json = plugin_status_json(&status);
        assert_eq!(json["category"]["category"], "memory");
        assert_eq!(json["category"]["subcategory"], "vector");
        assert_eq!(json["dependencies"][0], "storage.surreal");
        assert_eq!(json["requestedPermissions"][0], "database.read");
        assert_eq!(json["grantedPermissions"][0], "database.read");
        assert!(json["failureReason"].is_null());
    }

    #[test]
    fn text_inventory_includes_failure_description_and_dependencies() {
        let entry = serde_json::json!({
            "description": "An external plugin.",
            "failureReason": "manifest could not be parsed",
            "dependencies": ["phoenix.storage.surreal", "phoenix.memory.core"]
        });
        assert_eq!(
            plugin_status_details(&entry),
            "failure: manifest could not be parsed; An external plugin.; depends on: phoenix.storage.surreal, phoenix.memory.core"
        );
    }
}
