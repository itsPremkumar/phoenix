use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::manifest::{
    check_pin, hash_directory, validate_catalog_id, validate_manifest, CatalogEntry,
    ExternalPluginManifest, ManifestError, MANIFEST_FILE,
};

#[derive(Debug, Clone)]
pub struct VerifiedCatalogPlugin {
    pub entry: CatalogEntry,
    pub source_tree: PathBuf,
    pub plugin_directory: PathBuf,
    pub manifest: ExternalPluginManifest,
    pub actual_sha256: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Catalog {
    #[serde(default)]
    pub plugins: BTreeMap<String, CatalogEntry>,
}

impl Catalog {
    /// Parse a catalog document.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError::Malformed`] when the document is not valid TOML,
    /// [`CatalogError::Entry`] when an entry id is unsafe, or
    /// [`CatalogError::DuplicateEntry`] when an id appears twice.
    pub fn from_toml(document: &str) -> Result<Self, CatalogError> {
        #[derive(Deserialize)]
        struct Document {
            #[serde(default)]
            plugin: Vec<CatalogEntry>,
        }
        let parsed: Document =
            toml::from_str(document).map_err(|error| CatalogError::Malformed(error.to_string()))?;
        let mut plugins = BTreeMap::new();
        for entry in parsed.plugin {
            validate_catalog_id(&entry.id)?;
            if plugins.contains_key(&entry.id) {
                return Err(CatalogError::DuplicateEntry(entry.id));
            }
            plugins.insert(entry.id.clone(), entry);
        }
        Ok(Self { plugins })
    }

    #[must_use]
    pub fn entries(&self) -> Vec<CatalogEntry> {
        self.plugins.values().cloned().collect()
    }

    #[must_use]
    pub fn entry(&self, id: &str) -> Option<&CatalogEntry> {
        self.plugins.get(id)
    }

    /// Check every entry's key, id, and pin.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError`] when a key is unsafe or does not match its
    /// entry id, or when an entry pin is unusable.
    pub fn validate(&self) -> Result<(), CatalogError> {
        for (key, entry) in &self.plugins {
            validate_catalog_id(key)?;
            if key != &entry.id {
                return Err(CatalogError::Malformed(format!(
                    "catalog key `{key}` does not match plugin id `{}`",
                    entry.id
                )));
            }
            check_pin(entry).map_err(CatalogError::from)?;
        }
        Ok(())
    }

    /// Verify the installed plugin `id` under `root` against its catalog pin.
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError`] when the id is unsafe, the plugin is not in the
    /// catalog or not installed, the tree does not match its pin, or the
    /// manifest cannot be read or validated.
    pub fn verify_installed(
        &self,
        root: &Path,
        id: &str,
    ) -> Result<VerifiedCatalogPlugin, CatalogError> {
        validate_catalog_id(id)?;
        let entry = self
            .plugins
            .get(id)
            .ok_or_else(|| CatalogError::NotInstalled(id.to_string()))?;
        if entry.id != id {
            return Err(CatalogError::Malformed(format!(
                "catalog key `{id}` does not match plugin id `{}`",
                entry.id
            )));
        }
        check_pin(entry)?;

        let source_tree = root.join(id);
        match std::fs::symlink_metadata(&source_tree) {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(CatalogError::NotInstalled(id.to_string()));
            }
            Err(error) => {
                return Err(CatalogError::Unreadable(format!(
                    "cannot inspect installed plugin `{id}`: {error}"
                )));
            }
        }
        let actual_sha256 = hash_directory(&source_tree)?;
        if !actual_sha256.eq_ignore_ascii_case(&entry.sha256) {
            return Err(CatalogError::PinMismatch {
                plugin: id.to_string(),
                expected: entry.sha256.clone(),
                actual: actual_sha256,
            });
        }

        let plugin_directory = match entry.subdir.as_deref() {
            Some(subdir) => subdir
                .split(['/', '\\'])
                .fold(source_tree.clone(), |path, component| path.join(component)),
            None => source_tree.clone(),
        };
        let manifest_path = plugin_directory.join(MANIFEST_FILE);
        let manifest_text = std::fs::read_to_string(&manifest_path).map_err(|error| {
            CatalogError::Unreadable(format!(
                "cannot read installed plugin manifest `{}`: {error}",
                manifest_path.display()
            ))
        })?;
        let manifest: ExternalPluginManifest = toml::from_str(&manifest_text)
            .map_err(|error| CatalogError::Entry(ManifestError::Malformed(error.to_string())))?;
        validate_manifest(&manifest, Some(std::ffi::OsStr::new(id)))?;

        Ok(VerifiedCatalogPlugin {
            entry: entry.clone(),
            source_tree,
            plugin_directory,
            manifest,
            actual_sha256,
        })
    }

    #[must_use]
    pub fn unpinned_or_changed(&self, root: &Path) -> Vec<String> {
        let mut problems = Vec::new();
        for (key, entry) in &self.plugins {
            if key != &entry.id {
                problems.push(key.clone());
                continue;
            }
            if check_pin(entry).is_err() {
                problems.push(key.clone());
                continue;
            }
            let path = root.join(key);
            match std::fs::symlink_metadata(&path) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(_) => {
                    problems.push(key.clone());
                    continue;
                }
                Ok(_) => {}
            }
            match hash_directory(&path) {
                Ok(actual) if actual.eq_ignore_ascii_case(&entry.sha256) => {}
                _ => problems.push(key.clone()),
            }
        }
        problems
    }
}

#[derive(Debug, Error)]
pub enum CatalogError {
    #[error("the catalog is not valid TOML: {0}")]
    Malformed(String),
    #[error("the catalog entry is not usable: {0}")]
    Entry(#[from] ManifestError),
    #[error("the catalog contains the plugin id `{0}` more than once")]
    DuplicateEntry(String),
    #[error("the plugin `{0}` is not installed under the catalog root")]
    NotInstalled(String),
    #[error("the installed plugin `{plugin}` does not match its pin (expected {expected}, got {actual})")]
    PinMismatch {
        plugin: String,
        expected: String,
        actual: String,
    },
    #[error("the catalog could not be read: {0}")]
    Unreadable(String),
}

/// Load a catalog from `path`.
///
/// # Errors
///
/// Returns [`CatalogError::Unreadable`] when the file cannot be read, or any
/// error from [`Catalog::from_toml`].
pub fn load_catalog(path: &Path) -> Result<Catalog, CatalogError> {
    let contents = std::fs::read_to_string(path)
        .map_err(|error| CatalogError::Unreadable(error.to_string()))?;
    Catalog::from_toml(&contents)
}

pub const CATALOG_FILE: &str = "catalog.toml";

#[must_use]
pub fn default_catalog_path(root: &Path) -> PathBuf {
    root.join(CATALOG_FILE)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
[[plugin]]
id = "demo"
source = "https://example.invalid/demo"
sha256 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"

[[plugin]]
id = "other"
source = "https://example.invalid/other"
sha256 = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
"#;

    #[test]
    fn a_catalog_is_read() {
        let catalog = Catalog::from_toml(SAMPLE).unwrap();
        assert_eq!(catalog.entries().len(), 2);
        assert!(catalog.entry("demo").is_some());
    }

    #[test]
    fn a_malformed_catalog_is_reported() {
        let error = Catalog::from_toml("this is not = = = toml").unwrap_err();
        assert!(matches!(error, CatalogError::Malformed(_)));
    }

    #[test]
    fn an_entry_without_an_id_is_refused() {
        let error = Catalog::from_toml("[[plugin]]\nsource = \"x\"\nsha256 = \"a\"\n").unwrap_err();
        assert!(matches!(error, CatalogError::Malformed(_)));
    }

    #[test]
    fn duplicate_plugin_ids_are_refused_instead_of_overwriting() {
        let document = r#"
[[plugin]]
id = "demo"
source = "first"
sha256 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"

[[plugin]]
id = "demo"
source = "second"
sha256 = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
"#;
        assert!(matches!(
            Catalog::from_toml(document),
            Err(CatalogError::DuplicateEntry(id)) if id == "demo"
        ));
    }

    #[test]
    fn path_like_catalog_ids_are_refused_before_local_lookup() {
        for id in [
            "../outside",
            "folder/plugin",
            "folder\\plugin",
            "C:plugin",
            " demo ",
        ] {
            let document = format!(
                "[[plugin]]\nid = {id:?}\nsource = \"x\"\nsha256 = \"{}\"\n",
                "a".repeat(64)
            );
            assert!(
                matches!(
                    Catalog::from_toml(&document),
                    Err(CatalogError::Entry(ManifestError::InvalidCatalogId(_)))
                ),
                "unsafe id should be rejected: {id}"
            );
        }
    }

    #[test]
    fn a_catalog_whose_entries_are_all_pinned_validates() {
        let catalog = Catalog::from_toml(SAMPLE).unwrap();
        assert!(catalog.validate().is_ok());
    }

    #[test]
    fn a_catalog_with_an_unpinned_entry_does_not_validate() {
        let catalog = Catalog::from_toml("[[plugin]]\nid = \"demo\"\nsource = \"x\"\n").unwrap();
        assert!(catalog.validate().is_err());
    }

    #[test]
    fn catalog_subdirectories_must_remain_inside_the_source_tree() {
        for subdir in ["../outside", "/absolute", "folder\\..\\outside", "C:drive"] {
            let document = format!(
                "[[plugin]]\nid = \"demo\"\nsource = \"x\"\nsha256 = \"{}\"\nsubdir = {subdir:?}\n",
                "a".repeat(64)
            );
            let catalog = Catalog::from_toml(&document).unwrap();
            assert!(catalog.validate().is_err(), "unsafe subdir: {subdir}");
        }
        let nested = format!(
            "[[plugin]]\nid = \"demo\"\nsource = \"x\"\nsha256 = \"{}\"\nsubdir = \"packages/demo\"\n",
            "a".repeat(64)
        );
        assert!(Catalog::from_toml(&nested).unwrap().validate().is_ok());
    }

    #[test]
    fn a_programmatic_catalog_key_must_match_its_entry_id() {
        let entry = CatalogEntry {
            id: "demo".into(),
            source: "x".into(),
            sha256: "a".repeat(64),
            subdir: None,
        };
        let catalog = Catalog {
            plugins: BTreeMap::from([("other".into(), entry)]),
        };
        assert!(matches!(
            catalog.validate(),
            Err(CatalogError::Malformed(_))
        ));
    }

    #[test]
    fn installed_catalog_plugins_require_a_matching_pin_and_manifest() {
        let root = tempfile::tempdir().unwrap();
        let tree = root.path().join("demo");
        std::fs::create_dir_all(&tree).unwrap();
        std::fs::write(
            tree.join(MANIFEST_FILE),
            "id = \"demo\"\nversion = \"1.0.0\"\ncommand = \"demo-server\"\n",
        )
        .unwrap();
        std::fs::write(tree.join("runtime.txt"), "pinned runtime").unwrap();
        let pin = hash_directory(&tree).unwrap();
        let entry = CatalogEntry {
            id: "demo".into(),
            source: "https://example.invalid/demo".into(),
            sha256: pin.clone(),
            subdir: None,
        };
        let catalog = Catalog {
            plugins: BTreeMap::from([("demo".into(), entry)]),
        };

        let verified = catalog.verify_installed(root.path(), "demo").unwrap();
        assert_eq!(verified.manifest.id, "demo");
        assert_eq!(verified.actual_sha256, pin);
        assert_eq!(verified.plugin_directory, tree);

        std::fs::write(tree.join("runtime.txt"), "changed runtime").unwrap();
        assert!(matches!(
            catalog.verify_installed(root.path(), "demo"),
            Err(CatalogError::PinMismatch { plugin, .. }) if plugin == "demo"
        ));
    }

    #[test]
    fn installed_plugin_manifest_is_loaded_from_its_declared_subdirectory() {
        let root = tempfile::tempdir().unwrap();
        let tree = root.path().join("demo");
        let plugin_dir = tree.join("packages").join("demo");
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(tree.join("README.md"), "workspace source tree").unwrap();
        std::fs::write(
            plugin_dir.join(MANIFEST_FILE),
            "id = \"demo\"\nversion = \"1.0.0\"\ncommand = \"demo-server\"\n",
        )
        .unwrap();
        let entry = CatalogEntry {
            id: "demo".into(),
            source: "https://example.invalid/monorepo".into(),
            sha256: hash_directory(&tree).unwrap(),
            subdir: Some("packages/demo".into()),
        };
        let catalog = Catalog {
            plugins: BTreeMap::from([("demo".into(), entry)]),
        };

        let verified = catalog.verify_installed(root.path(), "demo").unwrap();
        assert_eq!(verified.plugin_directory, plugin_dir);
        assert_eq!(verified.manifest.id, "demo");
    }

    #[test]
    fn a_tree_that_does_not_match_its_pin_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let tree = dir.path().join("demo");
        std::fs::create_dir_all(&tree).unwrap();
        std::fs::write(tree.join("a.txt"), "one").unwrap();
        let catalog = Catalog::from_toml(SAMPLE).unwrap();
        let problems = catalog.unpinned_or_changed(dir.path());
        assert!(problems.contains(&"demo".to_string()));
    }

    #[test]
    fn a_tree_that_matches_its_pin_is_not_reported() {
        let dir = tempfile::tempdir().unwrap();
        let tree = dir.path().join("demo");
        std::fs::create_dir_all(&tree).unwrap();
        std::fs::write(tree.join("a.txt"), "one").unwrap();
        let pin = hash_directory(&tree).unwrap();
        let catalog = Catalog::from_toml(&format!(
            "[[plugin]]\nid = \"demo\"\nsource = \"x\"\nsha256 = \"{pin}\"\n"
        ))
        .unwrap();
        assert_eq!(catalog.unpinned_or_changed(dir.path()).len(), 0);
    }

    #[test]
    fn an_entry_that_is_not_checked_out_is_not_a_problem() {
        let dir = tempfile::tempdir().unwrap();
        let catalog = Catalog::from_toml(SAMPLE).unwrap();
        assert_eq!(catalog.unpinned_or_changed(dir.path()).len(), 0);
    }
}
