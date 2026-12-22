//! Every integration test file is compiled by a Cargo target.
//!
//! Cargo discovers nothing from the repository-level `tests/` tree: a test
//! file only compiles when some crate manifest names it in a `[[test]]` entry
//! with an explicit path. A file without one silently rots against the API it
//! was written for, so this gate compares the tree against the manifests and
//! keeps the reviewed remainder in a baseline that may only shrink.

use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::gates::GateError;

/// Trees that hold Cargo integration test files.
///
/// `tests/cfg` and `tests/test-named-files` mirror in-crate test modules and
/// are deliberately not Cargo targets, so they are outside this gate.
pub const TEST_TREES: [&str; 2] = ["tests/crates", "tests/integration"];

/// The reviewed test files that no Cargo target compiles yet.
///
/// An entry is removed when the file is registered in a manifest or deleted;
/// the gate fails on entries that no longer describe an orphan so the list
/// cannot rot, and on files that are missing from it so it cannot grow.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OrphanBaseline {
    #[serde(default)]
    pub orphans: BTreeSet<String>,
}

#[derive(Debug, Deserialize)]
struct ManifestTests {
    #[serde(default)]
    test: Vec<ManifestTest>,
}

#[derive(Debug, Deserialize)]
struct ManifestTest {
    path: Option<String>,
}

/// Every `.rs` file under [`TEST_TREES`] as a repo-relative slash path.
pub fn test_files(repo_root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    for tree in TEST_TREES {
        let root = repo_root.join(tree);
        if !root.is_dir() {
            continue;
        }
        for entry in walkdir::WalkDir::new(&root)
            .sort_by_file_name()
            .into_iter()
            .filter_map(Result::ok)
        {
            if !entry.file_type().is_file()
                || entry.path().extension().and_then(|value| value.to_str()) != Some("rs")
            {
                continue;
            }
            let Ok(relative) = entry.path().strip_prefix(repo_root) else {
                continue;
            };
            files.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
    files.sort();
    files
}

/// Resolve `.` and `..` segments without touching the filesystem.
#[must_use]
pub fn normalize_relative(path: &Path) -> String {
    let mut parts: Vec<String> = Vec::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                parts.pop();
            }
            std::path::Component::Normal(part) => {
                parts.push(part.to_string_lossy().replace('\\', "/"));
            }
            std::path::Component::RootDir | std::path::Component::Prefix(_) => parts.clear(),
        }
    }
    parts.join("/")
}

/// The `[[test]] path` entries of every workspace member manifest.
///
/// # Errors
///
/// Returns an error when the workspace or a member manifest cannot be read or
/// parsed.
pub fn registered_test_paths(repo_root: &Path) -> Result<BTreeSet<String>, GateError> {
    let members = crate::gates::workspace_members(&repo_root.join("Cargo.toml"))?;
    let mut registered = BTreeSet::new();
    for member in members {
        let manifest_path = repo_root.join(&member.path).join("Cargo.toml");
        let contents = std::fs::read_to_string(&manifest_path).map_err(|error| {
            GateError::Io(manifest_path.display().to_string(), error.to_string())
        })?;
        let manifest: ManifestTests = toml::from_str(&contents).map_err(|error| {
            GateError::Parse(manifest_path.display().to_string(), error.to_string())
        })?;
        for test in manifest.test {
            let Some(path) = test.path else {
                continue;
            };
            registered.insert(normalize_relative(
                &Path::new(&member.path).join(path),
            ));
        }
    }
    Ok(registered)
}

/// Test files that no workspace member compiles.
///
/// # Errors
///
/// Returns an error when the workspace or a member manifest cannot be read or
/// parsed.
pub fn unregistered_test_files(repo_root: &Path) -> Result<BTreeSet<String>, GateError> {
    let registered = registered_test_paths(repo_root)?;
    Ok(test_files(repo_root)
        .into_iter()
        .filter(|file| !registered.contains(file))
        .collect())
}

/// Orphans that are not in the reviewed baseline.
#[must_use]
pub fn new_orphan_findings(found: &BTreeSet<String>, baseline: &OrphanBaseline) -> Vec<String> {
    found
        .difference(&baseline.orphans)
        .map(|file| format!("{file} is not referenced by any Cargo [[test]] target"))
        .collect()
}

/// Baseline entries that no longer describe an orphan.
#[must_use]
pub fn stale_orphan_findings(found: &BTreeSet<String>, baseline: &OrphanBaseline) -> Vec<String> {
    baseline
        .orphans
        .difference(found)
        .map(|file| format!("{file} is no longer an orphan; remove its baseline entry"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parent_segments_are_resolved_lexically() {
        assert_eq!(
            normalize_relative(Path::new(
                "crates/platform/storage/phoenix-storage-surrealdb/../../../../tests/crates/x/a.rs"
            )),
            "tests/crates/x/a.rs"
        );
        assert_eq!(
            normalize_relative(Path::new("./tests/integration/x/b.rs")),
            "tests/integration/x/b.rs"
        );
    }

    #[test]
    fn the_manifest_test_paths_are_collected_from_the_workspace() {
        let directory = tempfile::TempDir::new().unwrap();
        let root = directory.path();
        std::fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/one\"]\n",
        )
        .unwrap();
        std::fs::create_dir_all(root.join("crates/one")).unwrap();
        std::fs::write(
            root.join("crates/one/Cargo.toml"),
            "[package]\nname = \"one\"\nversion = \"0.1.0\"\n\n[[test]]\nname = \"registered\"\npath = \"../../tests/crates/one/registered.rs\"\n",
        )
        .unwrap();
        std::fs::create_dir_all(root.join("tests/crates/one")).unwrap();
        std::fs::write(root.join("tests/crates/one/registered.rs"), "").unwrap();
        std::fs::write(root.join("tests/crates/one/orphan.rs"), "").unwrap();

        let registered = registered_test_paths(root).unwrap();
        assert!(registered.contains("tests/crates/one/registered.rs"));
        let orphans = unregistered_test_files(root).unwrap();
        assert_eq!(
            orphans,
            BTreeSet::from(["tests/crates/one/orphan.rs".to_string()])
        );
    }

    #[test]
    fn a_new_orphan_fails_and_a_stale_baseline_entry_fails() {
        let baseline = OrphanBaseline {
            orphans: BTreeSet::from(["tests/crates/a/old.rs".to_string()]),
        };
        let found = BTreeSet::from([
            "tests/crates/a/new.rs".to_string(),
            "tests/crates/a/old.rs".to_string(),
        ]);
        let fresh = new_orphan_findings(&found, &baseline);
        assert_eq!(fresh.len(), 1);
        assert!(fresh[0].starts_with("tests/crates/a/new.rs"));

        let fixed = BTreeSet::from(["tests/crates/a/new.rs".to_string()]);
        let stale = stale_orphan_findings(&fixed, &baseline);
        assert_eq!(stale.len(), 1);
        assert!(stale[0].starts_with("tests/crates/a/old.rs"));
    }
}
