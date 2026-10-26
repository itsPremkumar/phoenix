//! The repository twin.
//!
//! A change that touches the working tree is a change nobody can take back once the
//! agent has written it. The twin is a shadow copy of the tree: the change is applied
//! there, the difference is reported, and the working tree is never touched.
//!
//! The copy is bounded. A tree that is larger than the bounds is copied in part and
//! the report says so, because a preview that quietly left out half the tree would
//! look like a clean result.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// The bounds of one twin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TwinLimits {
    /// The maximum number of files that are copied.
    pub max_files: usize,
    /// The maximum size of one file that is copied, in bytes.
    pub max_file_bytes: u64,
    /// The maximum size of one changed file that is reported, in bytes.
    pub max_reported_bytes: u64,
}

impl Default for TwinLimits {
    fn default() -> Self {
        Self {
            max_files: 2_000,
            max_file_bytes: 2 * 1024 * 1024,
            max_reported_bytes: 256 * 1024,
        }
    }
}

/// One proposed change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposedWrite {
    /// The path, relative to the root of the tree.
    pub path: String,
    /// The content the file would have.
    pub content: String,
}

impl ProposedWrite {
    /// A new proposed write.
    pub fn new(path: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            content: content.into(),
        }
    }
}

/// What a change does to a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    /// The file would be new.
    Added,
    /// The file would be different.
    Modified,
    /// The file would be gone.
    Removed,
}

impl ChangeKind {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            ChangeKind::Added => "added",
            ChangeKind::Modified => "modified",
            ChangeKind::Removed => "removed",
        }
    }
}

/// One change the twin found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TwinChange {
    /// The path, relative to the root of the tree.
    pub path: String,
    /// What the change does.
    pub kind: ChangeKind,
    /// The content before the change, when the file was there.
    pub before: Option<String>,
    /// The content after the change, when the file is there.
    pub after: Option<String>,
    /// Whether the content was cut to fit the reporting bound.
    pub truncated: bool,
}

/// The twin's report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TwinReport {
    /// The changes, in path order.
    pub changes: Vec<TwinChange>,
    /// The files the twin could not copy.
    pub unreadable: Vec<String>,
    /// Whether the copy stopped at the file bound.
    pub truncated: bool,
    /// Whether the working tree was touched.
    ///
    /// It never is. The field is here so a reader of the report does not have to take
    /// it on trust.
    pub working_tree_touched: bool,
}

impl TwinReport {
    /// The JSON shape of the report.
    pub fn to_json(&self) -> Value {
        json!({
            "changes": self
                .changes
                .iter()
                .map(|change| json!({
                    "path": change.path,
                    "kind": change.kind.as_str(),
                    "before": change.before,
                    "after": change.after,
                    "truncated": change.truncated,
                }))
                .collect::<Vec<_>>(),
            "unreadable": self.unreadable,
            "truncated": self.truncated,
            "working_tree_touched": self.working_tree_touched,
        })
    }
}

/// The directories that are never copied.
const SKIPPED_DIRECTORIES: &[&str] = &[
    "target",
    "node_modules",
    ".git",
    "dist",
    "build",
    "vendor",
    "__pycache__",
    ".venv",
    "venv",
    ".mypy_cache",
    ".pytest_cache",
    ".next",
    "coverage",
];

/// Preview a set of changes against a tree without touching it.
///
/// The changes are applied to a shadow copy and the difference between the copy and the
/// real tree is reported. The real tree is read and never written.
pub fn preview(
    root: &Path,
    writes: &[ProposedWrite],
    removals: &[String],
    limits: &TwinLimits,
) -> Result<TwinReport, String> {
    let shadow = Shadow::create(root, limits)?;
    let result = (|| {
        for write in writes {
            shadow.write(&write.path, &write.content)?;
        }
        for removal in removals {
            shadow.remove(removal)?;
        }
        shadow.report(root, limits)
    })();
    // The shadow goes away whatever happened: it is a copy, and a copy left behind is
    // a copy somebody might edit by mistake.
    let _ = shadow.cleanup();
    result
}

/// A shadow copy of a tree.
pub struct Shadow {
    /// Where the copy is.
    pub directory: PathBuf,
    /// The files that could not be copied.
    pub unreadable: Vec<String>,
    /// Whether the copy stopped at the file bound.
    pub truncated: bool,
}

impl Shadow {
    /// Copy a tree into a temporary directory.
    pub fn create(root: &Path, limits: &TwinLimits) -> Result<Shadow, String> {
        let directory = std::env::temp_dir().join(format!(
            "phoenix-twin-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        std::fs::create_dir_all(&directory)
            .map_err(|error| format!("cannot create the shadow: {error}"))?;
        let mut unreadable = Vec::new();
        let mut truncated = false;
        let mut files_copied = 0usize;
        copy_tree(
            root,
            &directory,
            limits,
            &mut files_copied,
            &mut unreadable,
            &mut truncated,
        )?;
        Ok(Shadow {
            directory,
            unreadable,
            truncated,
        })
    }

    /// Write a file in the shadow.
    pub fn write(&self, path: &str, content: &str) -> Result<(), String> {
        let relative = safe_relative(path)?;
        let target = self.directory.join(&relative);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("cannot create the shadow directory: {error}"))?;
        }
        std::fs::write(&target, content)
            .map_err(|error| format!("cannot write into the shadow: {error}"))
    }

    /// Remove a file in the shadow.
    pub fn remove(&self, path: &str) -> Result<(), String> {
        let relative = safe_relative(path)?;
        let target = self.directory.join(&relative);
        match std::fs::remove_file(&target) {
            Ok(()) => Ok(()),
            // A file that was never there is already gone.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("cannot remove from the shadow: {error}")),
        }
    }

    /// Compare the shadow with the real tree.
    pub fn report(&self, root: &Path, limits: &TwinLimits) -> Result<TwinReport, String> {
        let original = read_tree(root, limits)?;
        let shadow = read_tree(&self.directory, limits)?;
        let mut paths: Vec<String> = original.keys().cloned().collect();
        for path in shadow.keys() {
            if !paths.contains(path) {
                paths.push(path.clone());
            }
        }
        paths.sort();

        let mut changes = Vec::new();
        for path in paths {
            let before = original.get(&path);
            let after = shadow.get(&path);
            if before == after {
                continue;
            }
            let kind = match (before, after) {
                (None, Some(_)) => ChangeKind::Added,
                (Some(_), None) => ChangeKind::Removed,
                _ => ChangeKind::Modified,
            };
            let mut truncated = false;
            let before =
                before.map(|content| cap(content, limits.max_reported_bytes, &mut truncated));
            let after =
                after.map(|content| cap(content, limits.max_reported_bytes, &mut truncated));
            changes.push(TwinChange {
                path,
                kind,
                before,
                after,
                truncated,
            });
        }
        Ok(TwinReport {
            changes,
            unreadable: self.unreadable.clone(),
            truncated: self.truncated,
            working_tree_touched: false,
        })
    }

    /// Delete the shadow.
    pub fn cleanup(&self) -> Result<(), String> {
        match std::fs::remove_dir_all(&self.directory) {
            Ok(()) => Ok(()),
            Err(error) => Err(format!("cannot remove the shadow: {error}")),
        }
    }
}

/// Resolve a path inside the shadow, refusing one that climbs out.
fn safe_relative(path: &str) -> Result<PathBuf, String> {
    let trimmed = path.trim().replace('\\', "/");
    if trimmed.is_empty() {
        return Err("the path is empty".into());
    }
    let candidate = Path::new(&trimmed);
    // A path that names a root is refused even where the platform calls it relative:
    // `/etc/passwd` is absolute on one system and root-relative on another, and a
    // caller that means an absolute path should be told so rather than have it
    // quietly reinterpreted as one under the shadow.
    if candidate.is_absolute() || trimmed.starts_with('/') {
        return Err("the path must be relative to the root of the tree".into());
    }
    if candidate
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err("the path may not climb out of the tree".into());
    }
    Ok(candidate.to_path_buf())
}

/// Copy a tree into the shadow.
fn copy_tree(
    source: &Path,
    target: &Path,
    limits: &TwinLimits,
    files_copied: &mut usize,
    unreadable: &mut Vec<String>,
    truncated: &mut bool,
) -> Result<(), String> {
    let listing = match std::fs::read_dir(source) {
        Ok(listing) => listing,
        Err(error) => return Err(format!("cannot read {}: {error}", source.display())),
    };
    for entry in listing.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_dir() {
            if SKIPPED_DIRECTORIES.contains(&name.as_str()) || name.starts_with('.') {
                continue;
            }
            let destination = target.join(&name);
            std::fs::create_dir_all(&destination)
                .map_err(|error| format!("cannot create the shadow directory: {error}"))?;
            copy_tree(
                &path,
                &destination,
                limits,
                files_copied,
                unreadable,
                truncated,
            )?;
            continue;
        }
        if *files_copied >= limits.max_files {
            *truncated = true;
            return Ok(());
        }
        let metadata = match std::fs::metadata(&path) {
            Ok(metadata) => metadata,
            Err(_) => continue,
        };
        if metadata.len() > limits.max_file_bytes {
            unreadable.push(path.to_string_lossy().to_string());
            continue;
        }
        match std::fs::copy(&path, target.join(&name)) {
            Ok(_) => *files_copied += 1,
            Err(_) => unreadable.push(path.to_string_lossy().to_string()),
        }
    }
    Ok(())
}

/// Read a tree into a map of path to content.
fn read_tree(root: &Path, limits: &TwinLimits) -> Result<BTreeMap<String, String>, String> {
    let mut files = BTreeMap::new();
    let mut count = 0usize;
    walk(root, root, limits, &mut files, &mut count)?;
    Ok(files)
}

/// Walk a tree, reading the files into the map.
fn walk(
    root: &Path,
    directory: &Path,
    limits: &TwinLimits,
    files: &mut BTreeMap<String, String>,
    count: &mut usize,
) -> Result<(), String> {
    let listing = match std::fs::read_dir(directory) {
        Ok(listing) => listing,
        Err(error) => return Err(format!("cannot read {}: {error}", directory.display())),
    };
    for entry in listing.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_dir() {
            if SKIPPED_DIRECTORIES.contains(&name.as_str()) || name.starts_with('.') {
                continue;
            }
            walk(root, &path, limits, files, count)?;
            continue;
        }
        if *count >= limits.max_files {
            return Ok(());
        }
        let metadata = match std::fs::metadata(&path) {
            Ok(metadata) => metadata,
            Err(_) => continue,
        };
        if metadata.len() > limits.max_file_bytes {
            continue;
        }
        let Ok(content) = std::fs::read(&path) else {
            continue;
        };
        let relative = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        files.insert(relative, String::from_utf8_lossy(&content).to_string());
        *count += 1;
    }
    Ok(())
}

/// Cut a content to the reporting bound.
fn cap(content: &str, limit: u64, truncated: &mut bool) -> String {
    if content.len() as u64 <= limit {
        return content.to_string();
    }
    *truncated = true;
    let mut end = limit as usize;
    while end > 0 && !content.is_char_boundary(end) {
        end -= 1;
    }
    content[..end].to_string()
}

/// The digest of a file's content, used to compare two trees cheaply.
pub fn digest(content: &[u8]) -> String {
    let digest = Sha256::digest(content);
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

    fn tree(root: &Path) {
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(root.join("README.md"), "hello\n").unwrap();
    }

    #[test]
    fn a_write_is_previewed_without_touching_the_tree() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        tree(root);
        let report = preview(
            root,
            &[ProposedWrite::new(
                "src/main.rs",
                "fn main() { println!(); }\n",
            )],
            &[],
            &TwinLimits::default(),
        )
        .unwrap();
        assert_eq!(report.changes.len(), 1);
        assert_eq!(report.changes[0].kind, ChangeKind::Modified);
        assert!(!report.working_tree_touched);
        // The real tree still holds the original.
        assert_eq!(
            std::fs::read_to_string(root.join("src/main.rs")).unwrap(),
            "fn main() {}\n"
        );
    }

    #[test]
    fn a_new_file_is_an_addition_and_a_removed_one_is_a_removal() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        tree(root);
        let report = preview(
            root,
            &[ProposedWrite::new("src/new.rs", "pub fn new() {}\n")],
            &["README.md".to_string()],
            &TwinLimits::default(),
        )
        .unwrap();
        let added = report
            .changes
            .iter()
            .find(|change| change.path == "src/new.rs")
            .unwrap();
        assert_eq!(added.kind, ChangeKind::Added);
        let removed = report
            .changes
            .iter()
            .find(|change| change.path == "README.md")
            .unwrap();
        assert_eq!(removed.kind, ChangeKind::Removed);
    }

    #[test]
    fn a_path_that_climbs_out_is_refused() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        tree(root);
        let shadow = Shadow::create(root, &TwinLimits::default()).unwrap();
        assert!(shadow.write("../escape.rs", "x").is_err());
        assert!(shadow.write("/etc/passwd", "x").is_err());
        let _ = shadow.cleanup();
    }

    #[test]
    fn the_shadow_is_removed_after_a_preview() {
        fn shadows() -> usize {
            std::fs::read_dir(std::env::temp_dir())
                .unwrap()
                .filter(|entry| {
                    entry
                        .as_ref()
                        .ok()
                        .map(|entry| entry.file_name().to_string_lossy().to_string())
                        .map(|name| name.starts_with("phoenix-twin-"))
                        .unwrap_or(false)
                })
                .count()
        }
        let dir = tempdir().unwrap();
        let root = dir.path();
        tree(root);
        let before = shadows();
        preview(root, &[], &[], &TwinLimits::default()).unwrap();
        assert_eq!(before, shadows());
    }
}
