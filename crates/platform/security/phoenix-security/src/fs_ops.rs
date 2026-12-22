use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt, OpenOptionsSyncExt};
use cap_std::fs::{Dir, OpenOptions};

use crate::path::{ensure_regular_single_link, io_error, natural_cmp, JailError, PathJail};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CopyLimits {
    pub depth: usize,
    pub entries: usize,
    pub bytes: u64,
}

impl Default for CopyLimits {
    fn default() -> Self {
        Self {
            depth: 64,
            entries: 10_000,
            bytes: 64 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CopyReport {
    pub files: usize,
    pub directories: usize,
    pub bytes: u64,
}

impl PathJail {
    /// Create `requested` and every missing parent directory inside the jail.
    ///
    /// Returns `true` when at least one directory was created.
    ///
    /// # Errors
    ///
    /// Returns [`JailError`] when the path escapes the jail, names a symlink
    /// or a non-directory, or a filesystem operation fails.
    pub fn create_dir_all(&self, requested: impl AsRef<Path>) -> Result<bool, JailError> {
        let (directory, relative) = self.capability_path(requested.as_ref())?;
        let display = requested.as_ref().display().to_string();
        if relative == Path::new(".") || relative.as_os_str().is_empty() {
            return Ok(false);
        }

        let mut current = directory
            .try_clone()
            .map_err(|error| io_error(display.clone(), &error))?;
        let mut current_relative = PathBuf::new();
        let mut created = false;

        for component in relative.components() {
            let Component::Normal(name) = component else {
                return Err(JailError::Escape(display));
            };
            current_relative.push(name);
            let label = current_relative.display().to_string();

            match current.create_dir(name) {
                Ok(()) => created = true,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(io_error(label, &error)),
            }

            let metadata = current
                .symlink_metadata(name)
                .map_err(|error| io_error(label.clone(), &error))?;
            if metadata.file_type().is_symlink() {
                return Err(JailError::FinalSymlink(label));
            }
            if !metadata.is_dir() {
                return Err(JailError::NotDirectory(label));
            }
            current = current
                .open_dir_nofollow(name)
                .map_err(|error| io_error(label, &error))?;
        }

        Ok(created)
    }

    /// Copy a file or directory tree inside the jail, enforcing `limits`.
    ///
    /// # Errors
    ///
    /// Returns [`JailError`] when either path escapes the jail, the
    /// destination exists, the source type is unsupported, a copy limit is
    /// exceeded, or a filesystem operation fails.
    pub fn copy(
        &self,
        source: impl AsRef<Path>,
        destination: impl AsRef<Path>,
        limits: CopyLimits,
    ) -> Result<CopyReport, JailError> {
        let source = source.as_ref();
        let destination = destination.as_ref();
        let (source_root, source_rel) = self.capability_path(source)?;
        let (destination_root, destination_rel) = self.capability_path(destination)?;

        let source_label = source.display().to_string();
        let destination_label = destination.display().to_string();
        if source_rel == Path::new(".") || source_rel.as_os_str().is_empty() {
            return Err(JailError::UnsupportedFileType(source_label));
        }
        if destination_rel == Path::new(".") || destination_rel.as_os_str().is_empty() {
            return Err(JailError::AlreadyExists(destination_label));
        }

        match destination_root.symlink_metadata(&destination_rel) {
            Ok(_) => return Err(JailError::AlreadyExists(destination_label)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(io_error(destination_label, &error)),
        }

        let source_metadata = source_root
            .symlink_metadata(&source_rel)
            .map_err(|error| io_error(source_label.clone(), &error))?;
        if source_metadata.file_type().is_symlink() {
            return Err(JailError::FinalSymlink(source_label));
        }

        if source_metadata.is_dir() {
            let source_absolute = self.resolve_existing(source)?;
            let destination_absolute = self.resolve_for_write(destination)?;
            if destination_absolute.starts_with(&source_absolute) {
                return Err(JailError::CopyIntoItself(destination_label));
            }
        }

        let parent = destination_rel
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let parent_metadata = destination_root
            .symlink_metadata(parent)
            .map_err(|error| io_error(destination_label.clone(), &error))?;
        if parent_metadata.file_type().is_symlink() {
            return Err(JailError::FinalSymlink(destination_label));
        }
        if !parent_metadata.is_dir() {
            return Err(JailError::NotDirectory(destination_label));
        }

        let mut state = CopyState {
            limits,
            report: CopyReport::default(),
            created: Vec::new(),
        };
        let paths = CopyPaths {
            source_parent: &source_root,
            source_name: &source_rel,
            source_label: Path::new(&source_label),
            destination_parent: &destination_root,
            destination_name: &destination_rel,
            destination_label: Path::new(&destination_label),
        };
        let result = copy_entry(paths, 0, &mut state);

        if result.is_err() {
            state.remove_created();
        }

        result.map(|()| state.report)
    }
}

struct CreatedEntry {
    parent: Arc<Dir>,
    name: PathBuf,
    directory: bool,
}

struct CopyState {
    limits: CopyLimits,
    report: CopyReport,
    created: Vec<CreatedEntry>,
}

impl CopyState {
    fn count_entry(&mut self, path: &Path) -> Result<(), JailError> {
        let entries = self.report.files.saturating_add(self.report.directories);
        if entries >= self.limits.entries {
            return Err(JailError::CopyLimit {
                kind: "entries",
                limit: u64::try_from(self.limits.entries).unwrap_or(u64::MAX),
                path: path.display().to_string(),
            });
        }
        Ok(())
    }

    fn reserve_bytes(&mut self, bytes: u64, path: &Path) -> Result<(), JailError> {
        if bytes > self.limits.bytes.saturating_sub(self.report.bytes) {
            return Err(JailError::CopyLimit {
                kind: "bytes",
                limit: self.limits.bytes,
                path: path.display().to_string(),
            });
        }
        Ok(())
    }

    fn remove_created(&mut self) {
        for entry in self.created.drain(..).rev() {
            let removed = if entry.directory {
                entry.parent.remove_dir(&entry.name)
            } else {
                entry.parent.remove_file(&entry.name)
            };
            if let Err(error) = removed {
                tracing::warn!(
                    path = %entry.name.display(),
                    %error,
                    "could not remove a partially copied entry"
                );
            }
        }
    }
}

/// One entry being copied: both sides of the tree walk plus the user-facing
/// labels used in error messages.
#[derive(Clone, Copy)]
struct CopyPaths<'a> {
    source_parent: &'a Dir,
    source_name: &'a Path,
    source_label: &'a Path,
    destination_parent: &'a Arc<Dir>,
    destination_name: &'a Path,
    destination_label: &'a Path,
}

fn copy_entry(paths: CopyPaths<'_>, depth: usize, state: &mut CopyState) -> Result<(), JailError> {
    let CopyPaths {
        source_parent,
        source_name,
        source_label,
        destination_parent,
        destination_name,
        destination_label,
    } = paths;
    let metadata = source_parent
        .symlink_metadata(source_name)
        .map_err(|error| io_error(source_label.display().to_string(), &error))?;
    if metadata.file_type().is_symlink() {
        return Err(JailError::FinalSymlink(source_label.display().to_string()));
    }

    if metadata.is_dir() {
        if depth > state.limits.depth {
            return Err(JailError::CopyLimit {
                kind: "depth",
                limit: u64::try_from(state.limits.depth).unwrap_or(u64::MAX),
                path: source_label.display().to_string(),
            });
        }
        state.count_entry(source_label)?;
        destination_parent
            .create_dir(destination_name)
            .map_err(|error| io_error(destination_label.display().to_string(), &error))?;
        state.created.push(CreatedEntry {
            parent: destination_parent.clone(),
            name: destination_name.to_path_buf(),
            directory: true,
        });
        state.report.directories += 1;

        let source_directory = source_parent
            .open_dir_nofollow(source_name)
            .map_err(|error| io_error(source_label.display().to_string(), &error))?;
        let destination_directory = destination_parent
            .open_dir_nofollow(destination_name)
            .map_err(|error| io_error(destination_label.display().to_string(), &error))?;
        let source_directory = Arc::new(source_directory);
        let destination_directory = Arc::new(destination_directory);

        let mut names = Vec::new();
        let entries = source_directory
            .read_dir(".")
            .map_err(|error| io_error(source_label.display().to_string(), &error))?;
        for entry in entries {
            let entry =
                entry.map_err(|error| io_error(source_label.display().to_string(), &error))?;
            names.push(entry.file_name());
        }
        names.sort_by(|left, right| natural_cmp(&left.to_string_lossy(), &right.to_string_lossy()));

        for name in names {
            copy_entry(
                CopyPaths {
                    source_parent: &source_directory,
                    source_name: Path::new(&name),
                    source_label: &source_label.join(&name),
                    destination_parent: &destination_directory,
                    destination_name: Path::new(&name),
                    destination_label: &destination_label.join(&name),
                },
                depth + 1,
                state,
            )?;
        }

        destination_parent
            .set_permissions(destination_name, metadata.permissions())
            .map_err(|error| io_error(destination_label.display().to_string(), &error))?;
        return Ok(());
    }

    if !metadata.is_file() {
        return Err(JailError::UnsupportedFileType(
            source_label.display().to_string(),
        ));
    }

    ensure_regular_single_link(&metadata, source_label.to_string_lossy().as_ref())?;
    let bytes = metadata.len();
    state.count_entry(source_label)?;
    state.reserve_bytes(bytes, source_label)?;
    state.report.files += 1;
    copy_file(paths, bytes, metadata.permissions(), state)?;
    state.report.bytes += bytes;
    Ok(())
}

fn copy_file(
    paths: CopyPaths<'_>,
    expected_bytes: u64,
    permissions: cap_std::fs::Permissions,
    state: &mut CopyState,
) -> Result<(), JailError> {
    let CopyPaths {
        source_parent,
        source_name,
        source_label,
        destination_parent,
        destination_name,
        destination_label,
    } = paths;
    let mut read_options = OpenOptions::new();
    read_options
        .read(true)
        .follow(FollowSymlinks::No)
        .nonblock(true);
    let source = source_parent
        .open_with(source_name, &read_options)
        .map_err(|error| io_error(source_label.display().to_string(), &error))?;
    let metadata = source
        .metadata()
        .map_err(|error| io_error(source_label.display().to_string(), &error))?;
    ensure_regular_single_link(&metadata, source_label.to_string_lossy().as_ref())?;
    if metadata.len() != expected_bytes {
        return Err(io_error(
            source_label.display().to_string(),
            &std::io::Error::other("source changed while it was being copied"),
        ));
    }

    let mut write_options = OpenOptions::new();
    write_options
        .write(true)
        .create_new(true)
        .follow(FollowSymlinks::No)
        .nonblock(true);
    let mut destination = destination_parent
        .open_with(destination_name, &write_options)
        .map_err(|error| io_error(destination_label.display().to_string(), &error))?;
    state.created.push(CreatedEntry {
        parent: destination_parent.clone(),
        name: destination_name.to_path_buf(),
        directory: false,
    });

    let mut remaining = expected_bytes;
    let mut buffer = vec![0u8; 64 * 1024].into_boxed_slice();
    let mut source = source.take(expected_bytes);
    while remaining > 0 {
        let read = source
            .read(&mut buffer)
            .map_err(|error| io_error(source_label.display().to_string(), &error))?;
        if read == 0 {
            return Err(io_error(
                source_label.display().to_string(),
                &std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "source shrank while it was being copied",
                ),
            ));
        }
        let Some(chunk) = buffer.get(..read) else {
            return Err(io_error(
                source_label.display().to_string(),
                &std::io::Error::other("the source returned more bytes than the buffer holds"),
            ));
        };
        destination
            .write_all(chunk)
            .map_err(|error| io_error(destination_label.display().to_string(), &error))?;
        remaining = remaining.saturating_sub(u64::try_from(read).unwrap_or(u64::MAX));
    }

    destination
        .flush()
        .map_err(|error| io_error(destination_label.display().to_string(), &error))?;
    destination
        .set_permissions(permissions)
        .map_err(|error| io_error(destination_label.display().to_string(), &error))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jail() -> (tempfile::TempDir, PathJail) {
        let dir = tempfile::tempdir().unwrap();
        let jail = PathJail::single(dir.path()).unwrap();
        (dir, jail)
    }

    #[test]
    fn creates_nested_directories_and_is_idempotent() {
        let (dir, jail) = jail();
        assert!(jail.create_dir_all("one/two/three").unwrap());
        assert!(dir.path().join("one/two/three").is_dir());
        assert!(!jail.create_dir_all("one/two/three").unwrap());
        assert!(!jail.create_dir_all("one").unwrap());
    }

    #[test]
    fn directory_creation_refuses_to_replace_a_file() {
        let (dir, jail) = jail();
        std::fs::write(dir.path().join("occupied"), "not a directory").unwrap();
        assert!(matches!(
            jail.create_dir_all("occupied/child"),
            Err(JailError::NotDirectory(_))
        ));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("occupied")).unwrap(),
            "not a directory"
        );
    }

    #[test]
    fn copies_files_and_nested_directories_with_bounded_metadata() {
        let (dir, jail) = jail();
        std::fs::create_dir_all(dir.path().join("source/nested/empty")).unwrap();
        std::fs::write(dir.path().join("source/nested/file.txt"), b"hello").unwrap();

        let report = jail
            .copy("source", "destination", CopyLimits::default())
            .unwrap();
        assert_eq!(report.files, 1);
        assert_eq!(report.directories, 3);
        assert_eq!(report.bytes, 5);
        assert_eq!(
            std::fs::read(dir.path().join("destination/nested/file.txt")).unwrap(),
            b"hello"
        );
        assert!(dir.path().join("destination/nested/empty").is_dir());
    }

    #[test]
    fn copy_never_clobbers_an_existing_destination() {
        let (dir, jail) = jail();
        std::fs::write(dir.path().join("source.txt"), "source").unwrap();
        std::fs::write(dir.path().join("destination.txt"), "keep").unwrap();
        assert!(matches!(
            jail.copy("source.txt", "destination.txt", CopyLimits::default()),
            Err(JailError::AlreadyExists(_))
        ));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("destination.txt")).unwrap(),
            "keep"
        );
    }

    #[test]
    fn copy_refuses_to_descend_into_itself() {
        let (dir, jail) = jail();
        std::fs::create_dir(dir.path().join("source")).unwrap();
        assert!(matches!(
            jail.copy("source", "source/inside", CopyLimits::default()),
            Err(JailError::CopyIntoItself(_))
        ));
        assert!(!dir.path().join("source/inside").exists());
    }

    #[test]
    fn copy_limits_are_enforced_and_leave_no_partial_destination() {
        let (dir, jail) = jail();
        std::fs::write(dir.path().join("source.txt"), b"0123456789").unwrap();
        let limits = CopyLimits {
            bytes: 4,
            ..CopyLimits::default()
        };
        assert!(matches!(
            jail.copy("source.txt", "destination.txt", limits),
            Err(JailError::CopyLimit { kind: "bytes", .. })
        ));
        assert!(!dir.path().join("destination.txt").exists());
    }

    #[test]
    fn a_failed_tree_copy_removes_only_the_entries_it_created() {
        let (dir, jail) = jail();
        std::fs::create_dir_all(dir.path().join("source/nested")).unwrap();
        std::fs::write(dir.path().join("source/nested/first.txt"), b"0123456789").unwrap();
        std::fs::write(dir.path().join("source/nested/second.txt"), b"0123456789").unwrap();
        std::fs::create_dir(dir.path().join("keep")).unwrap();
        std::fs::write(dir.path().join("keep/other.txt"), "other").unwrap();

        let limits = CopyLimits {
            bytes: 15,
            ..CopyLimits::default()
        };
        assert!(matches!(
            jail.copy("source", "destination", limits),
            Err(JailError::CopyLimit { kind: "bytes", .. })
        ));
        assert!(!dir.path().join("destination").exists());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("keep/other.txt")).unwrap(),
            "other"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_carries_the_source_mode_to_the_copy() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, jail) = jail();
        std::fs::write(dir.path().join("source.txt"), "content").unwrap();
        std::fs::set_permissions(
            dir.path().join("source.txt"),
            std::fs::Permissions::from_mode(0o640),
        )
        .unwrap();
        jail.copy("source.txt", "destination.txt", CopyLimits::default())
            .unwrap();
        assert_eq!(
            std::fs::metadata(dir.path().join("destination.txt"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o640
        );
    }

    #[test]
    fn copy_requires_the_destination_parent_to_exist() {
        let (dir, jail) = jail();
        std::fs::write(dir.path().join("source.txt"), "source").unwrap();
        assert!(jail
            .copy(
                "source.txt",
                "missing/destination.txt",
                CopyLimits::default()
            )
            .is_err());
        assert!(!dir.path().join("missing").exists());
    }

    #[cfg(unix)]
    #[test]
    fn copy_rejects_symlinks_and_hard_links() {
        let (dir, jail) = jail();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "outside").unwrap();
        std::fs::create_dir(dir.path().join("source")).unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("secret.txt"),
            dir.path().join("source/link.txt"),
        )
        .unwrap();
        assert!(matches!(
            jail.copy("source", "destination", CopyLimits::default()),
            Err(JailError::FinalSymlink(_))
        ));
        assert!(!dir.path().join("destination").exists());

        std::fs::remove_file(dir.path().join("source/link.txt")).unwrap();
        std::fs::hard_link(
            outside.path().join("secret.txt"),
            dir.path().join("source/hard.txt"),
        )
        .unwrap();
        assert!(matches!(
            jail.copy("source", "destination", CopyLimits::default()),
            Err(JailError::HardLinkedFile(_))
        ));
        assert!(!dir.path().join("destination").exists());
    }

    #[test]
    fn copy_rejects_a_root_or_an_absolute_escape() {
        let (_dir, jail) = jail();
        assert!(jail
            .copy(".", "destination", CopyLimits::default())
            .is_err());
        let outside = if cfg!(windows) {
            "C:/Windows/win.ini"
        } else {
            "/etc/passwd"
        };
        assert!(jail
            .copy(outside, "destination", CopyLimits::default())
            .is_err());
    }
}
