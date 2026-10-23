//! Backup and restore for the SurrealDB datastore.
//!
//! Phoenix's SQLite backup is a `VACUUM INTO` snapshot beside a checksummed
//! manifest, and the restore refuses a snapshot whose digest does not match its
//! manifest. The same contract is kept here, with SurrealDB's own export format.
//!
//! An export is a stream of bytes: SurrealDB's own dump, which carries the schema,
//! the records, the indexes and the changefeed positions. It is written to a file
//! beside a manifest that records its SHA-256, and the restore verifies the digest
//! before it writes anything.
//!
//! A restore never writes over a live datastore in place. The caller supplies the
//! target, and the engine is opened against it, so a failed restore leaves the
//! original untouched.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::config::{SurrealConfig, SurrealEndpoint};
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

/// The name of the exported data inside a backup directory.
pub const SNAPSHOT_NAME: &str = "phoenix.surreal.dump";
/// The name of the manifest inside a backup directory.
pub const MANIFEST_NAME: &str = "phoenix.surreal.manifest";

/// Write a backup of `engine` into `directory`.
///
/// The engine must be a local or remote datastore, not an in-memory one: there is
/// nothing to export from memory.
pub async fn write_backup(engine: &SurrealEngine, directory: &Path) -> SurrealResult<Backup> {
    std::fs::create_dir_all(directory).map_err(|error| {
        SurrealError::Backup(format!("cannot create the backup directory: {error}"))
    })?;

    let snapshot = directory.join(SNAPSHOT_NAME);
    let manifest = directory.join(MANIFEST_NAME);

    // The export writes the file itself, so the digest is taken over the file that
    // was actually written rather than over a stream that might have been cut short.
    engine
        .db()
        .export(&snapshot)
        .await
        .map_err(|error| SurrealError::Backup(format!("cannot export the database: {error}")))?;

    let data = std::fs::read(&snapshot)
        .map_err(|error| SurrealError::Backup(format!("cannot read the snapshot: {error}")))?;
    let bytes = data.len() as u64;
    let digest = format!("{:x}", Sha256::digest(&data));

    std::fs::write(
        &manifest,
        format!("snapshot={SNAPSHOT_NAME}\ndigest={digest}\nbytes={bytes}\n"),
    )
    .map_err(|error| SurrealError::Backup(format!("cannot write the manifest: {error}")))?;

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

    let text = std::fs::read_to_string(&manifest)
        .map_err(|error| SurrealError::Backup(format!("cannot read the manifest: {error}")))?;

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

    if snapshot_name.as_deref() != Some(SNAPSHOT_NAME) {
        return Err(SurrealError::Backup(format!(
            "the manifest must name the expected snapshot {SNAPSHOT_NAME}"
        )));
    }

    let expected = digest
        .ok_or_else(|| SurrealError::Backup("the manifest does not name a digest".to_string()))?;

    let data = std::fs::read(&snapshot)
        .map_err(|error| SurrealError::Backup(format!("cannot read the snapshot: {error}")))?;
    let actual_bytes = data.len() as u64;
    let expected_bytes = bytes.ok_or_else(|| {
        SurrealError::Backup("the manifest does not name a byte count".to_string())
    })?;
    if actual_bytes != expected_bytes {
        return Err(SurrealError::Backup(format!(
            "the snapshot size does not match its manifest (expected {expected_bytes}, found {actual_bytes})"
        )));
    }
    let actual = format!("{:x}", Sha256::digest(&data));
    if actual != expected {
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
/// The target must not be the live datastore. A restore writes into a directory the
/// caller names, and the caller then points Phoenix at it.
pub async fn restore_backup(
    directory: &Path,
    target: &SurrealConfig,
) -> SurrealResult<SurrealEngine> {
    let backup = verify_backup(directory)?;

    let endpoint = match &target.endpoint {
        SurrealEndpoint::Memory => {
            return Err(SurrealError::Backup(
                "a restore cannot target an in-memory datastore".to_string(),
            ));
        }
        other => other.clone(),
    };

    let engine = SurrealEngine::open_uninitialized(&SurrealConfig {
        endpoint,
        ..target.clone()
    })
    .await?;

    engine
        .db()
        .import(&backup.snapshot)
        .await
        .map_err(|error| SurrealError::Backup(format!("cannot import the snapshot: {error}")))?;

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
}
