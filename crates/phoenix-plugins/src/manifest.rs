//! External plugin manifests.
//!
//! Phoenix's kernel deliberately refuses to load a native library: a `dylib` is arbitrary
//! code in the server's address space, and there is no boundary to revoke it at. So an
//! external plugin is a *process*: it is started with a command, it speaks JSON-RPC over
//! stdio, and the host proxies tool calls to it.
//!
//! A manifest is therefore a promise, not a capability. The host reads the manifest, checks
//! it against what it can enforce, and only then starts the process. A manifest that asks
//! for a permission the host cannot grant is refused rather than started and ignored.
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

/// The permissions a plugin may ask for.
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
    /// The permissions the plugin asks for.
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
    #[error("the plugin id `{0}` does not match its directory `{1}`")]
    IdMismatch(String, String),
    #[error("the plugin speaks API version {0}; this build speaks {1}")]
    ApiVersion(u32, u32),
    #[error("the plugin asks for the unknown permission `{0}`")]
    UnknownPermission(String),
    #[error("the plugin declares the malformed tool `{0}`")]
    MalformedTool(String),
    #[error("the catalog entry `{0}` has no SHA-256 pin")]
    Unpinned(String),
    #[error("the catalog entry `{0}` has a malformed SHA-256 pin")]
    MalformedPin(String),
}

/// Read and validate a plugin manifest.
///
/// The manifest is checked before the plugin process is started: an id that does not match
/// its directory, an API version this build does not speak, or a permission the host cannot
/// grant is refused here.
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
    if manifest.command.trim().is_empty() {
        return Err(ManifestError::Missing("command"));
    }
    if manifest.api_version != SUPPORTED_API_VERSION {
        return Err(ManifestError::ApiVersion(
            manifest.api_version,
            SUPPORTED_API_VERSION,
        ));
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
    let mut plugins = Vec::new();
    let mut errors = Vec::new();
    let Ok(entries) = std::fs::read_dir(directory) else {
        return (plugins, errors);
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let manifest_path = path.join(MANIFEST_FILE);
        if !manifest_path.is_file() {
            continue;
        }
        match load_manifest(&manifest_path) {
            Ok(manifest) => plugins.push(manifest),
            Err(error) => errors.push(error),
        }
    }
    plugins.sort_by(|left, right| left.id.cmp(&right.id));
    (plugins, errors)
}

/// The SHA-256 of a directory's contents.
///
/// The hash covers every file's relative path and its bytes, in sorted order, so a change of
/// name is as visible as a change of content.
pub fn hash_directory(root: &Path) -> Result<String, ManifestError> {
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
    let Ok(entries) = std::fs::read_dir(directory) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        if name == ".git" || name == "target" || name == "node_modules" {
            continue;
        }
        if path.is_dir() {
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
    if entry.sha256.trim().is_empty() {
        return Err(ManifestError::Unpinned(entry.id.clone()));
    }
    if entry.sha256.len() != 64 || !entry.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(ManifestError::MalformedPin(entry.id.clone()));
    }
    Ok(())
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
