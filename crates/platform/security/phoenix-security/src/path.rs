use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt, OpenOptionsSyncExt};
use cap_std::fs::{Dir, OpenOptions};
use std::cmp::Ordering;
use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

pub type DirectoryEntry = (OsString, &'static str);
pub type BoundedDirectoryEntries = (Vec<DirectoryEntry>, bool);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum JailError {
    #[error("path contains a NUL byte")]
    NulByte,
    #[error("path escapes the workspace: {0}")]
    Escape(String),
    #[error("access to a sensitive file is not permitted: {0}")]
    SensitiveFile(String),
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
    #[error("destination already exists: {0}")]
    AlreadyExists(String),
    #[error("cannot copy a directory into itself: {0}")]
    CopyIntoItself(String),
    #[error("copy exceeds the {kind} limit of {limit}: {path}")]
    CopyLimit {
        kind: &'static str,
        limit: u64,
        path: String,
    },
    #[error("path is not a directory: {0}")]
    NotDirectory(String),
    #[error("unsupported filesystem entry type: {0}")]
    UnsupportedFileType(String),
}

/// Extensions of files whose contents must never cross the jail boundary.
/// Matched against the lowercased file name, so the check is case-insensitive.
const SENSITIVE_EXTENSIONS: [&str; 4] = [".pem", ".key", ".p12", ".pfx"];

#[derive(Debug, Clone)]
pub struct PathJail {
    roots: Vec<PathBuf>,
    capabilities: Vec<Arc<Dir>>,
}

impl PathJail {
    /// Open every root as a capability, canonicalising it first.
    ///
    /// # Errors
    ///
    /// Returns [`JailError::NoRoot`] when `roots` is empty, and
    /// [`JailError::Canonicalize`] / [`JailError::OpenRoot`] when a root cannot
    /// be resolved or opened.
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

    /// Open a single root.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`PathJail::new`].
    pub fn single(root: impl Into<PathBuf>) -> Result<Self, JailError> {
        Self::new([root.into()])
    }

    #[must_use]
    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    #[must_use]
    pub fn primary_root(&self) -> &Path {
        // `new` rejects an empty root list, so the fallback is unreachable;
        // it keeps the accessor total without a panic path.
        self.roots.first().map_or(Path::new(""), PathBuf::as_path)
    }

    /// Resolve `requested` to a canonical path that exists inside the jail.
    ///
    /// # Errors
    ///
    /// Returns [`JailError`] when the path escapes the jail, names a sensitive
    /// file, or cannot be canonicalised.
    pub fn resolve_existing(&self, requested: impl AsRef<Path>) -> Result<PathBuf, JailError> {
        let absolute = self.absolutise(requested.as_ref())?;
        self.ensure_contained(&absolute)?;
        let canonical = std::fs::canonicalize(&absolute).map_err(|e| JailError::Canonicalize {
            path: absolute.display().to_string(),
            message: e.to_string(),
        })?;
        self.ensure_contained(&canonical)?;
        Ok(canonical)
    }

    /// Resolve `requested` for writing: the path itself when it exists, or the
    /// nearest existing ancestor plus the not-yet-created tail otherwise.
    ///
    /// # Errors
    ///
    /// Returns [`JailError`] when the path escapes the jail, walks through
    /// `..`, or cannot be canonicalised.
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
        let mut tail: Vec<OsString> = Vec::new();
        loop {
            if ancestor.exists() {
                break;
            }
            match (
                ancestor.file_name().map(OsStr::to_os_string),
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
        let normalised = normalise(&base);
        // Defense in depth: secrets must never be reachable through the
        // workspace API even if a config mistakenly adds the repo root as a
        // workspace root. Match on file name only (case-insensitive on Windows).
        for component in normalised.components() {
            let name = component.as_os_str().to_string_lossy();
            let lower = name.to_ascii_lowercase();
            if lower == ".env"
                || lower == "store.pass"
                || SENSITIVE_EXTENSIONS
                    .iter()
                    .any(|extension| lower.ends_with(extension))
                || lower == "credentials.json"
                || lower == "id_rsa"
            {
                return Err(JailError::SensitiveFile(normalised.display().to_string()));
            }
        }
        Ok(normalised)
    }

    fn ensure_contained(&self, candidate: &Path) -> Result<(), JailError> {
        for root in &self.roots {
            if path_starts_with(candidate, root) {
                return Ok(());
            }
        }
        Err(JailError::Escape(candidate.display().to_string()))
    }

    #[must_use]
    pub fn display_relative(&self, path: &Path) -> String {
        for root in &self.roots {
            if let Some(stripped) = relative_under_root(path, root) {
                return stripped.to_string_lossy().replace('\\', "/");
            }
        }
        path.display().to_string()
    }

    /// Read a file inside the jail, refusing anything over `max_bytes`.
    ///
    /// # Errors
    ///
    /// Returns [`JailError`] when the path escapes the jail, is not a regular
    /// single-linked file, is too large, or the read fails.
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
                io_error(path.clone(), &error)
            }
        })?;
        let metadata = file
            .metadata()
            .map_err(|error| io_error(path.clone(), &error))?;
        ensure_regular_single_link(&metadata, &path)?;
        let limit = u64::try_from(max_bytes).unwrap_or(u64::MAX);
        if metadata.len() > limit {
            return Err(JailError::TooLarge {
                path,
                limit: max_bytes,
            });
        }
        let mut bytes =
            Vec::with_capacity(usize::try_from(metadata.len().min(limit)).unwrap_or(max_bytes));
        file.take(limit.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|error| io_error(path.clone(), &error))?;
        if bytes.len() > max_bytes {
            return Err(JailError::TooLarge {
                path,
                limit: max_bytes,
            });
        }
        Ok(bytes)
    }

    /// List `requested`, stopping after `max_entries` entries.
    ///
    /// The second tuple element reports whether the listing was truncated.
    ///
    /// # Errors
    ///
    /// Returns [`JailError`] when the path escapes the jail, is not a
    /// directory, or cannot be read.
    pub fn list_dir_bounded(
        &self,
        requested: impl AsRef<Path>,
        max_entries: usize,
    ) -> Result<BoundedDirectoryEntries, JailError> {
        let (directory, relative) = self.capability_path(requested.as_ref())?;
        let path = requested.as_ref().display().to_string();
        let opened = directory.open_dir_nofollow(&relative).map_err(|error| {
            if is_final_symlink(&directory, &relative) {
                JailError::FinalSymlink(path.clone())
            } else {
                io_error(path.clone(), &error)
            }
        })?;
        let mut entries = opened
            .read_dir(".")
            .map_err(|error| io_error(path.clone(), &error))?;
        let mut rows = Vec::with_capacity(max_entries.min(128));
        loop {
            let entry = match entries.next() {
                Some(Ok(entry)) => entry,
                Some(Err(error)) => return Err(io_error(path, &error)),
                None => {
                    sort_dir_entries(&mut rows);
                    return Ok((rows, false));
                }
            };
            if rows.len() == max_entries {
                sort_dir_entries(&mut rows);
                return Ok((rows, true));
            }
            let file_type = entry
                .file_type()
                .map_err(|error| io_error(path.clone(), &error))?;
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

    /// Write `contents` to `requested` atomically, returning whether the file
    /// was created.
    ///
    /// # Errors
    ///
    /// Returns [`JailError`] when the path escapes the jail, the target is not
    /// a regular single-linked file, or the write fails.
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
        let existing = match directory.symlink_metadata(&relative) {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() {
                    return Err(JailError::FinalSymlink(path));
                }
                ensure_regular_single_link(&metadata, &path)?;
                Some(metadata)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(io_error(path, &error)),
        };
        let created = existing.is_none();
        let parent = relative
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        let (temporary, mut file) = create_temporary_file(&directory, &parent, &path)?;

        let written = (|| -> std::io::Result<()> {
            file.write_all(contents)?;
            file.flush()?;
            file.sync_all()?;
            if let Some(metadata) = &existing {
                file.set_permissions(metadata.permissions())?;
            }
            Ok(())
        })();
        drop(file);
        if let Err(error) = written {
            if let Err(cleanup) = directory.remove_file(&temporary) {
                tracing::warn!(
                    path = %temporary.display(),
                    %cleanup,
                    "could not remove the temporary file after a failed write"
                );
            }
            return Err(io_error(path, &error));
        }
        if let Err(error) = directory.rename(&temporary, &directory, &relative) {
            if let Err(cleanup) = directory.remove_file(&temporary) {
                tracing::warn!(
                    path = %temporary.display(),
                    %cleanup,
                    "could not remove the temporary file after a failed rename"
                );
            }
            return Err(io_error(path, &error));
        }
        Ok(created)
    }

    pub(crate) fn capability_path(
        &self,
        requested: &Path,
    ) -> Result<(Arc<Dir>, PathBuf), JailError> {
        // Use the same absolutise() path as the validate/filesystem APIs so the
        // sensitive-file deny-list (.env, store.pass, *.pem, *.key, ...) cannot
        // be bypassed by the capability-based read/write/list entry points.
        let absolute = self.absolutise(requested)?;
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

fn create_temporary_file(
    directory: &Dir,
    parent: &Path,
    display_path: &str,
) -> Result<(PathBuf, cap_std::fs::File), JailError> {
    for _ in 0..32 {
        let suffix = rand::random::<u64>();
        let candidate = parent.join(format!(
            ".phoenix-write-{}-{suffix:016x}",
            std::process::id()
        ));
        let mut options = OpenOptions::new();
        options
            .write(true)
            .create_new(true)
            .follow(FollowSymlinks::No)
            .nonblock(true);
        match directory.open_with(&candidate, &options) {
            Ok(file) => return Ok((candidate, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(io_error(display_path.to_string(), &error)),
        }
    }
    Err(JailError::Io {
        path: display_path.to_string(),
        message: "could not allocate a unique temporary file".into(),
    })
}

pub(crate) fn io_error(path: String, error: &std::io::Error) -> JailError {
    JailError::Io {
        path,
        message: error.to_string(),
    }
}

fn is_final_symlink(directory: &Dir, relative: &Path) -> bool {
    directory
        .symlink_metadata(relative)
        .is_ok_and(|metadata| metadata.file_type().is_symlink())
}

pub(crate) fn ensure_regular_single_link(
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

fn sort_dir_entries(rows: &mut [(OsString, &'static str)]) {
    rows.sort_by(|left, right| {
        let rank = |kind: &str| match kind {
            "directory" => 0,
            "file" => 1,
            _ => 2,
        };
        rank(left.1)
            .cmp(&rank(right.1))
            .then_with(|| natural_cmp(&left.0.to_string_lossy(), &right.0.to_string_lossy()))
    });
}

pub(crate) fn natural_cmp(left: &str, right: &str) -> Ordering {
    let left_folded = (!left.is_ascii()).then(|| left.to_lowercase());
    let right_folded = (!right.is_ascii()).then(|| right.to_lowercase());
    natural_cmp_inner(
        left_folded.as_deref().unwrap_or(left),
        right_folded.as_deref().unwrap_or(right),
    )
}

fn natural_cmp_inner(left: &str, right: &str) -> Ordering {
    let mut left = left.as_bytes();
    let mut right = right.as_bytes();

    loop {
        match (left.first(), right.first()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(left_byte), Some(right_byte)) => {
                if left_byte.is_ascii_digit() && right_byte.is_ascii_digit() {
                    let left_run_len = left
                        .iter()
                        .take_while(|byte| byte.is_ascii_digit())
                        .count();
                    let right_run_len = right
                        .iter()
                        .take_while(|byte| byte.is_ascii_digit())
                        .count();
                    let (left_run, left_rest) = left.split_at(left_run_len);
                    let (right_run, right_rest) = right.split_at(right_run_len);
                    let left_zeros = left_run.iter().take_while(|byte| **byte == b'0').count();
                    let right_zeros = right_run.iter().take_while(|byte| **byte == b'0').count();

                    let ordering = (left_run.len() - left_zeros).cmp(&(right_run.len() - right_zeros));
                    if ordering != Ordering::Equal {
                        return ordering;
                    }
                    let ordering = left_run
                        .iter()
                        .skip(left_zeros)
                        .cmp(right_run.iter().skip(right_zeros));
                    if ordering != Ordering::Equal {
                        return ordering;
                    }
                    let ordering = left_run.len().cmp(&right_run.len());
                    if ordering != Ordering::Equal {
                        return ordering;
                    }
                    left = left_rest;
                    right = right_rest;
                } else {
                    let ordering = left_byte
                        .to_ascii_lowercase()
                        .cmp(&right_byte.to_ascii_lowercase());
                    if ordering != Ordering::Equal {
                        return ordering;
                    }
                    if let Some((_, rest)) = left.split_first() {
                        left = rest;
                    }
                    if let Some((_, rest)) = right.split_first() {
                        right = rest;
                    }
                }
            }
        }
    }
}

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

    #[test]
    fn atomic_write_creates_replaces_and_cleans_up_its_temporary_file() {
        let (dir, jail) = jail();
        assert!(jail.write_file("sub/new.txt", b"first").unwrap());
        assert_eq!(
            std::fs::read(dir.path().join("sub/new.txt")).unwrap(),
            b"first"
        );
        assert!(!jail.write_file("sub/new.txt", b"second").unwrap());
        assert_eq!(
            std::fs::read(dir.path().join("sub/new.txt")).unwrap(),
            b"second"
        );
        let leftovers: Vec<_> = std::fs::read_dir(dir.path().join("sub"))
            .unwrap()
            .flatten()
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".phoenix-write-")
            })
            .collect();
        assert!(leftovers.is_empty(), "temporary files were left behind");
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_carries_the_existing_mode_to_the_replacement() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, jail) = jail();
        let target = dir.path().join("sub/file.txt");
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o640)).unwrap();
        assert!(!jail.write_file("sub/file.txt", b"replacement").unwrap());
        assert_eq!(
            std::fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o640
        );
    }

    #[test]
    fn a_write_with_a_missing_parent_leaves_no_temporary_file() {
        let (dir, jail) = jail();
        assert!(jail.write_file("missing/file.txt", b"data").is_err());
        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".phoenix-write-")
            })
            .collect();
        assert!(leftovers.is_empty());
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

    #[test]
    fn directory_listing_is_naturally_sorted_with_directories_first() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("listing/folder")).unwrap();
        std::fs::write(dir.path().join("listing/file2.txt"), "").unwrap();
        std::fs::write(dir.path().join("listing/file10.txt"), "").unwrap();
        std::fs::write(dir.path().join("listing/file1.txt"), "").unwrap();
        let jail = PathJail::single(dir.path()).unwrap();
        let (entries, truncated) = jail.list_dir_bounded("listing", 10).unwrap();
        let names = entries
            .iter()
            .map(|(name, _)| name.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert_eq!(names, ["folder", "file1.txt", "file2.txt", "file10.txt"]);
        assert!(!truncated);
    }

    #[test]
    fn natural_comparison_orders_numbers_by_value() {
        let mut names = vec!["17", "170", "18", "3", "20", "171", "9"];
        names.sort_by(|left, right| natural_cmp(left, right));
        assert_eq!(names, ["3", "9", "17", "18", "20", "170", "171"]);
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
