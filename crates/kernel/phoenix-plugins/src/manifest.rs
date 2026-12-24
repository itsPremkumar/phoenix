use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use phoenix_core::RiskLevel;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

pub const MANIFEST_FILE: &str = "plugin.toml";

pub const SUPPORTED_API_VERSION: u32 = 1;

pub const KNOWN_PERMISSIONS: &[&str] = &[
    "tools.register",
    "services.read",
    "services.provide",
    "network.egress",
    "filesystem.read",
    "filesystem.write",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExternalPluginManifest {
    pub id: String,
    pub version: String,
    #[serde(default = "default_api_version")]
    pub api_version: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependencies: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcategory: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub tools: Vec<ExternalTool>,
    #[serde(default)]
    pub permissions: Vec<String>,
}

fn default_api_version() -> u32 {
    SUPPORTED_API_VERSION
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExternalTool {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_schema")]
    pub input_schema: serde_json::Value,
    #[serde(default = "default_risk")]
    pub risk: RiskLevel,
}

fn default_schema() -> serde_json::Value {
    serde_json::json!({"type": "object", "additionalProperties": false})
}

fn default_risk() -> RiskLevel {
    RiskLevel::Mutating
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub id: String,
    pub source: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub subdir: Option<String>,
}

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

#[derive(Debug, PartialEq, Eq)]
pub struct PluginDiscoveryIssue {
    pub plugin_id: Option<String>,
    pub path: Option<PathBuf>,
    pub error: ManifestError,
}

/// Load and validate the external plugin manifest at `path`.
///
/// # Errors
///
/// Returns [`ManifestError::Unreadable`] when the file cannot be read,
/// [`ManifestError::Malformed`] when it is not valid TOML, or any error from
/// [`validate_manifest`].
pub fn load_manifest(path: &Path) -> Result<ExternalPluginManifest, ManifestError> {
    let contents = std::fs::read_to_string(path)
        .map_err(|error| ManifestError::Unreadable(error.to_string()))?;
    let manifest: ExternalPluginManifest =
        toml::from_str(&contents).map_err(|error| ManifestError::Malformed(error.to_string()))?;
    validate_manifest(&manifest, path.parent().and_then(Path::file_name))?;
    Ok(manifest)
}

/// Check that an external plugin manifest is safe to load.
///
/// # Errors
///
/// Returns [`ManifestError`] when a required field is missing, the id, API
/// version, category pair, permission, dependency, or tool declaration is
/// invalid, or `directory_name` does not match the plugin id.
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

#[must_use]
pub fn discover(directory: &Path) -> (Vec<ExternalPluginManifest>, Vec<ManifestError>) {
    let (plugins, issues) = discover_report(directory);
    (
        plugins,
        issues.into_iter().map(|issue| issue.error).collect(),
    )
}

#[must_use]
pub fn discover_report(
    directory: &Path,
) -> (Vec<ExternalPluginManifest>, Vec<PluginDiscoveryIssue>) {
    let mut plugins = Vec::new();
    let mut issues = Vec::new();
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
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

/// Compute the SHA-256 fingerprint of the plugin tree at `root`.
///
/// # Errors
///
/// Returns [`ManifestError::Unreadable`] when the root is not a real directory,
/// a file cannot be read, or the tree contains a symbolic link.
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

/// Check that a catalog entry carries a source and a well-formed SHA-256 pin.
///
/// # Errors
///
/// Returns [`ManifestError`] when the id or subdir is unsafe, the source is
/// missing, or the pin is missing or malformed.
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
    let components = subdir.split(['/', '\\']).collect::<Vec<_>>();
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

    fn write_plugin(root: &Path, id: &str, body: &str) -> PathBuf {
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
        assert_eq!(manifest.dependencies.len(), 0);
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

        assert_eq!(plugins.len(), 0);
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

        assert_eq!(plugins.len(), 0);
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
        assert_eq!(errors.len(), 0);
        assert_eq!(plugins.len(), 2);
        assert_eq!(plugins[0].id, "alpha");
        assert_eq!(plugins[1].id, "beta");
    }

    #[test]
    fn an_optional_missing_plugin_directory_is_empty_without_an_error() {
        let root = tempfile::tempdir().unwrap();
        let missing = root.path().join("not-created");
        let (plugins, errors) = discover(&missing);
        assert_eq!(plugins.len(), 0);
        assert_eq!(errors.len(), 0);
    }

    #[test]
    fn an_unreadable_plugin_root_is_reported() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("not-a-directory");
        std::fs::write(&file, "content").unwrap();
        let (plugins, errors) = discover(&file);
        assert_eq!(plugins.len(), 0);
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
        assert_eq!(plugins.len(), 0);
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
