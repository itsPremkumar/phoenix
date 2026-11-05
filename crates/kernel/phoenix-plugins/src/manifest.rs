//! External plugin manifests.
//!
//! Phoenix's kernel deliberately refuses to load a native library: a `dylib` is arbitrary
//! code in the server's address space, and there is no boundary to revoke it at. So an
//! external plugin is a *process*: it is started with a command, it speaks JSON-RPC over
//! stdio, and the host proxies tool calls to it.
//!
//! A manifest is therefore a declaration, not a capability. The host validates permission
//! names and reports them as requested metadata. The current process runtime does not provide
//! an OS sandbox for filesystem or network access; those declarations must not be mistaken
//! for enforced grants. External tool calls still pass through Phoenix's tool policy.
//!
//! A catalog entry pins the plugin's source by SHA-256. The pin is what makes a catalog
//! entry reviewable: a reader can check that the tree they approved is the tree that runs.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use phoenix_core::RiskLevel;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

/// The manifest file name inside a plugin directory.
pub const MANIFEST_FILE: &str = "plugin.toml";

/// The plugin API version this build speaks.
pub const SUPPORTED_API_VERSION: u32 = 1;

/// Recognized external-plugin permission labels.
///
/// These labels are metadata until a runtime can enforce them. In particular, the current
/// process host does not independently restrict filesystem or network access.
pub const KNOWN_PERMISSIONS: &[&str] = &[
    "tools.register",
    "services.read",
    "services.provide",
    "network.egress",
    "filesystem.read",
    "filesystem.write",
];

/// A plugin's manifest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExternalPluginManifest {
    /// The plugin's id. It must match the directory name, so a plugin cannot claim to be
    /// another one.
    pub id: String,
    /// The plugin's version.
    pub version: String,
    /// The plugin API the plugin speaks.
    #[serde(default = "default_api_version")]
    pub api_version: u32,
    /// Other external plugins that must be active before this process can mount.
    ///
    /// This field is optional in old manifests. Dependencies use plugin IDs and are resolved
    /// by the external process host before it launches this plugin.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependencies: Vec<String>,
    /// Optional inventory category shared with linked and declarative plugins.
    /// Older process-plugin manifests remain valid without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// Optional second-level taxonomy; supplied with `category`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcategory: Option<String>,
    /// What the plugin does.
    #[serde(default)]
    pub description: String,
    /// The command that starts the plugin process.
    ///
    /// It defaults to empty so a manifest that leaves it out is reported as *missing the
    /// command* rather than as a parse error.
    #[serde(default)]
    pub command: String,
    /// The arguments to the command.
    #[serde(default)]
    pub args: Vec<String>,
    /// The environment variables the plugin process gets.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// The tools the plugin provides.
    #[serde(default)]
    pub tools: Vec<ExternalTool>,
    /// Requested permission labels for inventory and policy review.
    ///
    /// The current process runtime validates these names but does not enforce them as OS
    /// sandbox grants. Tool calls still pass through Phoenix's tool policy.
    #[serde(default)]
    pub permissions: Vec<String>,
}

fn default_api_version() -> u32 {
    SUPPORTED_API_VERSION
}

/// A tool a plugin provides.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExternalTool {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_schema")]
    pub input_schema: serde_json::Value,
    /// The tool's risk. A plugin may not claim a lower risk than it is, but it may not claim
    /// a risk the host cannot gate either.
    #[serde(default = "default_risk")]
    pub risk: RiskLevel,
}

fn default_schema() -> serde_json::Value {
    serde_json::json!({"type": "object", "additionalProperties": false})
}

fn default_risk() -> RiskLevel {
    RiskLevel::Mutating
}

/// A catalog entry: a plugin's source, pinned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogEntry {
    /// The entry's id.
    pub id: String,
    /// Where the plugin comes from: a git URL or a local path.
    pub source: String,
    /// The SHA-256 of the pinned tree.
    ///
    /// It defaults to empty so a catalog entry that leaves it out is caught by the *pin
    /// check* rather than by the parser: the two failures mean different things.
    #[serde(default)]
    pub sha256: String,
    /// The subdirectory inside the tree that holds the plugin.
    #[serde(default)]
    pub subdir: Option<String>,
}

/// A manifest failure.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ManifestError {
    #[error("the manifest could not be read: {0}")]
    Unreadable(String),
    #[error("the manifest is not valid TOML: {0}")]
    Malformed(String),
    #[error("the manifest is missing `{0}`")]
    Missing(&'static str),
    #[error("the plugin id `{0}` does not follow Phoenix plugin ID syntax")]
    InvalidId(String),
    #[error("the plugin id `{0}` does not match its directory `{1}`")]
    IdMismatch(String, String),
    #[error("the plugin speaks API version {0}; this build speaks {1}")]
    ApiVersion(u32, u32),
    #[error("the plugin asks for the unknown permission `{0}`")]
    UnknownPermission(String),
    #[error("the plugin declares the malformed tool `{0}`")]
    MalformedTool(String),
    #[error("the plugin has an invalid category or subcategory")]
    InvalidCategory,
    #[error("the plugin has an invalid dependency declaration: {0}")]
    InvalidDependency(String),
    #[error("the catalog entry has an unsafe plugin id `{0}`")]
    InvalidCatalogId(String),
    #[error("the catalog entry `{0}` has no SHA-256 pin")]
    Unpinned(String),
    #[error("the catalog entry `{0}` has a malformed SHA-256 pin")]
    MalformedPin(String),
}

/// One external-plugin discovery failure with its filesystem location and, when known, ID.
#[derive(Debug, PartialEq, Eq)]
pub struct PluginDiscoveryIssue {
    pub plugin_id: Option<String>,
    pub path: Option<PathBuf>,
    pub error: ManifestError,
}

/// Read and validate a plugin manifest.
///
/// The manifest is checked before the plugin process is started: an id that does not match
/// its directory, an API version this build does not speak, or an unknown permission label
/// is refused here. Known permission labels are inventory metadata, not OS-enforced grants.
pub fn load_manifest(path: &Path) -> Result<ExternalPluginManifest, ManifestError> {
    let contents = std::fs::read_to_string(path)
        .map_err(|error| ManifestError::Unreadable(error.to_string()))?;
    let manifest: ExternalPluginManifest =
        toml::from_str(&contents).map_err(|error| ManifestError::Malformed(error.to_string()))?;
    validate_manifest(&manifest, path.parent().and_then(Path::file_name))?;
    Ok(manifest)
}

/// Validate a manifest against the directory it lives in.
pub fn validate_manifest(
    manifest: &ExternalPluginManifest,
    directory_name: Option<&std::ffi::OsStr>,
) -> Result<(), ManifestError> {
    if manifest.id.trim().is_empty() {
        return Err(ManifestError::Missing("id"));
    }
    if !crate::is_valid_plugin_id(&manifest.id) {
        return Err(ManifestError::InvalidId(manifest.id.clone()));
    }
    if manifest.command.trim().is_empty() {
        return Err(ManifestError::Missing("command"));
    }
    if manifest.api_version != SUPPORTED_API_VERSION {
        return Err(ManifestError::ApiVersion(
            manifest.api_version,
            SUPPORTED_API_VERSION,
        ));
    }
    match (&manifest.category, &manifest.subcategory) {
        (Some(category), Some(subcategory)) => {
            for value in [category, subcategory] {
                if value.is_empty()
                    || value.len() > 64
                    || !value.bytes().all(|byte| {
                        byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'
                    })
                {
                    return Err(ManifestError::InvalidCategory);
                }
            }
        }
        (None, None) => {}
        _ => return Err(ManifestError::InvalidCategory),
    }
    if let Some(directory) = directory_name {
        let directory = directory.to_string_lossy().to_string();
        if manifest.id != directory {
            return Err(ManifestError::IdMismatch(manifest.id.clone(), directory));
        }
    }
    for permission in &manifest.permissions {
        if !KNOWN_PERMISSIONS.contains(&permission.as_str()) {
            return Err(ManifestError::UnknownPermission(permission.clone()));
        }
    }
    let mut dependencies = std::collections::BTreeSet::new();
    for dependency in &manifest.dependencies {
        if !crate::is_valid_plugin_id(dependency)
            || dependency == &manifest.id
            || !dependencies.insert(dependency)
        {
            return Err(ManifestError::InvalidDependency(dependency.clone()));
        }
    }
    for tool in &manifest.tools {
        if tool.name.trim().is_empty() {
            return Err(ManifestError::MalformedTool(tool.name.clone()));
        }
        if !tool.input_schema.is_object() {
            return Err(ManifestError::MalformedTool(tool.name.clone()));
        }
    }
    Ok(())
}

/// Discover the plugins in a directory.
///
/// Each subdirectory that holds a `plugin.toml` is a plugin. A directory whose manifest is
/// invalid is reported, not skipped: a plugin that silently fails to load is a plugin the
/// operator believes is running.
pub fn discover(directory: &Path) -> (Vec<ExternalPluginManifest>, Vec<ManifestError>) {
    let (plugins, issues) = discover_report(directory);
    (
        plugins,
        issues.into_iter().map(|issue| issue.error).collect(),
    )
}

/// Discover plugins and retain the directory identity for each manifest failure.
///
/// [`discover`] remains the compatibility API for callers that only need errors. Hosts that
/// publish plugin inventory should use this richer report to avoid dropping failures whose
/// plugin directory can still be identified.
pub fn discover_report(
    directory: &Path,
) -> (Vec<ExternalPluginManifest>, Vec<PluginDiscoveryIssue>) {
    let mut plugins = Vec::new();
    let mut issues = Vec::new();
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        // The default plugin directory is optional and may not have been created yet.
        // Permission and I/O failures are different: report them to the operator.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return (plugins, issues);
        }
        Err(error) => {
            issues.push(PluginDiscoveryIssue {
                plugin_id: None,
                path: Some(directory.to_path_buf()),
                error: ManifestError::Unreadable(format!(
                    "cannot read plugin directory `{}`: {error}",
                    directory.display()
                )),
            });
            return (plugins, issues);
        }
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                issues.push(PluginDiscoveryIssue {
                    plugin_id: None,
                    path: Some(directory.to_path_buf()),
                    error: ManifestError::Unreadable(format!(
                        "cannot inspect an entry in plugin directory `{}`: {error}",
                        directory.display()
                    )),
                });
                continue;
            }
        };
        let path = entry.path();
        let file_type = match entry.file_type() {
            Ok(file_type) => file_type,
            Err(error) => {
                issues.push(PluginDiscoveryIssue {
                    plugin_id: path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned()),
                    path: Some(path.clone()),
                    error: ManifestError::Unreadable(format!(
                        "cannot inspect plugin path `{}`: {error}",
                        path.display()
                    )),
                });
                continue;
            }
        };
        if !file_type.is_dir() {
            continue;
        }
        let manifest_path = path.join(MANIFEST_FILE);
        match std::fs::symlink_metadata(&manifest_path) {
            Ok(metadata) if metadata.file_type().is_file() => {}
            Ok(_) => {
                issues.push(PluginDiscoveryIssue {
                    plugin_id: path.file_name().map(|name| name.to_string_lossy().into_owned()),
                    path: Some(manifest_path.clone()),
                    error: ManifestError::Unreadable(format!(
                        "plugin manifest `{}` must be a regular file, not a directory or symbolic link",
                        manifest_path.display()
                    )),
                });
                continue;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                issues.push(PluginDiscoveryIssue {
                    plugin_id: path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned()),
                    path: Some(manifest_path.clone()),
                    error: ManifestError::Unreadable(format!(
                        "cannot inspect plugin manifest `{}`: {error}",
                        manifest_path.display()
                    )),
                });
                continue;
            }
        }
        match load_manifest(&manifest_path) {
            Ok(manifest) => plugins.push(manifest),
            Err(error) => issues.push(PluginDiscoveryIssue {
                plugin_id: path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned()),
                path: Some(manifest_path.clone()),
                error: match error {
                    ManifestError::Unreadable(message) => {
                        ManifestError::Unreadable(format!("{}: {message}", manifest_path.display()))
                    }
                    error => error,
                },
            }),
        }
    }
    plugins.sort_by(|left, right| left.id.cmp(&right.id));
    issues.sort_by(|left, right| left.plugin_id.cmp(&right.plugin_id));
    (plugins, issues)
}

/// The SHA-256 of a directory's contents.
///
/// The hash covers every file's relative path and its bytes, in sorted order, so a change of
/// name is as visible as a change of content. Symbolic links are refused so a catalog pin
/// cannot accidentally cover files outside the plugin tree or recurse through a link cycle.
pub fn hash_directory(root: &Path) -> Result<String, ManifestError> {
    let root_metadata = std::fs::symlink_metadata(root).map_err(|error| {
        ManifestError::Unreadable(format!(
            "cannot inspect plugin tree root `{}`: {error}",
            root.display()
        ))
    })?;
    if root_metadata.file_type().is_symlink() || !root_metadata.is_dir() {
        return Err(ManifestError::Unreadable(format!(
            "plugin tree root `{}` must be a real directory, not a file or symbolic link",
            root.display()
        )));
    }
    let mut files = Vec::new();
    collect_files(root, root, &mut files)?;
    files.sort();
    let mut digest = Sha256::new();
    for (relative, path) in files {
        digest.update(relative.as_bytes());
        digest.update([0]);
        let bytes =
            std::fs::read(&path).map_err(|error| ManifestError::Unreadable(error.to_string()))?;
        digest.update(&bytes);
        digest.update([0]);
    }
    Ok(hex::encode(digest.finalize()))
}

/// Collect the files of a directory, relative to the root.
fn collect_files(
    root: &Path,
    directory: &Path,
    files: &mut Vec<(String, PathBuf)>,
) -> Result<(), ManifestError> {
    let entries = std::fs::read_dir(directory).map_err(|error| {
        ManifestError::Unreadable(format!(
            "cannot read plugin tree directory `{}`: {error}",
            directory.display()
        ))
    })?;
    for entry in entries {
        let entry = entry.map_err(|error| {
            ManifestError::Unreadable(format!(
                "cannot inspect an entry in plugin tree directory `{}`: {error}",
                directory.display()
            ))
        })?;
        let path = entry.path();
        let name = entry.file_name();
        if name == ".git" || name == "target" || name == "node_modules" {
            continue;
        }
        let file_type = entry.file_type().map_err(|error| {
            ManifestError::Unreadable(format!(
                "cannot inspect plugin tree path `{}`: {error}",
                path.display()
            ))
        })?;
        if file_type.is_symlink() {
            return Err(ManifestError::Unreadable(format!(
                "plugin tree contains a symbolic link at `{}`; refusing to hash outside or through the plugin tree",
                path.display()
            )));
        }
        if file_type.is_dir() {
            collect_files(root, &path, files)?;
            continue;
        }
        let relative = path
            .strip_prefix(root)
            .map(|value| value.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        files.push((relative, path));
    }
    Ok(())
}

/// Check a catalog entry's pin.
pub fn check_pin(entry: &CatalogEntry) -> Result<(), ManifestError> {
    validate_catalog_id(&entry.id)?;
    if entry.source.trim().is_empty() {
        return Err(ManifestError::Missing("source"));
    }
    if let Some(subdir) = entry.subdir.as_deref() {
        validate_catalog_subdir(subdir)?;
    }
    if entry.sha256.trim().is_empty() {
        return Err(ManifestError::Unpinned(entry.id.clone()));
    }
    if entry.sha256.len() != 64 || !entry.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(ManifestError::MalformedPin(entry.id.clone()));
    }
    Ok(())
}

/// A catalog id is also joined to the local plugin root. Keep it a single path segment on
/// every supported platform so entries cannot escape that root or select a drive/path prefix.
pub(crate) fn validate_catalog_id(id: &str) -> Result<(), ManifestError> {
    let safe = !id.trim().is_empty()
        && id == id.trim()
        && id != "."
        && id != ".."
        && !id
            .chars()
            .any(|character| matches!(character, '/' | '\\' | ':'))
        && !id.chars().any(char::is_control);
    if safe {
        Ok(())
    } else {
        Err(ManifestError::InvalidCatalogId(id.to_string()))
    }
}

fn validate_catalog_subdir(subdir: &str) -> Result<(), ManifestError> {
    let components = subdir
        .split(|character| matches!(character, '/' | '\\'))
        .collect::<Vec<_>>();
    let safe = !subdir.trim().is_empty()
        && subdir == subdir.trim()
        && !subdir.starts_with('/')
        && !subdir.starts_with('\\')
        && !subdir.contains(':')
        && !subdir.chars().any(char::is_control)
        && components
            .iter()
            .all(|component| !component.is_empty() && *component != "." && *component != "..");
    if safe {
        Ok(())
    } else {
        Err(ManifestError::Unreadable(format!(
            "catalog subdirectory `{subdir}` must be a safe relative path inside the source tree"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_manifest(directory: &Path, body: &str) {
        std::fs::create_dir_all(directory).unwrap();
        std::fs::write(directory.join(MANIFEST_FILE), body).unwrap();
    }

    /// Write a plugin whose directory is named after its id, as a real plugin directory is.
    fn write_plugin(root: &Path, id: &str, body: &str) -> std::path::PathBuf {
        let directory = root.join(id);
        write_manifest(&directory, body);
        directory.join(MANIFEST_FILE)
    }

    #[test]
    fn a_valid_manifest_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_plugin(
            dir.path(),
            "demo",
            r#"
id = "demo"
version = "1.0.0"
description = "A demo plugin."
command = "demo-server"

[[tools]]
name = "demo_tool"
description = "Does a demo thing."
"#,
        );
        let manifest = load_manifest(&path).unwrap();
        assert_eq!(manifest.id, "demo");
        assert_eq!(manifest.tools.len(), 1);
        assert_eq!(manifest.tools[0].name, "demo_tool");
        assert!(manifest.dependencies.is_empty());
    }

    #[test]
    fn external_manifest_dependencies_are_optional_and_validated() {
        let dir = tempfile::tempdir().unwrap();
        let valid = write_plugin(
            dir.path(),
            "consumer",
            r#"
id = "consumer"
version = "1.0.0"
command = "demo-server"
dependencies = ["demo.provider"]
"#,
        );
        let manifest = load_manifest(&valid).unwrap();
        assert_eq!(manifest.dependencies, vec!["demo.provider".to_string()]);

        for (directory, id, dependencies) in [
            ("self_dep", "self_dep", "[\"self_dep\"]"),
            (
                "dup_dep",
                "dup_dep",
                "[\"demo.provider\", \"demo.provider\"]",
            ),
            ("bad_dep", "bad_dep", "[\"../provider\"]"),
        ] {
            let path = write_plugin(
                dir.path(),
                directory,
                &format!(
                    "id = {id:?}\nversion = \"1.0.0\"\ncommand = \"demo-server\"\ndependencies = {dependencies}\n"
                ),
            );
            assert!(matches!(
                load_manifest(&path),
                Err(ManifestError::InvalidDependency(_))
            ));
        }
    }

    #[test]
    fn external_plugin_taxonomy_is_optional_but_validated_when_present() {
        let dir = tempfile::tempdir().unwrap();
        let valid = write_plugin(
            dir.path(),
            "categorized",
            r#"
id = "categorized"
version = "1.0.0"
command = "demo-server"
category = "integration"
subcategory = "status"
"#,
        );
        let manifest = load_manifest(&valid).unwrap();
        assert_eq!(manifest.category.as_deref(), Some("integration"));
        assert_eq!(manifest.subcategory.as_deref(), Some("status"));

        let invalid = write_plugin(
            dir.path(),
            "bad_category",
            r#"
id = "bad_category"
version = "1.0.0"
command = "demo-server"
category = "Integration"
subcategory = "status"
"#,
        );
        assert!(matches!(
            load_manifest(&invalid),
            Err(ManifestError::InvalidCategory)
        ));
    }

    #[test]
    fn an_id_that_does_not_match_the_directory_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        // The directory is `demo` but the manifest claims to be `somethingelse`.
        let path = write_plugin(
            dir.path(),
            "demo",
            r#"
id = "somethingelse"
version = "1.0.0"
command = "demo-server"
"#,
        );
        let error = load_manifest(&path).unwrap_err();
        assert!(matches!(error, ManifestError::IdMismatch(_, _)));
    }

    #[test]
    fn an_id_outside_the_shared_plugin_identity_grammar_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_plugin(
            dir.path(),
            "invalid id",
            r#"
id = "invalid id"
version = "1.0.0"
command = "demo-server"
"#,
        );
        assert!(matches!(
            load_manifest(&path),
            Err(ManifestError::InvalidId(id)) if id == "invalid id"
        ));
    }

    #[test]
    fn an_unknown_api_version_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_plugin(
            dir.path(),
            "demo",
            r#"
id = "demo"
version = "1.0.0"
api_version = 99
command = "demo-server"
"#,
        );
        let error = load_manifest(&path).unwrap_err();
        assert!(matches!(error, ManifestError::ApiVersion(99, _)));
    }

    #[test]
    fn an_unknown_permission_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_plugin(
            dir.path(),
            "demo",
            r#"
id = "demo"
version = "1.0.0"
command = "demo-server"
permissions = ["root.everything"]
"#,
        );
        let error = load_manifest(&path).unwrap_err();
        assert!(matches!(error, ManifestError::UnknownPermission(_)));
    }

    #[test]
    fn a_known_permission_is_accepted() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_plugin(
            dir.path(),
            "demo",
            r#"
id = "demo"
version = "1.0.0"
command = "demo-server"
permissions = ["tools.register", "filesystem.read"]
"#,
        );
        assert!(load_manifest(&path).is_ok());
    }

    #[test]
    fn a_missing_command_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_plugin(
            dir.path(),
            "demo",
            r#"
id = "demo"
version = "1.0.0"
"#,
        );
        let error = load_manifest(&path).unwrap_err();
        assert!(matches!(error, ManifestError::Missing("command")));
    }

    #[test]
    fn a_malformed_manifest_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_plugin(dir.path(), "demo", "this is not = = = toml");
        let error = load_manifest(&path).unwrap_err();
        assert!(matches!(error, ManifestError::Malformed(_)));
    }

    #[test]
    fn discovery_report_keeps_identity_and_path_for_invalid_manifests() {
        let root = tempfile::tempdir().unwrap();
        let plugin_directory = root.path().join("demo");
        write_manifest(&plugin_directory, "this is not = = = toml");
        let manifest_path = plugin_directory.join(MANIFEST_FILE);

        let (plugins, issues) = discover_report(root.path());

        assert!(plugins.is_empty());
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].plugin_id.as_deref(), Some("demo"));
        assert_eq!(issues[0].path.as_deref(), Some(manifest_path.as_path()));
        assert!(matches!(&issues[0].error, ManifestError::Malformed(_)));
    }

    #[test]
    fn a_non_file_manifest_path_is_reported_in_discovery_inventory() {
        let root = tempfile::tempdir().unwrap();
        let manifest_path = root.path().join("demo").join(MANIFEST_FILE);
        std::fs::create_dir_all(&manifest_path).unwrap();

        let (plugins, issues) = discover_report(root.path());

        assert!(plugins.is_empty());
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].plugin_id.as_deref(), Some("demo"));
        assert!(matches!(&issues[0].error, ManifestError::Unreadable(_)));
    }

    #[test]
    fn the_plugins_in_a_directory_are_discovered() {
        let root = tempfile::tempdir().unwrap();
        write_manifest(
            &root.path().join("beta"),
            r#"
id = "beta"
version = "1.0.0"
command = "beta-server"
"#,
        );
        write_manifest(
            &root.path().join("alpha"),
            r#"
id = "alpha"
version = "1.0.0"
command = "alpha-server"
"#,
        );
        let (plugins, errors) = discover(root.path());
        assert!(errors.is_empty());
        assert_eq!(plugins.len(), 2);
        // The order is stable, so a listing does not shuffle between runs.
        assert_eq!(plugins[0].id, "alpha");
        assert_eq!(plugins[1].id, "beta");
    }

    #[test]
    fn an_optional_missing_plugin_directory_is_empty_without_an_error() {
        let root = tempfile::tempdir().unwrap();
        let missing = root.path().join("not-created");
        let (plugins, errors) = discover(&missing);
        assert!(plugins.is_empty());
        assert!(errors.is_empty());
    }

    #[test]
    fn an_unreadable_plugin_root_is_reported() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("not-a-directory");
        std::fs::write(&file, "content").unwrap();
        let (plugins, errors) = discover(&file);
        assert!(plugins.is_empty());
        assert_eq!(errors.len(), 1);
        assert!(matches!(&errors[0], ManifestError::Unreadable(_)));
    }

    #[test]
    fn a_directory_hash_refuses_an_unreadable_root() {
        let root = tempfile::tempdir().unwrap();
        let missing = root.path().join("not-created");
        assert!(matches!(
            hash_directory(&missing),
            Err(ManifestError::Unreadable(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn a_directory_hash_refuses_symbolic_links() {
        use std::os::unix::fs::symlink;

        let root = tempfile::tempdir().unwrap();
        let plugin = root.path().join("plugin");
        let outside = root.path().join("outside");
        std::fs::create_dir(&plugin).unwrap();
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), "outside plugin tree").unwrap();
        symlink(&outside, plugin.join("linked-directory")).unwrap();
        assert!(matches!(
            hash_directory(&plugin),
            Err(ManifestError::Unreadable(_))
        ));

        let linked_root = root.path().join("linked-root");
        symlink(&plugin, &linked_root).unwrap();
        assert!(matches!(
            hash_directory(&linked_root),
            Err(ManifestError::Unreadable(_))
        ));
    }

    #[test]
    fn a_broken_plugin_is_reported_rather_than_skipped() {
        let root = tempfile::tempdir().unwrap();
        write_manifest(
            &root.path().join("broken"),
            r#"
id = "notbroken"
version = "1.0.0"
command = "x"
"#,
        );
        let (plugins, errors) = discover(root.path());
        assert!(plugins.is_empty());
        assert_eq!(errors.len(), 1);
    }

    #[test]
    fn a_directory_hash_changes_with_the_content() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "one").unwrap();
        let first = hash_directory(dir.path()).unwrap();
        std::fs::write(dir.path().join("a.txt"), "two").unwrap();
        let second = hash_directory(dir.path()).unwrap();
        assert_ne!(first, second);
        assert_eq!(first.len(), 64);
    }

    #[test]
    fn a_directory_hash_changes_with_a_file_name() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "same").unwrap();
        let first = hash_directory(dir.path()).unwrap();
        std::fs::write(dir.path().join("b.txt"), "same").unwrap();
        let second = hash_directory(dir.path()).unwrap();
        assert_ne!(first, second);
    }

    #[test]
    fn a_catalog_entry_must_be_pinned() {
        let entry = CatalogEntry {
            id: "demo".into(),
            source: "https://example.invalid/demo".into(),
            sha256: String::new(),
            subdir: None,
        };
        assert!(matches!(check_pin(&entry), Err(ManifestError::Unpinned(_))));
    }

    #[test]
    fn a_malformed_pin_is_refused() {
        let entry = CatalogEntry {
            id: "demo".into(),
            source: "https://example.invalid/demo".into(),
            sha256: "nothex".into(),
            subdir: None,
        };
        assert!(matches!(
            check_pin(&entry),
            Err(ManifestError::MalformedPin(_))
        ));
    }

    #[test]
    fn a_well_formed_pin_is_accepted() {
        let entry = CatalogEntry {
            id: "demo".into(),
            source: "https://example.invalid/demo".into(),
            sha256: "a".repeat(64),
            subdir: None,
        };
        assert!(check_pin(&entry).is_ok());
    }
}
