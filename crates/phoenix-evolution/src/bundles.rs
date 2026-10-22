//! The immutable, content-addressed bundles.
//!
//! A candidate version is a snapshot that can be referred to. A *bundle* is a snapshot
//! that is identified by what it contains: two bundles with the same files have the same
//! identifier, so a reference to a bundle is a reference to that exact content and not
//! to whatever happens to be at that name later.
//!
//! The bundle is immutable. `apply` writes the files into a directory and refuses to
//! overwrite a file that is already there with different content: a bundle that could
//! change under a reference would be a lie.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// One file in a bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BundleFile {
    /// The path, relative to the bundle's root, with forward slashes.
    pub path: String,
    /// The content.
    pub content: String,
}

/// A content-addressed bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bundle {
    /// The bundle's identifier: the digest of its content.
    pub id: String,
    /// The files, in path order.
    pub files: Vec<BundleFile>,
}

impl Bundle {
    /// Build a bundle from its files.
    ///
    /// The files are sorted by path and the digest is taken over the sorted list, so the
    /// identifier does not depend on the order the files were given in.
    pub fn build(mut files: Vec<BundleFile>) -> Result<Bundle, String> {
        if files.is_empty() {
            return Err("a bundle holds at least one file".into());
        }
        files.sort_by(|left, right| left.path.cmp(&right.path));
        let mut seen = BTreeMap::new();
        for file in &files {
            if file.path.trim().is_empty() {
                return Err("a bundle file needs a path".into());
            }
            if file.path.contains("..") || file.path.starts_with('/') {
                return Err(format!(
                    "the bundle file `{}` names a path that climbs out of the bundle",
                    file.path
                ));
            }
            if seen.insert(file.path.clone(), ()).is_some() {
                return Err(format!(
                    "the bundle holds `{}` more than once",
                    file.path
                ));
            }
        }
        let id = digest_of(&files);
        Ok(Bundle { id, files })
    }

    /// The identifier a bundle with these files would have.
    pub fn id_for(files: &[BundleFile]) -> String {
        let mut sorted = files.to_vec();
        sorted.sort_by(|left, right| left.path.cmp(&right.path));
        digest_of(&sorted)
    }

    /// The bundle's files, keyed by path.
    pub fn by_path(&self) -> BTreeMap<&str, &str> {
        self.files
            .iter()
            .map(|file| (file.path.as_str(), file.content.as_str()))
            .collect()
    }

    /// Write the bundle into a directory.
    ///
    /// A file that is already there with the same content is left alone; a file that is
    /// there with different content is refused. A bundle is immutable and a reference to
    /// one has to keep meaning the same thing.
    pub fn apply(&self, root: &Path) -> Result<Vec<String>, String> {
        let mut written = Vec::new();
        for file in &self.files {
            let target = root.join(&file.path);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
            }
            if target.exists() {
                let existing = std::fs::read_to_string(&target)
                    .map_err(|error| format!("cannot read {}: {error}", target.display()))?;
                if existing != file.content {
                    return Err(format!(
                        "`{}` is already there with different content; a bundle is immutable",
                        file.path
                    ));
                }
                continue;
            }
            std::fs::write(&target, &file.content)
                .map_err(|error| format!("cannot write {}: {error}", target.display()))?;
            written.push(file.path.clone());
        }
        Ok(written)
    }
}

/// The digest of a bundle's content.
///
/// The path and the content of every file go into the digest, and so does the number of
/// files: two bundles cannot have the same identifier and different content.
pub fn digest_of(files: &[BundleFile]) -> String {
    let mut hasher = Sha256::new();
    hasher.update((files.len() as u64).to_be_bytes());
    for file in files {
        hasher.update(file.path.as_bytes());
        hasher.update([0]);
        hasher.update(file.content.as_bytes());
        hasher.update([0]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(16);
    for byte in digest.iter().take(8) {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn file(path: &str, content: &str) -> BundleFile {
        BundleFile {
            path: path.into(),
            content: content.into(),
        }
    }

    #[test]
    fn the_identifier_does_not_depend_on_the_order_of_the_files() {
        let first = Bundle::build(vec![file("a.rs", "1"), file("b.rs", "2")]).unwrap();
        let second = Bundle::build(vec![file("b.rs", "2"), file("a.rs", "1")]).unwrap();
        assert_eq!(first.id, second.id);
    }

    #[test]
    fn different_content_has_a_different_identifier() {
        let first = Bundle::build(vec![file("a.rs", "1")]).unwrap();
        let second = Bundle::build(vec![file("a.rs", "2")]).unwrap();
        assert_ne!(first.id, second.id);
    }

    #[test]
    fn a_bundle_holds_each_file_once() {
        let error = Bundle::build(vec![file("a.rs", "1"), file("a.rs", "2")]).unwrap_err();
        assert!(error.contains("more than once"));
    }

    #[test]
    fn a_bundle_that_climbs_out_is_refused() {
        assert!(Bundle::build(vec![file("../escape.rs", "1")]).is_err());
    }

    #[test]
    fn applying_a_bundle_writes_the_files_and_refuses_to_change_one() {
        let dir = tempdir().unwrap();
        let bundle = Bundle::build(vec![file("a.rs", "1"), file("dir/b.rs", "2")]).unwrap();
        let written = bundle.apply(dir.path()).unwrap();
        assert_eq!(written.len(), 2);
        // Applying it again changes nothing.
        assert!(bundle.apply(dir.path()).unwrap().is_empty());
        // A file that is there with different content is refused.
        std::fs::write(dir.path().join("a.rs"), "different").unwrap();
        assert!(bundle.apply(dir.path()).is_err());
    }
}
