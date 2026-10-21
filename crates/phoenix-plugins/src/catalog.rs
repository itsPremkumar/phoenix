//! The plugin catalog.
//!
//! A catalog is a list of plugins and where to get them, each pinned by the SHA-256 of its
//! source tree. The pin is what makes a catalog reviewable: a reader can check that the tree
//! they approved is the tree that runs.
//!
//! A catalog entry without a pin is refused. A catalog entry whose pin does not match the
//! tree it points at is refused. Neither is a warning: a plugin that runs code the operator
//! did not approve is the exact failure this catalogue exists to prevent.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::manifest::{check_pin, hash_directory, CatalogEntry, ManifestError};

/// A catalog file: a list of entries.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Catalog {
    /// The catalog's entries, by id.
    #[serde(default)]
    pub plugins: BTreeMap<String, CatalogEntry>,
}

impl Catalog {
    /// Read a catalog from a TOML document.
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
            if entry.id.trim().is_empty() {
                return Err(CatalogError::Malformed(
                    "a catalog entry has no id".to_string(),
                ));
            }
            plugins.insert(entry.id.clone(), entry);
        }
        Ok(Self { plugins })
    }

    /// The catalog's entries.
    pub fn entries(&self) -> Vec<CatalogEntry> {
        self.plugins.values().cloned().collect()
    }

    /// One entry.
    pub fn entry(&self, id: &str) -> Option<&CatalogEntry> {
        self.plugins.get(id)
    }

    /// Check every entry's pin.
    pub fn validate(&self) -> Result<(), CatalogError> {
        for entry in self.plugins.values() {
            check_pin(entry).map_err(CatalogError::from)?;
        }
        Ok(())
    }

    /// The ids of the entries whose tree does not match its pin.
    ///
    /// The check is per entry, so one bad entry does not hide the rest.
    pub fn unpinned_or_changed(&self, root: &Path) -> Vec<String> {
        let mut problems = Vec::new();
        for entry in self.plugins.values() {
            if check_pin(entry).is_err() {
                problems.push(entry.id.clone());
                continue;
            }
            let path = root.join(&entry.id);
            if !path.is_dir() {
                // An entry that is not checked out yet is not a problem: it has no tree to
                // compare against.
                continue;
            }
            match hash_directory(&path) {
                Ok(actual) if actual == entry.sha256 => {}
                _ => problems.push(entry.id.clone()),
            }
        }
        problems
    }
}

/// A catalog failure.
#[derive(Debug, Error)]
pub enum CatalogError {
    #[error("the catalog is not valid TOML: {0}")]
    Malformed(String),
    #[error("the catalog entry is not usable: {0}")]
    Entry(#[from] ManifestError),
    #[error("the catalog could not be read: {0}")]
    Unreadable(String),
}

/// Read a catalog from a file.
pub fn load_catalog(path: &Path) -> Result<Catalog, CatalogError> {
    let contents = std::fs::read_to_string(path)
        .map_err(|error| CatalogError::Unreadable(error.to_string()))?;
    Catalog::from_toml(&contents)
}

/// The catalog file inside a plugin directory.
pub const CATALOG_FILE: &str = "catalog.toml";

/// The default catalog path inside a plugin root.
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
    fn a_tree_that_does_not_match_its_pin_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let tree = dir.path().join("demo");
        std::fs::create_dir_all(&tree).unwrap();
        std::fs::write(tree.join("a.txt"), "one").unwrap();
        let catalog = Catalog::from_toml(SAMPLE).unwrap();
        let problems = catalog.unpinned_or_changed(dir.path());
        // The "demo" tree does not hash to the pinned value.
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
        assert!(catalog.unpinned_or_changed(dir.path()).is_empty());
    }

    #[test]
    fn an_entry_that_is_not_checked_out_is_not_a_problem() {
        let dir = tempfile::tempdir().unwrap();
        let catalog = Catalog::from_toml(SAMPLE).unwrap();
        // Neither tree exists, so there is nothing to compare against.
        assert!(catalog.unpinned_or_changed(dir.path()).is_empty());
    }
}
