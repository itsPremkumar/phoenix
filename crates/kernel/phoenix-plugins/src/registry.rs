//! The plugin registry: browse, search, install, enable, disable and remove plugin packages.
//!
//! OpenClaw 2.0 gives administrators one surface for the whole plugin lifecycle. Phoenix's
//! plugin kernel is *linked* — trusted Rust code compiled into the binary — so a registry
//! package is not native code. A package is a **declarative** plugin: a manifest that declares
//! tools, their schemas, their risk class and their bounded behaviour.
//!
//! That restriction is the point. A declarative package cannot load a library, cannot run
//! arbitrary code at install time, and cannot widen its own permissions: everything it does is
//! bounded by the same policy, sandbox and output limits as a built-in tool, and the operator
//! still has to grant each permission it requests.
//!
//! A package is a directory containing a `phoenix-plugin.json` manifest:
//!
//! ```json
//! {
//!   "id": "acme.status",
//!   "version": "1.0.0",
//!   "api_version": 1,
//!   "category": "integration",
//!   "subcategory": "status",
//!   "description": "Report the status of the Acme deployment",
//!   "capabilities": ["tool.acme_status"],
//!   "requested_permissions": ["tools.register"],
//!   "tools": [
//!     {
//!       "name": "acme_status",
//!       "description": "Fetch the Acme deployment status",
//!       "risk": "external",
//!       "input_schema": { "type": "object", "properties": {} },
//!       "kind": "http",
//!       "config": { "url": "https://status.acme.example/api/status" }
//!     }
//!   ]
//! }
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::{is_valid_plugin_id, PluginActivation, PLUGIN_API_VERSION};

/// The manifest file name inside a package directory.
pub const MANIFEST_FILE: &str = "phoenix-plugin.json";

/// The state file that records which packages are enabled and what they were granted.
pub const STATE_FILE: &str = "registry.json";

/// The largest a package manifest may be, in bytes.
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;

/// The largest a package directory may hold, in bytes.
pub const MAX_PACKAGE_BYTES: u64 = 8 * 1024 * 1024;

/// The largest number of files a package may hold.
pub const MAX_PACKAGE_FILES: usize = 512;

/// Errors raised by the registry.
#[derive(Debug, Error)]
pub enum RegistryError {
    #[error("the plugin registry has no root directory")]
    NoRoot,
    #[error("`{0}` is not a valid plugin package: {1}")]
    InvalidPackage(String, String),
    #[error("plugin `{0}` is not installed")]
    NotInstalled(String),
    #[error("plugin `{0}` is already installed")]
    AlreadyInstalled(String),
    #[error("the package in `{0}` is `{1}`, not the plugin `{2}` being upgraded")]
    IdMismatch(String, String, String),
    #[error("plugin `{0}` is at version {1}; the package is at version {2}, which is not newer")]
    VersionNotNewer(String, String, String),
    #[error("the plugin registry is corrupt: {0}")]
    Corrupt(String),
    #[error("cannot read the plugin registry: {0}")]
    Io(String),
}

/// How a declarative tool behaves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ToolKind {
    /// Perform a bounded HTTP request.
    Http {
        /// The URL to request. It is checked against the egress guard on every call.
        url: String,
        /// The HTTP method. Defaults to `GET`.
        #[serde(default)]
        method: Option<String>,
        /// A request body, for methods that take one.
        #[serde(default)]
        body: Option<String>,
        /// Additional headers.
        #[serde(default)]
        headers: BTreeMap<String, String>,
    },
    /// Run an allowlisted program.
    Command {
        /// The program to run. It must be on the operator's shell allowlist.
        program: String,
        /// The arguments.
        #[serde(default)]
        args: Vec<String>,
    },
}

/// One declarative tool a package contributes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeclarativeTool {
    /// The tool name. It must be unique across the registry.
    pub name: String,
    /// What the tool does.
    pub description: String,
    /// The risk class that drives the approval policy.
    #[serde(default = "default_risk")]
    pub risk: String,
    /// The JSON Schema of the arguments object.
    #[serde(default)]
    pub input_schema: Value,
    /// The behaviour.
    #[serde(flatten)]
    pub kind: ToolKind,
}

fn default_risk() -> String {
    "external".into()
}

/// The manifest of a plugin package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageManifest {
    /// The stable plugin id, for example `acme.status`.
    pub id: String,
    /// The package version.
    pub version: String,
    /// The plugin API version the package was written against.
    #[serde(default = "default_api_version")]
    pub api_version: u32,
    /// Optional inventory category shared with linked and external plugins.
    /// Existing package manifests without taxonomy remain valid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// Optional second-level inventory taxonomy; supplied with `category`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcategory: Option<String>,
    /// A one-line description.
    #[serde(default)]
    pub description: String,
    /// The plugin ids this package depends on.
    #[serde(default)]
    pub dependencies: Vec<String>,
    /// The capabilities the package contributes.
    #[serde(default)]
    pub capabilities: Vec<String>,
    /// The permissions the package asks for.
    #[serde(default)]
    pub requested_permissions: Vec<String>,
    /// The tools the package contributes.
    #[serde(default)]
    pub tools: Vec<DeclarativeTool>,
}

fn default_api_version() -> u32 {
    PLUGIN_API_VERSION
}

impl PackageManifest {
    /// Read and validate the manifest of a package directory.
    pub fn read(directory: &Path) -> Result<Self, RegistryError> {
        let path = directory.join(MANIFEST_FILE);
        let metadata = std::fs::metadata(&path).map_err(|error| {
            RegistryError::InvalidPackage(directory.display().to_string(), error.to_string())
        })?;
        if metadata.len() as usize > MAX_MANIFEST_BYTES {
            return Err(RegistryError::InvalidPackage(
                directory.display().to_string(),
                format!("the manifest is larger than {MAX_MANIFEST_BYTES} bytes"),
            ));
        }
        let text = std::fs::read_to_string(&path).map_err(|error| {
            RegistryError::InvalidPackage(directory.display().to_string(), error.to_string())
        })?;
        let manifest: PackageManifest = serde_json::from_str(&text).map_err(|error| {
            RegistryError::InvalidPackage(directory.display().to_string(), error.to_string())
        })?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Check the manifest against the host's rules.
    pub fn validate(&self) -> Result<(), RegistryError> {
        if !is_valid_plugin_id(&self.id) {
            return Err(RegistryError::InvalidPackage(
                self.id.clone(),
                "the plugin id must be a lowercase, dot-separated name".into(),
            ));
        }
        if self.version.is_empty() || self.version.len() > 64 {
            return Err(RegistryError::InvalidPackage(
                self.id.clone(),
                "the version must be 1..=64 bytes".into(),
            ));
        }
        if self.api_version != PLUGIN_API_VERSION {
            return Err(RegistryError::InvalidPackage(
                self.id.clone(),
                format!(
                    "the package targets plugin API version {} but the host provides {PLUGIN_API_VERSION}",
                    self.api_version
                ),
            ));
        }
        match (&self.category, &self.subcategory) {
            (Some(category), Some(subcategory)) => {
                for value in [category, subcategory] {
                    if value.is_empty()
                        || value.len() > 64
                        || !value.bytes().all(|byte| {
                            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'
                        })
                    {
                        return Err(RegistryError::InvalidPackage(
                            self.id.clone(),
                            "category and subcategory must use 1..=64 lowercase ASCII letters, digits, or underscores".into(),
                        ));
                    }
                }
            }
            (None, None) => {}
            _ => {
                return Err(RegistryError::InvalidPackage(
                    self.id.clone(),
                    "category and subcategory must be supplied together".into(),
                ));
            }
        }
        let unique_dependencies: std::collections::BTreeSet<_> = self.dependencies.iter().collect();
        if unique_dependencies.len() != self.dependencies.len()
            || unique_dependencies.contains(&&self.id)
        {
            return Err(RegistryError::InvalidPackage(
                self.id.clone(),
                "the dependency list contains a duplicate or the package itself".into(),
            ));
        }
        if self.tools.len() > 32 {
            return Err(RegistryError::InvalidPackage(
                self.id.clone(),
                "a package may contribute at most 32 tools".into(),
            ));
        }
        let mut names = std::collections::BTreeSet::new();
        for tool in &self.tools {
            if tool.name.is_empty()
                || tool.name.len() > 128
                || !tool
                    .name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
            {
                return Err(RegistryError::InvalidPackage(
                    self.id.clone(),
                    format!("`{}` is not a valid tool name", tool.name),
                ));
            }
            if !names.insert(tool.name.clone()) {
                return Err(RegistryError::InvalidPackage(
                    self.id.clone(),
                    format!("the tool `{}` is declared twice", tool.name),
                ));
            }
            if tool.description.trim().is_empty() || tool.description.len() > 1024 {
                return Err(RegistryError::InvalidPackage(
                    self.id.clone(),
                    format!(
                        "the tool `{}` needs a description of 1..=1024 bytes",
                        tool.name
                    ),
                ));
            }
            if !tool.input_schema.is_object() {
                return Err(RegistryError::InvalidPackage(
                    self.id.clone(),
                    format!("the tool `{}` needs an object input schema", tool.name),
                ));
            }
            if crate::risk_level(&tool.risk).is_none() {
                return Err(RegistryError::InvalidPackage(
                    self.id.clone(),
                    format!(
                        "the tool `{}` has an unknown risk class `{}`",
                        tool.name, tool.risk
                    ),
                ));
            }
        }
        Ok(())
    }
}

/// The persisted state of the registry.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RegistryState {
    /// The activation of each installed package.
    #[serde(default)]
    pub plugins: BTreeMap<String, PluginActivation>,
}

/// An installed package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledPackage {
    /// The manifest of the package.
    pub manifest: PackageManifest,
    /// Whether the package is enabled.
    pub enabled: bool,
    /// The permissions the operator granted.
    pub granted_permissions: Vec<String>,
    /// Where the package lives.
    pub path: PathBuf,
}

/// The report of an upgrade.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeReport {
    /// The plugin that was upgraded.
    pub id: String,
    /// The version it was at.
    pub from_version: String,
    /// The version it is at.
    pub to_version: String,
    /// Whether the package is enabled afterwards.
    pub enabled: bool,
    /// The permissions it holds.
    pub granted_permissions: Vec<String>,
    /// The permissions it asks for and does not hold.
    pub missing_permissions: Vec<String>,
}

/// Whether a version is newer than another.
///
/// The versions are dotted numbers. A version that cannot be read as numbers is not
/// newer: an unreadable comparison is not a licence to install anything.
fn version_is_newer(candidate: &str, current: &str) -> bool {
    let parse = |value: &str| -> Option<Vec<u64>> {
        value
            .split('.')
            .map(|part| part.trim().parse::<u64>().ok())
            .collect()
    };
    let (Some(candidate), Some(current)) = (parse(candidate), parse(current)) else {
        return false;
    };
    let length = candidate.len().max(current.len());
    for index in 0..length {
        let left = candidate.get(index).copied().unwrap_or(0);
        let right = current.get(index).copied().unwrap_or(0);
        if left != right {
            return left > right;
        }
    }
    false
}

/// Durable store abstraction for plugin registry state (backed by SurrealDB in host runtimes).
pub trait PluginStateStore: Send + Sync + std::fmt::Debug {
    fn load(&self) -> Result<RegistryState, RegistryError>;
    fn save(&self, state: &RegistryState) -> Result<(), RegistryError>;
}

#[derive(Debug, Default)]
struct MemoryPluginStateStore {
    inner: std::sync::Mutex<RegistryState>,
}

impl PluginStateStore for MemoryPluginStateStore {
    fn load(&self) -> Result<RegistryState, RegistryError> {
        Ok(self.inner.lock().map_err(|e| RegistryError::Io(e.to_string()))?.clone())
    }

    fn save(&self, state: &RegistryState) -> Result<(), RegistryError> {
        *self.inner.lock().map_err(|e| RegistryError::Io(e.to_string()))? = state.clone();
        Ok(())
    }
}

static DEFAULT_STATE_STORE: std::sync::OnceLock<std::sync::Arc<dyn PluginStateStore>> =
    std::sync::OnceLock::new();

/// Register a process-wide default [`PluginStateStore`] (e.g. SurrealDB `plugin_state`)
/// used by all newly constructed [`Registry::new`] instances.
pub fn set_default_plugin_state_store(store: std::sync::Arc<dyn PluginStateStore>) {
    let _ = DEFAULT_STATE_STORE.set(store);
}

/// A directory of plugin packages.
#[derive(Debug, Clone)]
pub struct Registry {
    root: PathBuf,
    state_store: std::sync::Arc<dyn PluginStateStore>,
}

impl Registry {
    /// Open a registry at the given root.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let state_store = DEFAULT_STATE_STORE
            .get()
            .cloned()
            .unwrap_or_else(|| std::sync::Arc::new(MemoryPluginStateStore::default()));
        Self {
            root: root.into(),
            state_store,
        }
    }

    /// Attach a durable state store (e.g., SurrealDB `plugin_state`).
    pub fn with_state_store(mut self, store: std::sync::Arc<dyn PluginStateStore>) -> Self {
        self.state_store = store;
        self
    }

    /// The registry root.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The directory that holds the installed packages.
    pub fn packages_dir(&self) -> PathBuf {
        self.root.join("packages")
    }

    /// The path of the state file (retained for diagnostic display only).
    pub fn state_path(&self) -> PathBuf {
        self.root.join(STATE_FILE)
    }

    /// Read the persisted state from the configured store.
    pub fn state(&self) -> Result<RegistryState, RegistryError> {
        self.state_store.load()
    }

    /// Write the persisted state to the configured store.
    pub fn write_state(&self, state: &RegistryState) -> Result<(), RegistryError> {
        self.state_store.save(state)
    }

    /// List the installed packages.
    pub fn packages(&self) -> Result<Vec<InstalledPackage>, RegistryError> {
        let state = self.state()?;
        let mut packages = Vec::new();
        let directory = self.packages_dir();
        let Ok(entries) = std::fs::read_dir(&directory) else {
            return Ok(packages);
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Ok(manifest) = PackageManifest::read(&path) else {
                continue;
            };
            let activation = state.plugins.get(&manifest.id);
            packages.push(InstalledPackage {
                enabled: activation.map(|entry| entry.enabled).unwrap_or(false),
                granted_permissions: activation
                    .map(|entry| entry.grants.iter().cloned().collect())
                    .unwrap_or_default(),
                manifest,
                path,
            });
        }
        packages.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
        Ok(packages)
    }

    /// Search the installed packages.
    ///
    /// The query is matched against the id, the description, the capabilities and the tool
    /// names, case-insensitively. An empty query lists everything.
    pub fn search(&self, query: &str) -> Result<Vec<InstalledPackage>, RegistryError> {
        let packages = self.packages()?;
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return Ok(packages);
        }
        Ok(packages
            .into_iter()
            .filter(|package| {
                let manifest = &package.manifest;
                manifest.id.to_lowercase().contains(&needle)
                    || manifest.description.to_lowercase().contains(&needle)
                    || manifest
                        .capabilities
                        .iter()
                        .any(|capability| capability.to_lowercase().contains(&needle))
                    || manifest
                        .tools
                        .iter()
                        .any(|tool| tool.name.to_lowercase().contains(&needle))
            })
            .collect())
    }

    /// The activation of one installed package.
    pub fn activation(&self, id: &str) -> Result<Option<PluginActivation>, RegistryError> {
        Ok(self.state()?.plugins.get(id).cloned())
    }

    /// Install a package from a directory.
    ///
    /// The manifest is validated first, then the directory is copied into the registry. The
    /// package starts *disabled*: the operator enables it explicitly, which is also when its
    /// permissions are granted.
    pub fn install(&self, source: &Path) -> Result<InstalledPackage, RegistryError> {
        let manifest = PackageManifest::read(source)?;
        if self.packages_dir().join(&manifest.id).exists() {
            return Err(RegistryError::AlreadyInstalled(manifest.id));
        }
        let destination = self.packages_dir().join(&manifest.id);
        copy_directory(source, &destination)?;
        let mut state = self.state()?;
        let mut activation = PluginActivation::default();
        activation.enabled = false;
        state.plugins.insert(manifest.id.clone(), activation);
        self.write_state(&state)?;
        Ok(InstalledPackage {
            enabled: false,
            granted_permissions: Vec::new(),
            manifest,
            path: destination,
        })
    }

    /// Enable or disable an installed package.
    ///
    /// Enabling a package grants the permissions it asked for. The operator's grants are
    /// recorded, and the host refuses to mount a package whose requests are not all granted.
    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<InstalledPackage, RegistryError> {
        let packages = self.packages()?;
        let Some(package) = packages
            .into_iter()
            .find(|package| package.manifest.id == id)
        else {
            return Err(RegistryError::NotInstalled(id.to_string()));
        };
        let mut state = self.state()?;
        let mut activation = state
            .plugins
            .get(id)
            .cloned()
            .unwrap_or_else(PluginActivation::default);
        activation.enabled = enabled;
        if enabled {
            // A package that is enabled is granted exactly what it asked for, and nothing more.
            activation.grants = package
                .manifest
                .requested_permissions
                .iter()
                .cloned()
                .collect();
        } else {
            activation.grants.clear();
        }
        state.plugins.insert(id.to_string(), activation.clone());
        self.write_state(&state)?;
        Ok(InstalledPackage {
            enabled,
            granted_permissions: activation.grants.iter().cloned().collect(),
            ..package
        })
    }

    /// Upgrade an installed package from a directory.
    ///
    /// The upgrade replaces the package and keeps the enabled state. It does *not* widen
    /// the grants: a package whose new manifest asks for a permission the operator has
    /// not granted is left disabled and the permission is named in the report. An
    /// upgrade that quietly granted itself a capability would be worse than no upgrade.
    ///
    /// The version has to increase. A package that is not newer is refused, so
    /// `upgrade` never quietly installs something older.
    pub fn upgrade(&self, id: &str, source: &Path) -> Result<UpgradeReport, RegistryError> {
        let packages = self.packages()?;
        let Some(installed) = packages
            .into_iter()
            .find(|package| package.manifest.id == id)
        else {
            return Err(RegistryError::NotInstalled(id.to_string()));
        };
        let manifest = PackageManifest::read(source)?;
        if manifest.id != id {
            return Err(RegistryError::IdMismatch(
                source.to_string_lossy().to_string(),
                manifest.id,
                id.to_string(),
            ));
        }
        if !version_is_newer(&manifest.version, &installed.manifest.version) {
            return Err(RegistryError::VersionNotNewer(
                id.to_string(),
                installed.manifest.version.clone(),
                manifest.version.clone(),
            ));
        }

        let destination = self.packages_dir().join(id);
        // The old package is moved aside first: a copy that fails leaves the operator
        // with a package that does not work rather than with no package at all.
        let backup = self.packages_dir().join(format!(".{id}.previous"));
        let _ = std::fs::remove_dir_all(&backup);
        std::fs::rename(&destination, &backup)
            .map_err(|error| RegistryError::Io(error.to_string()))?;
        let copied = copy_directory(source, &destination);
        if let Err(error) = copied {
            let _ = std::fs::rename(&backup, &destination);
            return Err(error);
        }
        let _ = std::fs::remove_dir_all(&backup);

        let mut state = self.state()?;
        let mut activation = state
            .plugins
            .get(id)
            .cloned()
            .unwrap_or_else(PluginActivation::default);
        // The grants are kept, but only the ones the new manifest still asks for.
        let requested: BTreeSet<String> = manifest.requested_permissions.iter().cloned().collect();
        let granted: BTreeSet<String> = activation
            .grants
            .iter()
            .filter(|grant| requested.contains(*grant))
            .cloned()
            .collect();
        let missing: Vec<String> = requested
            .iter()
            .filter(|permission| !granted.contains(*permission))
            .cloned()
            .collect();
        if !missing.is_empty() {
            // A package that asks for something it was not granted is not enabled.
            activation.enabled = false;
            activation.grants.clear();
        } else {
            activation.grants = granted.clone();
        }
        state.plugins.insert(id.to_string(), activation.clone());
        self.write_state(&state)?;

        Ok(UpgradeReport {
            id: id.to_string(),
            from_version: installed.manifest.version,
            to_version: manifest.version,
            enabled: activation.enabled,
            granted_permissions: granted.into_iter().collect(),
            missing_permissions: missing,
        })
    }

    /// Remove an installed package.
    pub fn remove(&self, id: &str) -> Result<(), RegistryError> {
        let path = self.packages_dir().join(id);
        if !path.is_dir() {
            return Err(RegistryError::NotInstalled(id.to_string()));
        }
        std::fs::remove_dir_all(&path).map_err(|error| RegistryError::Io(error.to_string()))?;
        let mut state = self.state()?;
        state.plugins.remove(id);
        self.write_state(&state)?;
        Ok(())
    }

    /// The activations of the enabled packages, ready to be merged into the configuration.
    pub fn activations(&self) -> Result<BTreeMap<String, PluginActivation>, RegistryError> {
        let state = self.state()?;
        Ok(state
            .plugins
            .into_iter()
            .filter(|(_, activation)| activation.enabled)
            .collect())
    }
}

/// Copy a directory, refusing anything larger or deeper than the package limits.
fn copy_directory(source: &Path, destination: &Path) -> Result<(), RegistryError> {
    let mut total: u64 = 0;
    let mut files = 0usize;
    let mut pending = vec![(source.to_path_buf(), destination.to_path_buf())];
    while let Some((from, to)) = pending.pop() {
        std::fs::create_dir_all(&to).map_err(|error| RegistryError::Io(error.to_string()))?;
        let entries =
            std::fs::read_dir(&from).map_err(|error| RegistryError::Io(error.to_string()))?;
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            // A package never carries a symlink: it would let the package reach outside the
            // registry when it is copied.
            let metadata = std::fs::symlink_metadata(&path)
                .map_err(|error| RegistryError::Io(error.to_string()))?;
            if metadata.file_type().is_symlink() {
                return Err(RegistryError::InvalidPackage(
                    from.display().to_string(),
                    format!(
                        "`{}` is a symlink; a package may not contain one",
                        name.to_string_lossy()
                    ),
                ));
            }
            if metadata.is_dir() {
                pending.push((path, to.join(&name)));
                continue;
            }
            total = total.saturating_add(metadata.len());
            files += 1;
            if total > MAX_PACKAGE_BYTES {
                return Err(RegistryError::InvalidPackage(
                    from.display().to_string(),
                    format!("the package is larger than {MAX_PACKAGE_BYTES} bytes"),
                ));
            }
            if files > MAX_PACKAGE_FILES {
                return Err(RegistryError::InvalidPackage(
                    from.display().to_string(),
                    format!("the package holds more than {MAX_PACKAGE_FILES} files"),
                ));
            }
            std::fs::copy(&path, to.join(&name))
                .map_err(|error| RegistryError::Io(error.to_string()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn manifest(id: &str) -> PackageManifest {
        PackageManifest {
            id: id.into(),
            version: "1.0.0".into(),
            api_version: PLUGIN_API_VERSION,
            category: None,
            subcategory: None,
            description: "a test package".into(),
            dependencies: Vec::new(),
            capabilities: vec!["tool.test".into()],
            requested_permissions: vec!["tools.register".into()],
            tools: vec![DeclarativeTool {
                name: "test_tool".into(),
                description: "does nothing".into(),
                risk: "read_only".into(),
                input_schema: serde_json::json!({"type": "object"}),
                kind: ToolKind::Http {
                    url: "https://example.invalid/status".into(),
                    method: None,
                    body: None,
                    headers: BTreeMap::new(),
                },
            }],
        }
    }

    fn write_package(directory: &Path, manifest: &PackageManifest) {
        std::fs::create_dir_all(directory).unwrap();
        std::fs::write(
            directory.join(MANIFEST_FILE),
            serde_json::to_string_pretty(manifest).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn a_valid_manifest_passes() {
        manifest("acme.status").validate().unwrap();
    }

    #[test]
    fn an_invalid_id_is_refused() {
        let mut manifest = manifest("Acme Status");
        assert!(manifest.validate().is_err());
        manifest.id = "acme..status".into();
        assert!(manifest.validate().is_err());
    }

    #[test]
    fn an_incompatible_api_version_is_refused() {
        let mut manifest = manifest("acme.status");
        manifest.api_version = 99;
        assert!(manifest.validate().is_err());
    }

    #[test]
    fn an_unknown_risk_class_is_refused() {
        let mut manifest = manifest("acme.status");
        manifest.tools[0].risk = "catastrophic".into();
        assert!(manifest.validate().is_err());
    }

    #[test]
    fn a_package_can_be_installed_searched_enabled_and_removed() {
        let root = tempdir().unwrap();
        let source = tempdir().unwrap();
        write_package(source.path(), &manifest("acme.status"));
        let registry = Registry::new(root.path());

        let installed = registry.install(source.path()).unwrap();
        assert_eq!(installed.manifest.id, "acme.status");
        assert!(!installed.enabled, "a new package starts disabled");

        let found = registry.search("status").unwrap();
        assert_eq!(found.len(), 1);
        assert!(registry.search("nothing-matches").unwrap().is_empty());

        let enabled = registry.set_enabled("acme.status", true).unwrap();
        assert!(enabled.enabled);
        assert_eq!(
            enabled.granted_permissions,
            vec!["tools.register".to_string()]
        );

        let activations = registry.activations().unwrap();
        assert!(activations.contains_key("acme.status"));

        registry.remove("acme.status").unwrap();
        assert!(registry.packages().unwrap().is_empty());
        assert!(registry.activations().unwrap().is_empty());
    }

    #[test]
    fn an_upgrade_keeps_the_enabled_state_and_the_grants() {
        let root = tempdir().unwrap();
        let source = tempdir().unwrap();
        let newer = tempdir().unwrap();
        write_package(source.path(), &manifest("acme.status"));
        let mut next = manifest("acme.status");
        next.version = "1.1.0".into();
        write_package(newer.path(), &next);

        let registry = Registry::new(root.path());
        registry.install(source.path()).unwrap();
        registry.set_enabled("acme.status", true).unwrap();

        let report = registry.upgrade("acme.status", newer.path()).unwrap();
        assert_eq!(report.from_version, "1.0.0");
        assert_eq!(report.to_version, "1.1.0");
        assert!(report.enabled);
        assert!(report.missing_permissions.is_empty());
        assert_eq!(
            report.granted_permissions,
            vec!["tools.register".to_string()]
        );
    }

    #[test]
    fn an_upgrade_that_asks_for_more_is_left_disabled() {
        let root = tempdir().unwrap();
        let source = tempdir().unwrap();
        let newer = tempdir().unwrap();
        write_package(source.path(), &manifest("acme.status"));
        let mut next = manifest("acme.status");
        next.version = "2.0.0".into();
        next.requested_permissions = vec!["tools.register".into(), "net.fetch".into()];
        write_package(newer.path(), &next);

        let registry = Registry::new(root.path());
        registry.install(source.path()).unwrap();
        registry.set_enabled("acme.status", true).unwrap();

        let report = registry.upgrade("acme.status", newer.path()).unwrap();
        assert!(
            !report.enabled,
            "a package that asks for more is not enabled"
        );
        assert_eq!(report.missing_permissions, vec!["net.fetch".to_string()]);
    }

    #[test]
    fn an_upgrade_to_an_older_version_is_refused() {
        let root = tempdir().unwrap();
        let source = tempdir().unwrap();
        let older = tempdir().unwrap();
        write_package(source.path(), &manifest("acme.status"));
        let mut next = manifest("acme.status");
        next.version = "0.9.0".into();
        write_package(older.path(), &next);

        let registry = Registry::new(root.path());
        registry.install(source.path()).unwrap();
        assert!(matches!(
            registry.upgrade("acme.status", older.path()).unwrap_err(),
            RegistryError::VersionNotNewer(_, _, _)
        ));
    }

    #[test]
    fn an_upgrade_of_a_different_plugin_is_refused() {
        let root = tempdir().unwrap();
        let source = tempdir().unwrap();
        let other = tempdir().unwrap();
        write_package(source.path(), &manifest("acme.status"));
        let mut next = manifest("acme.other");
        next.version = "2.0.0".into();
        write_package(other.path(), &next);

        let registry = Registry::new(root.path());
        registry.install(source.path()).unwrap();
        assert!(matches!(
            registry.upgrade("acme.status", other.path()).unwrap_err(),
            RegistryError::IdMismatch(_, _, _)
        ));
    }

    #[test]
    fn installing_the_same_package_twice_is_refused() {
        let root = tempdir().unwrap();
        let source = tempdir().unwrap();
        write_package(source.path(), &manifest("acme.status"));
        let registry = Registry::new(root.path());
        registry.install(source.path()).unwrap();
        assert!(matches!(
            registry.install(source.path()).unwrap_err(),
            RegistryError::AlreadyInstalled(_)
        ));
    }

    #[test]
    fn an_invalid_package_is_not_installed() {
        let root = tempdir().unwrap();
        let source = tempdir().unwrap();
        let mut invalid = manifest("acme.status");
        invalid.api_version = 99;
        write_package(source.path(), &invalid);
        let registry = Registry::new(root.path());
        assert!(registry.install(source.path()).is_err());
        assert!(registry.packages().unwrap().is_empty());
    }

    #[test]
    fn disabling_a_package_clears_its_grants() {
        let root = tempdir().unwrap();
        let source = tempdir().unwrap();
        write_package(source.path(), &manifest("acme.status"));
        let registry = Registry::new(root.path());
        registry.install(source.path()).unwrap();
        registry.set_enabled("acme.status", true).unwrap();
        let disabled = registry.set_enabled("acme.status", false).unwrap();
        assert!(!disabled.enabled);
        assert!(disabled.granted_permissions.is_empty());
    }

    #[test]
    fn enabling_an_unknown_package_is_refused() {
        let root = tempdir().unwrap();
        let registry = Registry::new(root.path());
        assert!(matches!(
            registry.set_enabled("nope", true).unwrap_err(),
            RegistryError::NotInstalled(_)
        ));
    }
}
