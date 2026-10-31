//! Backup and restore for the SurrealDB datastore.
//!
//! An export is a stream of bytes: SurrealDB's own dump, which carries the schema,
//! records and index definitions. It is written to a file
//! beside a manifest that records its SHA-256, and the restore verifies the digest
//! before it writes anything.
//!
//! A restore never writes over a live datastore in place. The caller supplies the
//! target, and the engine is opened against it, so a failed restore leaves the
//! original untouched.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::config::SurrealConfig;
use crate::engine::SurrealEngine;
use crate::error::{SurrealError, SurrealResult};

/// What a backup directory holds.
#[derive(Debug, Clone)]
pub struct Backup {
    /// The exported data.
    pub snapshot: PathBuf,
    /// The manifest beside it.
    pub manifest: PathBuf,
    /// The digest of the snapshot.
    pub digest: String,
    /// How many bytes the snapshot holds.
    pub bytes: u64,
}

/// Versioned metadata written beside every SurrealDB export.
///
/// Keep this independent of SurrealDB's dump format: it lets Phoenix validate
/// snapshots before importing them and gives operators enough information to
/// identify which local database produced a backup.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BackupManifest {
    /// Manifest format version. A newer version is refused by older binaries.
    pub version: u32,
    /// Snapshot filename, constrained to the expected file in this directory.
    pub snapshot: String,
    /// Surreal namespace and database selected when the dump was created.
    pub namespace: String,
    pub database: String,
    /// Phoenix schema revision at backup time.
    pub schema_revision: u32,
    /// Snapshot size and SHA-256 digest.
    pub bytes: u64,
    pub checksum: String,
    /// RFC 3339 UTC timestamp.
    pub created_at: String,
}

/// Current Phoenix backup-manifest format.
pub const MANIFEST_VERSION: u32 = 1;

/// The name of the exported data inside a backup directory.
pub const SNAPSHOT_NAME: &str = "phoenix.surreal.dump";
/// The name of the manifest inside a backup directory.
pub const MANIFEST_NAME: &str = "phoenix.surreal.manifest";

const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
const HASH_BUFFER_BYTES: usize = 64 * 1024;

/// Hash the actual file with a fixed memory budget, including a concurrent-edit check.
fn hash_snapshot(path: &Path) -> SurrealResult<(u64, String)> {
    let metadata = std::fs::symlink_metadata(path)
        .map_err(|error| SurrealError::Backup(format!("cannot inspect the snapshot: {error}")))?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(SurrealError::Backup(
            "the snapshot must be a regular file, not a link".into(),
        ));
    }
    let mut file = File::open(path)
        .map_err(|error| SurrealError::Backup(format!("cannot read the snapshot: {error}")))?;
    let before = file.metadata().map_err(|error| {
        SurrealError::Backup(format!("cannot inspect the opened snapshot: {error}"))
    })?;
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; HASH_BUFFER_BYTES];
    let mut bytes = 0_u64;
    loop {
        let count = file
            .read(&mut buffer)
            .map_err(|error| SurrealError::Backup(format!("cannot hash the snapshot: {error}")))?;
        if count == 0 {
            break;
        }
        bytes = bytes
            .checked_add(count as u64)
            .ok_or_else(|| SurrealError::Backup("snapshot byte count overflowed".into()))?;
        digest.update(&buffer[..count]);
    }
    let after = file
        .metadata()
        .map_err(|error| SurrealError::Backup(format!("cannot reinspect the snapshot: {error}")))?;
    if before.len() != bytes
        || after.len() != bytes
        || before.modified().ok() != after.modified().ok()
    {
        return Err(SurrealError::Backup(
            "the snapshot changed while it was being verified".into(),
        ));
    }
    Ok((bytes, format!("{:x}", digest.finalize())))
}

/// Write a backup of `engine` into `directory`.
///
/// The directory must not already exist. Incomplete exports stay isolated and
/// have no published manifest; existing backups are never overwritten.
pub async fn write_backup(engine: &SurrealEngine, directory: &Path) -> SurrealResult<Backup> {
    if let Some(parent) = directory.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|error| {
            SurrealError::Backup(format!("cannot create the backup parent: {error}"))
        })?;
    }
    std::fs::create_dir(directory).map_err(|error| {
        SurrealError::Backup(format!(
            "backup requires a new, nonexistent directory: {error}"
        ))
    })?;

    let snapshot = directory.join(SNAPSHOT_NAME);
    let manifest = directory.join(MANIFEST_NAME);
    let partial_snapshot = directory.join(format!("{SNAPSHOT_NAME}.partial"));
    let partial_manifest = directory.join(format!("{MANIFEST_NAME}.partial"));

    // The export writes the file itself, so the digest is taken over the file that
    // was actually written rather than over a stream that might have been cut short.
    engine
        .db()
        .export(&partial_snapshot)
        .await
        .map_err(|error| SurrealError::Backup(format!("cannot export the database: {error}")))?;

    let hash_path = partial_snapshot.clone();
    let (bytes, digest) = tokio::task::spawn_blocking(move || {
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(&hash_path)
            .and_then(|file| file.sync_all())
            .map_err(|error| SurrealError::Backup(format!("cannot flush the snapshot: {error}")))?;
        hash_snapshot(&hash_path)
    })
    .await
    .map_err(|error| SurrealError::Backup(format!("snapshot verifier stopped: {error}")))??;

    let backup_manifest = BackupManifest {
        version: MANIFEST_VERSION,
        snapshot: SNAPSHOT_NAME.to_string(),
        namespace: engine.namespace().to_string(),
        database: engine.database().to_string(),
        schema_revision: crate::schema::SCHEMA_REVISION,
        bytes,
        checksum: digest.clone(),
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    let encoded = serde_json::to_vec_pretty(&backup_manifest)
        .map_err(|error| SurrealError::Backup(format!("cannot encode the manifest: {error}")))?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&partial_manifest)
        .map_err(|error| SurrealError::Backup(format!("cannot create the manifest: {error}")))?;
    file.write_all(&encoded)
        .and_then(|()| file.sync_all())
        .map_err(|error| SurrealError::Backup(format!("cannot flush the manifest: {error}")))?;
    drop(file);
    std::fs::rename(&partial_snapshot, &snapshot)
        .map_err(|error| SurrealError::Backup(format!("cannot publish the snapshot: {error}")))?;
    // Publish this last: without the manifest the directory is not a valid backup.
    std::fs::rename(&partial_manifest, &manifest)
        .map_err(|error| SurrealError::Backup(format!("cannot publish the manifest: {error}")))?;

    Ok(Backup {
        snapshot,
        manifest,
        digest,
        bytes,
    })
}

/// Read a backup's manifest and check the snapshot against it.
///
/// A snapshot whose digest does not match its manifest is refused. The manifest
/// carries the digest of the snapshot, so a truncated or edited file is caught
/// before it is imported.
pub fn verify_backup(directory: &Path) -> SurrealResult<Backup> {
    let manifest = directory.join(MANIFEST_NAME);
    let snapshot = directory.join(SNAPSHOT_NAME);

    let mut text = String::new();
    File::open(&manifest)
        .map_err(|error| SurrealError::Backup(format!("cannot read the manifest: {error}")))?
        .take(MAX_MANIFEST_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|error| SurrealError::Backup(format!("cannot decode the manifest: {error}")))?;
    if text.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(SurrealError::Backup(
            "backup manifest exceeds the 64 KiB limit".into(),
        ));
    }
    let parsed = if text.trim_start().starts_with('{') {
        let parsed: BackupManifest = serde_json::from_str(&text)
            .map_err(|error| SurrealError::Backup(format!("the manifest is invalid: {error}")))?;
        if parsed.version > MANIFEST_VERSION {
            return Err(SurrealError::Backup(format!(
                "the backup manifest version {} is newer than this Phoenix build supports ({MANIFEST_VERSION})",
                parsed.version
            )));
        }
        if parsed.version != MANIFEST_VERSION {
            return Err(SurrealError::Backup(format!(
                "the backup manifest version {} is not supported by this Phoenix build ({MANIFEST_VERSION})",
                parsed.version
            )));
        }
        if parsed.namespace.trim().is_empty() || parsed.database.trim().is_empty() {
            return Err(SurrealError::Backup(
                "the manifest namespace and database must not be empty".to_string(),
            ));
        }
        if parsed.schema_revision > crate::schema::SCHEMA_REVISION {
            return Err(SurrealError::Backup(format!(
                "the backup requires SurrealDB schema revision {}, newer than this Phoenix build supports ({})",
                parsed.schema_revision,
                crate::schema::SCHEMA_REVISION
            )));
        }
        if chrono::DateTime::parse_from_rfc3339(&parsed.created_at).is_err() {
            return Err(SurrealError::Backup(
                "the manifest creation time is not valid RFC 3339".to_string(),
            ));
        }
        (parsed.snapshot, parsed.checksum, parsed.bytes)
    } else {
        // Read the original alpha manifest format so backups created before the
        // versioned manifest upgrade remain restorable.
        let mut snapshot_name = None;
        let mut digest = None;
        let mut bytes = None;
        for line in text.lines() {
            if let Some(value) = line.strip_prefix("snapshot=") {
                if snapshot_name.replace(value.trim().to_string()).is_some() {
                    return Err(SurrealError::Backup(
                        "the manifest contains duplicate snapshot entries".to_string(),
                    ));
                }
            }
            if let Some(value) = line.strip_prefix("digest=") {
                if digest.replace(value.trim().to_string()).is_some() {
                    return Err(SurrealError::Backup(
                        "the manifest contains duplicate digest entries".to_string(),
                    ));
                }
            }
            if let Some(value) = line.strip_prefix("bytes=") {
                if bytes
                    .replace(value.trim().parse::<u64>().map_err(|_| {
                        SurrealError::Backup("the manifest byte count is invalid".to_string())
                    })?)
                    .is_some()
                {
                    return Err(SurrealError::Backup(
                        "the manifest contains duplicate byte-count entries".to_string(),
                    ));
                }
            }
        }
        (
            snapshot_name.ok_or_else(|| {
                SurrealError::Backup("the manifest does not name a snapshot".to_string())
            })?,
            digest.ok_or_else(|| {
                SurrealError::Backup("the manifest does not name a digest".to_string())
            })?,
            bytes.ok_or_else(|| {
                SurrealError::Backup("the manifest does not name a byte count".to_string())
            })?,
        )
    };

    if parsed.0 != SNAPSHOT_NAME {
        return Err(SurrealError::Backup(format!(
            "the manifest must name the expected snapshot {SNAPSHOT_NAME}"
        )));
    }

    let expected = parsed.1;
    if expected.len() != 64 || !expected.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(SurrealError::Backup(
            "the manifest checksum must be a SHA-256 hex digest".into(),
        ));
    }
    let (actual_bytes, actual) = hash_snapshot(&snapshot)?;
    let expected_bytes = parsed.2;
    if actual_bytes != expected_bytes {
        return Err(SurrealError::Backup(format!(
            "the snapshot size does not match its manifest (expected {expected_bytes}, found {actual_bytes})"
        )));
    }
    if !actual.eq_ignore_ascii_case(&expected) {
        return Err(SurrealError::Backup(format!(
            "the snapshot does not match its manifest; it is truncated or edited \
             (expected {expected}, found {actual})"
        )));
    }

    Ok(Backup {
        snapshot,
        manifest,
        digest: actual,
        bytes: actual_bytes,
    })
}

/// Restore a backup into a new datastore.
///
/// The target must not exist. Neither live nor empty existing datastores may be
/// overwritten. Validation failures leave the new destination for inspection.
pub async fn restore_backup(
    directory: &Path,
    target: &SurrealConfig,
) -> SurrealResult<SurrealEngine> {
    let directory = directory.to_path_buf();
    let backup = tokio::task::spawn_blocking(move || verify_backup(&directory))
        .await
        .map_err(|error| SurrealError::Backup(format!("backup verifier stopped: {error}")))??;
    let engine = SurrealEngine::create_restore_target(target).await?;

    engine
        .db()
        .import(&backup.snapshot)
        .await
        .map_err(|error| SurrealError::Backup(format!("cannot import the snapshot: {error}")))?;
    // Keep the same handle: dropping and reopening races SurrealKV's asynchronous
    // file-lock release on Windows. Validate before returning a restored engine.
    engine.apply_schema().await?;
    engine.write_marker().await?;
    engine.health_check().await?;
    Ok(engine)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(manifest: &str, data: &[u8]) -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "phoenix-surreal-backup-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir(&directory).expect("create isolated fixture directory");
        std::fs::write(directory.join(SNAPSHOT_NAME), data).expect("write fixture snapshot");
        std::fs::write(directory.join(MANIFEST_NAME), manifest).expect("write fixture manifest");
        directory
    }

    fn remove_fixture(directory: &Path) {
        std::fs::remove_file(directory.join(SNAPSHOT_NAME)).expect("remove fixture snapshot");
        std::fs::remove_file(directory.join(MANIFEST_NAME)).expect("remove fixture manifest");
        std::fs::remove_dir(directory).expect("remove fixture directory");
    }

    #[test]
    fn verification_requires_snapshot_name_and_exact_size() {
        let data = b"surreal snapshot";
        let digest = format!("{:x}", Sha256::digest(data));
        let wrong_name = fixture(
            &format!(
                "snapshot=other.dump\ndigest={digest}\nbytes={}\n",
                data.len()
            ),
            data,
        );
        assert!(verify_backup(&wrong_name).is_err());
        remove_fixture(&wrong_name);

        let wrong_size = fixture(
            &format!(
                "snapshot={SNAPSHOT_NAME}\ndigest={digest}\nbytes={}\n",
                data.len() + 1
            ),
            data,
        );
        assert!(verify_backup(&wrong_size).is_err());
        remove_fixture(&wrong_size);
    }

    #[test]
    fn verification_rejects_a_missing_size_and_duplicate_manifest_fields() {
        let data = b"surreal snapshot";
        let digest = format!("{:x}", Sha256::digest(data));
        let missing_size = fixture(
            &format!("snapshot={SNAPSHOT_NAME}\ndigest={digest}\n"),
            data,
        );
        assert!(verify_backup(&missing_size).is_err());
        remove_fixture(&missing_size);

        let duplicate_digest = fixture(
            &format!(
                "snapshot={SNAPSHOT_NAME}\ndigest={digest}\ndigest={digest}\nbytes={}\n",
                data.len()
            ),
            data,
        );
        assert!(verify_backup(&duplicate_digest).is_err());
        remove_fixture(&duplicate_digest);
    }

    #[test]
    fn versioned_manifest_checks_schema_revision_and_rejects_path_traversal() {
        let data = b"surreal snapshot";
        let checksum = format!("{:x}", Sha256::digest(data));
        let manifest = |snapshot: &str, schema_revision: u32| {
            serde_json::to_string(&BackupManifest {
                version: MANIFEST_VERSION,
                snapshot: snapshot.to_string(),
                namespace: "phoenix".to_string(),
                database: "phoenix".to_string(),
                schema_revision,
                bytes: data.len() as u64,
                checksum: checksum.clone(),
                created_at: chrono::Utc::now().to_rfc3339(),
            })
            .expect("serialize manifest")
        };

        let future_schema = fixture(
            &manifest("phoenix.surreal.dump", crate::schema::SCHEMA_REVISION + 1),
            data,
        );
        assert!(verify_backup(&future_schema).is_err());
        remove_fixture(&future_schema);

        let escaped_snapshot = fixture(&manifest("../phoenix.surreal.dump", 1), data);
        assert!(verify_backup(&escaped_snapshot).is_err());
        remove_fixture(&escaped_snapshot);
    }

    #[test]
    fn versioned_manifest_verifies_and_legacy_alpha_manifest_remains_supported() {
        let data = b"surreal snapshot";
        let digest = format!("{:x}", Sha256::digest(data));
        let current = serde_json::to_string(&BackupManifest {
            version: MANIFEST_VERSION,
            snapshot: SNAPSHOT_NAME.to_string(),
            namespace: "phoenix".to_string(),
            database: "phoenix".to_string(),
            schema_revision: crate::schema::SCHEMA_REVISION,
            bytes: data.len() as u64,
            checksum: digest.clone(),
            created_at: chrono::Utc::now().to_rfc3339(),
        })
        .expect("serialize manifest");
        let current_dir = fixture(&current, data);
        assert!(verify_backup(&current_dir).is_ok());
        remove_fixture(&current_dir);

        let legacy_dir = fixture(
            &format!(
                "snapshot={SNAPSHOT_NAME}\ndigest={digest}\nbytes={}\n",
                data.len()
            ),
            data,
        );
        assert!(verify_backup(&legacy_dir).is_ok());
        remove_fixture(&legacy_dir);
    }

    #[test]
    fn verification_hashes_multiple_chunks_and_rejects_edits() {
        let data = vec![42_u8; HASH_BUFFER_BYTES * 3 + 17];
        let digest = format!("{:x}", Sha256::digest(&data));
        let directory = fixture(
            &format!(
                "snapshot={SNAPSHOT_NAME}\ndigest={digest}\nbytes={}\n",
                data.len()
            ),
            &data,
        );
        let backup = verify_backup(&directory).unwrap();
        assert_eq!(backup.bytes, data.len() as u64);
        assert_eq!(backup.digest, digest);
        let mut changed = data;
        changed[HASH_BUFFER_BYTES + 3] = 99;
        std::fs::write(directory.join(SNAPSHOT_NAME), changed).unwrap();
        assert!(verify_backup(&directory).is_err());
        remove_fixture(&directory);
    }

    #[test]
    fn verification_bounds_manifest_memory() {
        let directory = fixture(&"x".repeat(MAX_MANIFEST_BYTES as usize + 1), b"snapshot");
        assert!(verify_backup(&directory)
            .unwrap_err()
            .to_string()
            .contains("64 KiB"));
        remove_fixture(&directory);
    }

    #[tokio::test]
    async fn restore_refuses_existing_targets_before_open_or_import() {
        let data = b"not a database dump";
        let digest = format!("{:x}", Sha256::digest(data));
        let directory = fixture(
            &format!(
                "snapshot={SNAPSHOT_NAME}\ndigest={digest}\nbytes={}\n",
                data.len()
            ),
            data,
        );
        let target = tempfile::tempdir().unwrap();
        let sentinel = target.path().join("existing-user-data");
        std::fs::write(&sentinel, b"preserve me").unwrap();
        let config = SurrealConfig {
            endpoint: crate::config::SurrealEndpoint::Local {
                path: target.path().to_path_buf(),
            },
            ..SurrealConfig::default()
        };
        assert!(restore_backup(&directory, &config)
            .await
            .err()
            .unwrap()
            .to_string()
            .contains("nonexistent directory"));
        assert_eq!(std::fs::read(&sentinel).unwrap(), b"preserve me");
        assert_eq!(std::fs::read_dir(target.path()).unwrap().count(), 1);
        remove_fixture(&directory);
    }

    #[tokio::test]
    async fn backup_refuses_existing_directories_without_overwriting() {
        let engine = SurrealEngine::open_in_memory().await.unwrap();
        let directory = tempfile::tempdir().unwrap();
        let sentinel = directory.path().join(MANIFEST_NAME);
        std::fs::write(&sentinel, b"existing backup").unwrap();
        assert!(write_backup(&engine, directory.path()).await.is_err());
        assert_eq!(std::fs::read(&sentinel).unwrap(), b"existing backup");
    }
}
