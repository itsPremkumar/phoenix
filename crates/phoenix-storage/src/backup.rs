//! Backup and restore of the whole local database.
//!
//! The memory subsystem has its own document-level backup
//! (`phoenix memory backup`), but an operator who is moving an installation, or
//! recovering from a bad migration, needs the *whole* database: the threads, the runs,
//! the approvals, the workforce, everything.
//!
//! The backup is a SQLite snapshot taken with `VACUUM INTO`, which produces a
//! consistent copy even while the database is open in WAL mode and being written to.
//! A file copy of a WAL database is not a backup: it can miss the commits that live
//! in the `-wal` sidecar.
//!
//! The snapshot is written next to a manifest that records the schema version, the
//! byte count and a SHA-256 of the snapshot, so a truncated or edited backup is
//! detected rather than restored.

use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// The manifest written next to a database backup.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupManifest {
    /// The format version of the manifest.
    pub version: u32,
    /// The name of the snapshot file next to the manifest.
    pub snapshot: String,
    /// The highest migration the database had been brought to.
    pub schema_version: i64,
    /// The size of the snapshot, in bytes.
    pub bytes: u64,
    /// The SHA-256 of the snapshot.
    pub checksum: String,
    /// When the backup was taken.
    pub created_at: String,
}

/// The name of the manifest file.
pub const MANIFEST_NAME: &str = "manifest.json";

/// The version of the backup manifest format.
pub const MANIFEST_VERSION: u32 = 1;

/// Take a consistent snapshot of a database.
///
/// The snapshot is written to `<target>.db` and the manifest to `<target>.json`.
pub async fn backup_database(source: &Path, target: &Path) -> Result<BackupManifest> {
    if !source.exists() {
        return Err(PhoenixError::Invalid(format!(
            "the database `{}` does not exist",
            source.display()
        )));
    }
    if let Some(parent) = target.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(|error| PhoenixError::Io(std::io::Error::other(error.to_string())))?;
    }
    let snapshot = snapshot_path(target);
    // `VACUUM INTO` refuses to overwrite, so a stale snapshot is removed first.
    let _ = std::fs::remove_file(&snapshot);

    let store = crate::store::Store::new(source)
        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
    let snapshot_for_query = snapshot.clone();
    let schema_version = store
        .schema_version()
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
    store
        .vacuum_into(&snapshot_for_query)
        .await
        .map_err(|error| PhoenixError::Storage(error.to_string()))?;

    let bytes = std::fs::metadata(&snapshot)
        .map_err(|error| PhoenixError::Io(std::io::Error::other(error.to_string())))?
        .len();
    let checksum = checksum_of(&snapshot)?;
    let manifest = BackupManifest {
        version: MANIFEST_VERSION,
        snapshot: snapshot
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| snapshot.to_string_lossy().to_string()),
        schema_version,
        bytes,
        checksum,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    let manifest_path = manifest_path(target);
    std::fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&manifest)
            .map_err(|error| PhoenixError::Internal(error.to_string()))?,
    )
    .map_err(|error| PhoenixError::Io(std::io::Error::other(error.to_string())))?;
    Ok(manifest)
}

/// Restore a database from a backup.
///
/// The manifest is verified first: a backup whose snapshot does not match its
/// checksum is refused rather than restored. The snapshot is put in place and the
/// database's write-ahead sidecars are removed, because a stale `-wal` from the
/// replaced database would corrupt the restored one.
pub fn restore_database(backup: &Path, target: &Path) -> Result<BackupManifest> {
    let manifest_file = manifest_path(backup);
    let raw = std::fs::read_to_string(&manifest_file).map_err(|error| {
        PhoenixError::Io(std::io::Error::other(format!(
            "cannot read the backup manifest `{}`: {error}",
            manifest_file.display()
        )))
    })?;
    let manifest: BackupManifest = serde_json::from_str(&raw).map_err(|error| {
        PhoenixError::Invalid(format!("the backup manifest is unreadable: {error}"))
    })?;
    if manifest.version > MANIFEST_VERSION {
        return Err(PhoenixError::Invalid(format!(
            "the backup was written by a newer version of Phoenix (manifest {}, this build reads {})",
            manifest.version, MANIFEST_VERSION
        )));
    }
    // The snapshot is resolved against the *manifest's* directory, not against the
    // backup target: the target is a name, and the snapshot may sit beside it.
    let manifest_dir = manifest_file
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let snapshot = manifest_dir.join(&manifest.snapshot);
    if !snapshot.exists() {
        return Err(PhoenixError::Invalid(format!(
            "the backup snapshot `{}` is missing",
            snapshot.display()
        )));
    }
    let checksum = checksum_of(&snapshot)?;
    if checksum != manifest.checksum {
        return Err(PhoenixError::Invalid(
            "the backup snapshot does not match its manifest checksum; it is truncated or edited"
                .into(),
        ));
    }
    if let Some(parent) = target.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(|error| PhoenixError::Io(std::io::Error::other(error.to_string())))?;
    }
    // The write-ahead sidecar belongs to the database being replaced. Leaving it
    // behind would apply the old database's commits to the restored one.
    for sidecar in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(sidecar_path(target, sidecar));
    }
    std::fs::copy(&snapshot, target).map_err(|error| {
        PhoenixError::Io(std::io::Error::other(format!(
            "cannot write the restored database `{}`: {error}",
            target.display()
        )))
    })?;
    Ok(manifest)
}

/// The path of the snapshot next to a backup.
pub fn snapshot_path(target: &Path) -> PathBuf {
    let mut name = target
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "phoenix-backup".to_string());
    name.push_str(".db");
    target.with_file_name(name)
}

/// The path of the manifest next to a backup.
pub fn manifest_path(target: &Path) -> PathBuf {
    let mut name = target
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "phoenix-backup".to_string());
    name.push_str(".json");
    target.with_file_name(name)
}

/// The path of a SQLite sidecar file.
fn sidecar_path(target: &Path, suffix: &str) -> PathBuf {
    let mut name = target
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "phoenix".to_string());
    name.push_str(suffix);
    target.with_file_name(name)
}

/// The SHA-256 of a file.
fn checksum_of(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path)
        .map_err(|error| PhoenixError::Io(std::io::Error::other(error.to_string())))?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Ok(format!("{:x}", hasher.finalize()))
}
