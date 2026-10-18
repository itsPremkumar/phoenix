//! Filesystem containment.
//!
//! Every path a tool touches is resolved through a jail. The jail canonicalises the *existing*
//! portion of a path and refuses anything that lands outside a configured root, which defeats
//! `..` traversal, absolute-path escapes and symlink redirection.

use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt, OpenOptionsSyncExt};
use cap_std::fs::{Dir, OpenOptions};
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

/// Errors raised by path containment checks.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum JailError {
    #[error("path contains a NUL byte")]
    NulByte,
    #[error("path escapes the workspace: {0}")]
    Escape(String),
    #[error("no workspace root is configured")]
    NoRoot,
    #[error("cannot canonicalise {path}: {message}")]
    Canonicalize { path: String, message: String },
    #[error("cannot open workspace root {path}: {message}")]
    OpenRoot { path: String, message: String },
    #[error("filesystem operation failed for {path}: {message}")]
    Io { path: String, message: String },
    #[error("path is not a regular file: {0}")]
    NotRegularFile(String),
    #[error("file exceeds the {limit}-byte limit: {path}")]
    TooLarge { path: String, limit: usize },
    #[error("hard-linked files are not permitted: {0}")]
    HardLinkedFile(String),
    #[error("final-component symbolic links are not permitted: {0}")]
    FinalSymlink(String),
}

/// A set of allowed roots.
#[derive(Debug, Clone)]
pub struct PathJail {
    roots: Vec<PathBuf>,
    capabilities: Vec<Arc<Dir>>,
}

impl PathJail {
    /// Build a jail. Roots must already exist; a non-existent workspace is a configuration bug
    /// and is reported rather than silently created.
    pub fn new(roots: impl IntoIterator<Item = PathBuf>) -> Result<Self, JailError> {
        let mut canonical = Vec::new();
        let mut capabilities = Vec::new();
        for root in roots {
            let resolved = std::fs::canonicalize(&root).map_err(|e| JailError::Canonicalize {
                path: root.display().to_string(),
                message: e.to_string(),
            })?;
            if !canonical.contains(&resolved) {
                let capability = Dir::open_ambient_dir(&resolved, cap_std::ambient_authority())
                    .map_err(|e| JailError::OpenRoot {
                        path: resolved.display().to_string(),
                        message: e.to_string(),
                    })?;
                canonical.push(resolved);
                capabilities.push(Arc::new(capability));
            }
        }
        if canonical.is_empty() {
            return Err(JailError::NoRoot);
        }
        Ok(Self {
            roots: canonical,
            capabilities,
        })
    }

    /// Convenience constructor for a single root.
    pub fn single(root: impl Into<PathBuf>) -> Result<Self, JailError> {
        Self::new([root.into()])
    }

    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    /// Primary root, used to resolve relative paths.
    pub fn primary_root(&self) -> &Path {
        &self.roots[0]
    }

    /// Resolve a path that must already exist.
    pub fn resolve_existing(&self, requested: impl AsRef<Path>) -> Result<PathBuf, JailError> {
        let absolute = self.absolutise(requested.as_ref())?; // Reject lexical escapes early, then canonicalize and check again to catch symlinks.
        self.ensure_contained(&absolute)?;
        let canonical = std::fs::canonicalize(&absolute).map_err(|e| JailError::Canonicalize {
            path: absolute.display().to_string(),
            message: e.to_string(),
        })?;
        self.ensure_contained(&canonical)?;
        Ok(canonical)
    }

    /// Resolve a path that may not exist yet (a write target).
    ///
    /// The nearest existing ancestor is canonicalised and checked; the remaining components are
    /// then appended verbatim. This rejects `..` traversal even for non-existent targets.
    pub fn resolve_for_write(&self, requested: impl AsRef<Path>) -> Result<PathBuf, JailError> {
        let absolute = self.absolutise(requested.as_ref())?;
        if absolute.exists() {
            let canonical =
                std::fs::canonicalize(&absolute).map_err(|e| JailError::Canonicalize {
                    path: absolute.display().to_string(),
                    message: e.to_string(),
                })?;
            self.ensure_contained(&canonical)?;
            return Ok(canonical);
        }

        let mut ancestor = absolute.clone();
        let mut tail: Vec<std::ffi::OsString> = Vec::new();
        loop {
            if ancestor.exists() {
                break;
            }
            match (
                ancestor.file_name().map(|n| n.to_os_string()),
                ancestor.parent(),
            ) {
                (Some(name), Some(parent)) => {
                    tail.push(name);
                    ancestor = parent.to_path_buf();
                }
                _ => return Err(JailError::Escape(absolute.display().to_string())),
            }
        }
        let canonical_ancestor =
            std::fs::canonicalize(&ancestor).map_err(|e| JailError::Canonicalize {
                path: ancestor.display().to_string(),
                message: e.to_string(),
            })?;
        self.ensure_contained(&canonical_ancestor)?;

        let mut result = canonical_ancestor;
        for part in tail.into_iter().rev() {
            // Reject traversal components that survived normalisation.
            if part == ".." {
                return Err(JailError::Escape(absolute.display().to_string()));
            }
            result.push(part);
        }
        self.ensure_contained(&result)?;
        Ok(result)
    }

    fn absolutise(&self, requested: &Path) -> Result<PathBuf, JailError> {
        if requested.as_os_str().to_string_lossy().contains('\0') {
            return Err(JailError::NulByte);
        }
        let base = if requested.is_absolute() {
            requested.to_path_buf()
        } else {
            self.primary_root().join(requested)
        };
        // Lexically normalise without touching the filesystem so that "a/../b" collapses.
        Ok(normalise(&base))
    }

    fn ensure_contained(&self, candidate: &Path) -> Result<(), JailError> {
        for root in &self.roots {
            if path_starts_with(candidate, root) {
                return Ok(());
            }
        }
        Err(JailError::Escape(candidate.display().to_string()))
    }

    /// Render a path relative to the primary root, for display.
    pub fn display_relative(&self, path: &Path) -> String {
        for root in &self.roots {
            if let Some(stripped) = relative_under_root(path, root) {
                return stripped.to_string_lossy().replace('\\', "/");
            }
        }
        path.display().to_string()
    }

    /// Read a bounded regular file through an open workspace-root capability. Every component
    /// is resolved relative to that handle, so a path swap cannot redirect the operation outside
    /// the configured root after lexical validation.
    pub fn read_file(
        &self,
        requested: impl AsRef<Path>,
        max_bytes: usize,
    ) -> Result<Vec<u8>, JailError> {
        let (directory, relative) = self.capability_path(requested.as_ref())?;
        let path = requested.as_ref().display().to_string();
        let mut options = OpenOptions::new();
        options.read(true).follow(FollowSymlinks::No).nonblock(true);
        let file = directory.open_with(&relative, &options).map_err(|error| {
            if is_final_symlink(&directory, &relative) {
                JailError::FinalSymlink(path.clone())
            } else {
                io_error(path.clone(), error)
            }
        })?;
        let metadata = file
            .metadata()
            .map_err(|error| io_error(path.clone(), error))?;
        ensure_regular_single_link(&metadata, &path)?;
        if metadata.len() > max_bytes as u64 {
            return Err(JailError::TooLarge {
                path,
                limit: max_bytes,
            });
        }
        let mut bytes = Vec::with_capacity(metadata.len().min(max_bytes as u64) as usize);
        file.take(max_bytes.saturating_add(1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|error| io_error(path.clone(), error))?;
        if bytes.len() > max_bytes {
            return Err(JailError::TooLarge {
                path,
                limit: max_bytes,
            });
        }
        Ok(bytes)
    }

    /// List at most `max_entries` entries through a directory handle. The extra entry only
    /// determines the truncation flag and is never returned.
    pub fn list_dir_bounded(
        &self,
        requested: impl AsRef<Path>,
        max_entries: usize,
    ) -> Result<(Vec<(OsString, &'static str)>, bool), JailError> {
        let (directory, relative) = self.capability_path(requested.as_ref())?;
        let path = requested.as_ref().display().to_string();
        let opened = directory.open_dir_nofollow(&relative).map_err(|error| {
            if is_final_symlink(&directory, &relative) {
                JailError::FinalSymlink(path.clone())
            } else {
                io_error(path.clone(), error)
            }
        })?;
        let mut entries = opened
            .read_dir(".")
            .map_err(|error| io_error(path.clone(), error))?;
        let mut rows = Vec::with_capacity(max_entries.min(128));
        loop {
            let entry = match entries.next() {
                Some(Ok(entry)) => entry,
                Some(Err(error)) => return Err(io_error(path, error)),
                None => return Ok((rows, false)),
            };
            if rows.len() == max_entries {
                return Ok((rows, true));
            }
            let file_type = entry
                .file_type()
                .map_err(|error| io_error(path.clone(), error))?;
            rows.push((
                entry.file_name(),
                if file_type.is_dir() {
                    "directory"
                } else if file_type.is_file() {
                    "file"
                } else {
                    "other"
                },
            ));
        }
    }

    /// Write through the selected root handle. New-file creation is exclusive, while replacing
    /// an existing file opens the final component without following a symlink. Intermediate
    /// symlinks are allowed only when the capability implementation can keep them beneath root.
    pub fn write_file(
        &self,
        requested: impl AsRef<Path>,
        contents: &[u8],
    ) -> Result<bool, JailError> {
        let (directory, relative) = self.capability_path(requested.as_ref())?;
        if relative == Path::new(".") || relative.file_name().is_none() {
            return Err(JailError::NotRegularFile(
                requested.as_ref().display().to_string(),
            ));
        }
        let path = requested.as_ref().display().to_string();
        let mut create_options = OpenOptions::new();
        create_options
            .write(true)
            .create_new(true)
            .follow(FollowSymlinks::No)
            .nonblock(true);
        let (file, created) = match directory.open_with(&relative, &create_options) {
            Ok(file) => (file, true),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                let mut replace_options = OpenOptions::new();
                replace_options
                    .read(true)
                    .write(true)
                    .follow(FollowSymlinks::No)
                    .nonblock(true);
                let file = directory
                    .open_with(&relative, &replace_options)
                    .map_err(|error| {
                        if is_final_symlink(&directory, &relative) {
                            JailError::FinalSymlink(path.clone())
                        } else {
                            io_error(path.clone(), error)
                        }
                    })?;
                let metadata = file
                    .metadata()
                    .map_err(|error| io_error(path.clone(), error))?;
                ensure_regular_single_link(&metadata, &path)?;
                file.set_len(0)
                    .map_err(|error| io_error(path.clone(), error))?;
                (file, false)
            }
            Err(error) => return Err(io_error(path, error)),
        };
        let metadata = file
            .metadata()
            .map_err(|error| io_error(path.clone(), error))?;
        ensure_regular_single_link(&metadata, &path)?;
        let mut file = file;
        file.write_all(contents)
            .map_err(|error| io_error(path.clone(), error))?;
        file.flush()
            .map_err(|error| io_error(path.clone(), error))?;
        Ok(created)
    }

    fn capability_path(&self, requested: &Path) -> Result<(Arc<Dir>, PathBuf), JailError> {
        if requested.as_os_str().to_string_lossy().contains('\0') {
            return Err(JailError::NulByte);
        }
        let absolute = if requested.is_absolute() {
            normalise(requested)
        } else {
            normalise(&self.primary_root().join(requested))
        };
        for (root, capability) in self.roots.iter().zip(&self.capabilities) {
            let Some(relative) = relative_under_root(&absolute, root) else {
                continue;
            };
            return Ok((
                capability.clone(),
                if relative.as_os_str().is_empty() {
                    PathBuf::from(".")
                } else {
                    relative
                },
            ));
        }
        Err(JailError::Escape(absolute.display().to_string()))
    }
}

fn io_error(path: String, error: std::io::Error) -> JailError {
    JailError::Io {
        path,
        message: error.to_string(),
    }
}

fn is_final_symlink(directory: &Dir, relative: &Path) -> bool {
    directory
        .symlink_metadata(relative)
        .map(|metadata| metadata.file_type().is_symlink())
        .unwrap_or(false)
}

fn ensure_regular_single_link(
    metadata: &cap_std::fs::Metadata,
    path: &str,
) -> Result<(), JailError> {
    if !metadata.is_file() {
        return Err(JailError::NotRegularFile(path.to_string()));
    }
    #[cfg(unix)]
    {
        use cap_std::fs::MetadataExt;
        if metadata.nlink() > 1 {
            return Err(JailError::HardLinkedFile(path.to_string()));
        }
    }
    Ok(())
}

/// Resolve `candidate` relative to `root`.
///
/// Returns `None` when `candidate` is outside `root`, otherwise the path beneath the root (empty
/// when the two name the same location). On Windows the comparison tolerates the verbatim
/// (`\\?\`) prefix that `std::fs::canonicalize` produces and is case-insensitive, so surface and
/// canonical forms of the same path agree. Other platforms compare components exactly.
fn relative_under_root(candidate: &Path, root: &Path) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let candidate = strip_verbatim(candidate);
        let root = strip_verbatim(root);
        let root = root.trim_end_matches(['\\', '/']);
        let candidate = candidate.trim_end_matches(['\\', '/']);
        if root.is_empty() {
            return None;
        }
        let lowered = candidate.to_lowercase();
        let lowered_root = root.to_lowercase();
        if lowered == lowered_root {
            return Some(PathBuf::new());
        }
        if !(lowered.starts_with(&format!("{lowered_root}\\"))
            || lowered.starts_with(&format!("{lowered_root}/")))
        {
            return None;
        }
        let tail: String = candidate
            .chars()
            .skip(lowered_root.chars().count())
            .collect();
        Some(PathBuf::from(tail.trim_start_matches(['\\', '/'])))
    }
    #[cfg(not(windows))]
    {
        candidate.strip_prefix(root).ok().map(Path::to_path_buf)
    }
}

/// Windows `std::fs::canonicalize` returns verbatim (`\\?\`) paths while callers usually hold
/// surface paths; strip the prefix, mapping `\\?\UNC\server\share` back to `\\server\share`.
#[cfg(windows)]
fn strip_verbatim(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    if let Some(rest) = text.strip_prefix("\\\\?\\UNC\\") {
        return format!("\\\\{rest}");
    }
    if let Some(rest) = text.strip_prefix("\\\\?\\") {
        return rest.to_string();
    }
    text
}

/// Lexical normalisation: collapses `.` and `..` without resolving symlinks.
fn normalise(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Case-insensitive on Windows (where the verbatim prefix is also tolerated), exact elsewhere.
fn path_starts_with(candidate: &Path, root: &Path) -> bool {
    relative_under_root(candidate, root).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jail() -> (tempfile::TempDir, PathJail) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub/file.txt"), "hello").unwrap();
        let jail = PathJail::single(dir.path()).unwrap();
        (dir, jail)
    }

    #[test]
    fn resolves_relative_inside_root() {
        let (_dir, jail) = jail();
        let path = jail.resolve_existing("sub/file.txt").unwrap();
        assert!(path.ends_with("file.txt"));
    }

    #[test]
    fn rejects_parent_traversal() {
        let (_dir, jail) = jail();
        let err = jail.resolve_existing("../../etc/passwd").unwrap_err();
        assert!(matches!(err, JailError::Escape(_)));
    }

    #[test]
    fn rejects_absolute_outside_root() {
        let (_dir, jail) = jail();
        let outside = if cfg!(windows) {
            "C:/Windows/win.ini"
        } else {
            "/etc/passwd"
        };
        let err = jail.resolve_existing(outside).unwrap_err();
        assert!(matches!(
            err,
            JailError::Escape(_) | JailError::Canonicalize { .. }
        ));
    }

    #[test]
    fn allows_new_file_inside_root() {
        let (dir, jail) = jail();
        let target = jail.resolve_for_write("sub/new.txt").unwrap();
        assert_eq!(
            target,
            std::fs::canonicalize(dir.path())
                .unwrap()
                .join("sub")
                .join("new.txt")
        );
    }

    #[test]
    fn rejects_write_outside_root() {
        let (_dir, jail) = jail();
        assert!(jail.resolve_for_write("../escape.txt").is_err());
    }

    #[test]
    fn rejects_nul_bytes() {
        let (_dir, jail) = jail();
        assert_eq!(
            jail.resolve_for_write("bad\0name").unwrap_err(),
            JailError::NulByte
        );
    }

    #[test]
    fn dot_segments_are_normalised() {
        let (_dir, jail) = jail();
        assert!(jail.resolve_existing("./sub/./file.txt").is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escape() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "nope").unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("link")).unwrap();
        let jail = PathJail::single(dir.path()).unwrap();
        assert!(jail.resolve_existing("link/secret.txt").is_err());
    }

    #[test]
    fn capability_reads_are_bounded_and_accept_absolute_paths_inside_a_root() {
        let (dir, jail) = jail();
        let absolute = dir.path().join("sub/file.txt");
        assert_eq!(jail.read_file(&absolute, 5).unwrap(), b"hello");
        assert!(matches!(
            jail.read_file("sub/file.txt", 4),
            Err(JailError::TooLarge { limit: 4, .. })
        ));
    }

    #[cfg(windows)]
    #[test]
    fn verbatim_and_surface_forms_of_a_root_are_interchangeable() {
        let (dir, jail) = jail();
        let canonical = std::fs::canonicalize(dir.path()).unwrap();
        for root in [dir.path().to_path_buf(), canonical.clone()] {
            assert_eq!(
                jail.read_file(root.join("sub/file.txt"), 5).unwrap(),
                b"hello"
            );
            assert!(jail.list_dir_bounded(&root, 8).is_ok());
        }
        assert!(jail
            .write_file(dir.path().join("sub/new.txt"), b"new")
            .unwrap());
        assert!(!jail
            .write_file(canonical.join("sub/new.txt"), b"newer")
            .unwrap());
        assert_eq!(
            jail.read_file(canonical.join("sub/new.txt"), 5).unwrap(),
            b"newer"
        );
        assert_eq!(
            jail.display_relative(&dir.path().join("sub/file.txt")),
            "sub/file.txt"
        );
    }

    #[test]
    fn capability_directory_listing_is_bounded() {
        let (dir, jail) = jail();
        std::fs::write(dir.path().join("sub/second.txt"), "second").unwrap();
        let (entries, truncated) = jail.list_dir_bounded("sub", 1).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(truncated);
    }

    #[cfg(unix)]
    #[test]
    fn capability_operations_reject_final_symlinks_and_external_symlink_escapes() {
        let (dir, jail) = jail();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "do not expose").unwrap();
        std::os::unix::fs::symlink("sub/file.txt", dir.path().join("inside-link.txt")).unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("outside-link")).unwrap();

        assert!(matches!(
            jail.read_file("inside-link.txt", 128),
            Err(JailError::FinalSymlink(_))
        ));
        assert!(matches!(
            jail.write_file("inside-link.txt", b"overwritten"),
            Err(JailError::FinalSymlink(_))
        ));
        assert!(jail.read_file("outside-link/secret.txt", 128).is_err());
        assert_eq!(
            std::fs::read_to_string(outside.path().join("secret.txt")).unwrap(),
            "do not expose"
        );
    }

    #[cfg(unix)]
    #[test]
    fn capability_operations_reject_hard_links_without_mutating_the_target() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "private outside data").unwrap();
        std::fs::hard_link(
            outside.path().join("secret.txt"),
            dir.path().join("linked.txt"),
        )
        .unwrap();
        let jail = PathJail::single(dir.path()).unwrap();

        assert!(matches!(
            jail.read_file("linked.txt", 128),
            Err(JailError::HardLinkedFile(_))
        ));
        assert!(matches!(
            jail.write_file("linked.txt", b"overwrite"),
            Err(JailError::HardLinkedFile(_))
        ));
        assert_eq!(
            std::fs::read_to_string(outside.path().join("secret.txt")).unwrap(),
            "private outside data"
        );
    }

    #[test]
    fn requires_at_least_one_root() {
        assert!(matches!(PathJail::new(Vec::new()), Err(JailError::NoRoot)));
    }
}
