use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::config::{ConnectionTuning, SurrealConfig, SurrealEndpoint};
use crate::engine::SurrealEngine;
use crate::error::{SurrealError, SurrealResult};

/// Per-table row counts captured at export time. Older manifests omit this
/// field; their counts cannot be verified and are reported explicitly rather
/// than treated as an empty datastore.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct BackupRowCounts {
    #[serde(default)]
    pub tables: BTreeMap<String, u64>,
    /// Present in manifests that explicitly recorded counts, even when the
    /// datastore had no tables. Distinguishes "captured zero tables" from a
    /// legacy manifest that carries no counts at all. Older manifests omit it
    /// and deserialize with `false`.
    #[serde(default)]
    pub captured: bool,
}

/// How much data attestation a backup actually carries.
///
/// A versioned manifest without row counts is *unattested*: identity checks
/// still apply, but no row comparison happened. Callers must not present such
/// a restore as verified just because the operation succeeded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowCountAttestation {
    /// The manifest carries counts and they matched the restored datastore.
    Verified,
    /// The manifest predates row counts, so no data comparison was possible.
    Unattested,
    /// Counts are present in the manifest but no restore has been checked yet.
    Counted,
}

#[derive(Debug, Clone)]
pub struct Backup {
    pub snapshot: PathBuf,
    pub manifest: PathBuf,
    pub digest: String,
    pub bytes: u64,
    /// Identity recorded in the manifest. Restore validates these against
    /// the target before importing anything.
    pub namespace: String,
    pub database: String,
    pub owner: String,
    pub row_counts: BackupRowCounts,
    /// Attestation state carried by this manifest. `verify_backup` reports
    /// `Unattested` for legacy manifests instead of implying verification.
    pub attestation: RowCountAttestation,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BackupManifest {
    pub version: u32,
    pub snapshot: String,
    pub namespace: String,
    pub database: String,
    /// Owner configured when the backup was produced. Older manifests omit
    /// it; they cannot be validated against a target and are rejected on
    /// restore with an actionable error. The default is deliberately EMPTY:
    /// filling it with the *current* owner would let an owner-less manifest
    /// from a different install pass `verify_backup_for_target` and be
    /// restored into the wrong tenant.
    #[serde(default)]
    pub owner: String,
    pub schema_revision: u32,
    pub bytes: u64,
    pub checksum: String,
    pub created_at: String,
    /// Absent in pre-hardening manifests; restore skips the data comparison
    /// only in that case and still enforces namespace/database/owner.
    #[serde(default)]
    pub row_counts: BackupRowCounts,
}

pub const MANIFEST_VERSION: u32 = 1;

pub const SNAPSHOT_NAME: &str = "phoenix.surreal.dump";
pub const MANIFEST_NAME: &str = "phoenix.surreal.manifest";

const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
const HASH_BUFFER_BYTES: usize = 64 * 1024;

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

#[derive(Debug, surrealdb::types::SurrealValue)]
struct CountRow {
    total: i64,
}

/// Snapshot row counts for every table defined in the current database. Done
/// after the durability barrier so the counts and the dump describe the same
/// committed state.
async fn capture_row_counts(engine: &SurrealEngine) -> SurrealResult<BackupRowCounts> {
    let info: surrealdb::types::Value = engine
        .db()
        .query("INFO FOR DB;")
        .await
        .map_err(|error| SurrealError::Backup(format!("cannot list backup tables: {error}")))?
        .check()
        .map_err(|error| SurrealError::Backup(format!("cannot list backup tables: {error}")))?
        .take(0)
        .map_err(|error| SurrealError::Backup(format!("cannot list backup tables: {error}")))?;
    let tables = match info.get("tables") {
        surrealdb::types::Value::Object(tables) => tables.clone(),
        // No tables is still a captured (empty) attestation, not a legacy
        // manifest with missing counts.
        _ => {
            return Ok(BackupRowCounts {
                captured: true,
                ..BackupRowCounts::default()
            })
        }
    };
    let mut snapshot = BTreeMap::new();
    for name in tables.clone().into_iter().map(|(name, _)| name) {
        // Table names are interpolated into a backtick-quoted identifier.
        // Skip anything unusual rather than risk a malformed statement.
        if name.is_empty()
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        {
            continue;
        }
        let statement = format!("SELECT count() AS total FROM `{name}` GROUP ALL;");
        let rows: Vec<CountRow> = engine.query(&statement).await?;
        let total = rows
            .first()
            .and_then(|row| u64::try_from(row.total).ok())
            .unwrap_or(0);
        snapshot.insert(name.clone(), total);
    }
    Ok(BackupRowCounts {
        tables: snapshot,
        captured: true,
    })
}

/// The attestation a manifest can offer before a restore is attempted.
/// Counts written by the current build carry `captured = true`; older
/// versioned manifests still have usable counts whenever `tables` is non-empty.
fn attestation_from_counts(counts: &BackupRowCounts) -> RowCountAttestation {
    if counts.captured || !counts.tables.is_empty() {
        RowCountAttestation::Counted
    } else {
        RowCountAttestation::Unattested
    }
}

/// Classify a captured pre-migration attestation tuple from the W2
/// `migration_attestation` ledger (`rows_before` / `checksum_before`).
///
/// This is deliberately pure and fail-closed: `Verified` is never returned
/// here because a pre-image capture alone proves no post-migration comparison.
/// Only `verify_row_counts` can upgrade a capture to `Verified`. A missing or
/// malformed checksum (including the `u64::MAX` unknown-count sentinel) stays
/// `Unattested` so a consolidation cannot be reported as checked by default.
pub fn attestation_for(rows_before: u64, checksum_before: &str) -> RowCountAttestation {
    if checksum_before.trim().is_empty() || rows_before == u64::MAX {
        RowCountAttestation::Unattested
    } else {
        RowCountAttestation::Counted
    }
}

/// A restore that imports an empty (or different) datastore must not be
/// reported healthy just because the checksum and engine marker are present.
/// Returns the resulting attestation state so callers can tell a verified
/// restore from a legacy, unverifiable one.
fn verify_row_counts(
    expected: &BackupRowCounts,
    actual: &BackupRowCounts,
) -> SurrealResult<RowCountAttestation> {
    if !expected.captured && expected.tables.is_empty() {
        // Legacy backups carry no attestation; identity checks still apply,
        // but this is explicitly *not* a verified data comparison.
        return Ok(RowCountAttestation::Unattested);
    }
    let mut problems = Vec::new();
    for (table, count) in &expected.tables {
        match actual.tables.get(table) {
            Some(actual) if actual == count => {}
            Some(actual) => problems.push(format!(
                "table `{table}` expected {count} row(s), found {actual}"
            )),
            None => problems.push(format!("table `{table}` is missing after restore")),
        }
    }
    for (table, count) in &actual.tables {
        if *count > 0 && !expected.tables.contains_key(table) {
            problems.push(format!(
                "unexpected table `{table}` holds {count} row(s) after restore"
            ));
        }
    }
    if problems.is_empty() {
        Ok(RowCountAttestation::Verified)
    } else {
        Err(SurrealError::Backup(format!(
            "restored data does not match the backup manifest: {}",
            problems.join("; ")
        )))
    }
}

/// A manifest may only describe the exported snapshot when the row counts
/// captured before and after the export are identical. Counts only grow while
/// a datastore is written to, so an equal pair proves no concurrent write
/// landed between the two captures and the export between them saw the same
/// state.
fn counts_are_stable(before: &BackupRowCounts, after: &BackupRowCounts) -> bool {
    before == after
}

/// Exponential backoff between count-stability retries. It reuses the typed
/// connection retry bounds instead of introducing another setting for this
/// single loop, and mirrors the connection retry curve.
fn stability_retry_delay_ms(attempt: u32, tuning: &ConnectionTuning) -> u64 {
    let exponential = tuning
        .connect_retry_base_ms
        .saturating_mul(1u64 << attempt.saturating_sub(1).min(6));
    exponential.min(tuning.connect_retry_max_ms)
}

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

    // A manifest must describe the snapshot it is published with, so capture
    // the counts on both sides of the export and retry while concurrent writes
    // keep moving them. Every attempt re-exports: the previous dump no longer
    // matches the newer counts.
    let tuning = engine.connection_tuning();
    // The conflict-attempt budget bounds the retries; the connection retry
    // curve provides the backoff (see `stability_retry_delay_ms`).
    let attempts = tuning.max_conflict_attempts.max(1);
    let mut attempt = 1;
    let row_counts = loop {
        // Establish a committed durability barrier before each capture so the
        // counts and the dump describe the same committed state.
        engine.checkpoint().await?;
        let before = capture_row_counts(engine).await?;
        engine.export_database(&partial_snapshot).await?;
        let after = capture_row_counts(engine).await?;
        if counts_are_stable(&before, &after) {
            break before;
        }
        if attempt >= attempts {
            let mut message = format!(
                "the datastore changed while the backup was taken: the row counts captured \
                 before and after the export differ after {attempts} attempt(s); no manifest \
                 was published"
            );
            if let Err(error) = std::fs::remove_dir_all(directory) {
                message.push_str(&format!(
                    "; the partial backup at {} could not be removed: {error}",
                    directory.display()
                ));
            }
            return Err(SurrealError::Backup(message));
        }
        let delay_ms = stability_retry_delay_ms(attempt, &tuning);
        tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
        attempt += 1;
    };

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
        owner: crate::engine::configured_owner(),
        schema_revision: crate::schema::SCHEMA_REVISION,
        bytes,
        checksum: digest.clone(),
        created_at: chrono::Utc::now().to_rfc3339(),
        row_counts: row_counts.clone(),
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
    std::fs::rename(&partial_manifest, &manifest)
        .map_err(|error| SurrealError::Backup(format!("cannot publish the manifest: {error}")))?;

    Ok(Backup {
        snapshot,
        manifest,
        digest,
        bytes,
        namespace: backup_manifest.namespace,
        database: backup_manifest.database,
        owner: backup_manifest.owner,
        row_counts,
        attestation: RowCountAttestation::Counted,
    })
}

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
        (
            parsed.snapshot,
            parsed.checksum,
            parsed.bytes,
            parsed.namespace,
            parsed.database,
            parsed.owner,
            parsed.row_counts,
        )
    } else {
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
            // Legacy manifests carry no target identity or row counts;
            // restore rejects the missing identity and cannot compare counts.
            String::new(),
            String::new(),
            String::new(),
            BackupRowCounts::default(),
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

    let row_counts = parsed.6;
    let attestation = attestation_from_counts(&row_counts);
    Ok(Backup {
        snapshot,
        manifest,
        digest: actual,
        bytes: actual_bytes,
        namespace: parsed.3,
        database: parsed.4,
        owner: parsed.5,
        row_counts,
        attestation,
    })
}

/// Verify a backup and refuse to import it into a different namespace,
/// database or owner. A legacy (text) manifest has no target identity and is
/// rejected rather than restored into an unknown target.
pub fn verify_backup_for_target(directory: &Path, target: &SurrealConfig) -> SurrealResult<Backup> {
    let backup = verify_backup(directory)?;
    if backup.namespace.is_empty() || backup.database.is_empty() || backup.owner.is_empty() {
        return Err(SurrealError::Backup(
            "this backup has a legacy manifest without namespace, database or owner; \
             re-export it with the current Phoenix build before restoring"
                .into(),
        ));
    }
    let expected_owner = crate::engine::configured_owner();
    if backup.namespace != target.namespace
        || backup.database != target.database
        || backup.owner != expected_owner
    {
        return Err(SurrealError::Backup(format!(
            "backup target mismatch: manifest is {}/{} (owner `{}`) but the configured target is {}/{} (owner `{}`). \
             Restore into a datastore whose namespace, database and owner match the manifest.",
            backup.namespace,
            backup.database,
            backup.owner,
            target.namespace,
            target.database,
            expected_owner
        )));
    }
    Ok(backup)
}

/// A restore must never overwrite the datastore the running server is using.
/// For an embedded target the path must not exist yet; for a remote target
/// `create_restore_target` reserves a new database name. After a successful
/// restore the operator must switch configuration and restart.
pub fn refuse_active_target(target: &SurrealConfig) -> SurrealResult<()> {
    if let SurrealEndpoint::Local { path } = &target.endpoint {
        if path.exists() {
            return Err(SurrealError::Backup(format!(
                "refusing to restore into the active datastore `{}`. Set \
                 [database.surreal] path to a NEW, nonexistent directory (or use a new \
                 database name on the remote server), restart Phoenix against it, then \
                 run `phoenix workspace restore` again to import and activate the backup.",
                path.display()
            )));
        }
    }
    Ok(())
}

/// Restore a backup. Compatibility wrapper for callers that only need the
/// engine; use `restore_backup_with_attestation` when the data attestation
/// state matters.
pub async fn restore_backup(
    directory: &Path,
    target: &SurrealConfig,
) -> SurrealResult<SurrealEngine> {
    let (engine, _, _) = restore_backup_detailed(directory, target).await?;
    Ok(engine)
}

/// Restore a backup and surface whether the imported data was actually
/// attested. A legacy manifest still restores, but reports `Unattested`
/// instead of being silently treated as verified.
pub async fn restore_backup_with_attestation(
    directory: &Path,
    target: &SurrealConfig,
) -> SurrealResult<(SurrealEngine, RowCountAttestation)> {
    let (engine, _, attestation) = restore_backup_detailed(directory, target).await?;
    Ok((engine, attestation))
}

/// Full restore result: engine, validated manifest metadata and the data
/// attestation state.
pub async fn restore_backup_detailed(
    directory: &Path,
    target: &SurrealConfig,
) -> SurrealResult<(SurrealEngine, Backup, RowCountAttestation)> {
    let directory = directory.to_path_buf();
    let target = target.clone();
    let verify_target = target.clone();
    let mut backup =
        tokio::task::spawn_blocking(move || verify_backup_for_target(&directory, &verify_target))
            .await
            .map_err(|error| SurrealError::Backup(format!("backup verifier stopped: {error}")))??;
    refuse_active_target(&target)?;
    let engine = SurrealEngine::create_restore_target(&target).await?;

    engine.import_database(&backup.snapshot).await?;

    // Verify the imported data *before* apply_schema can create new migration
    // rows. A wrong-namespace/owner snapshot that imports as an empty store
    // must never reach health_check with a green result.
    let restored_counts = capture_row_counts(&engine).await?;
    let attestation = verify_row_counts(&backup.row_counts, &restored_counts)?;
    backup.attestation = attestation;
    if engine.namespace() != backup.namespace || engine.database() != backup.database {
        return Err(SurrealError::Backup(format!(
            "restored datastore identity mismatch: imported into {}/{} but the manifest is {}/{}",
            engine.namespace(),
            engine.database(),
            backup.namespace,
            backup.database
        )));
    }
    if crate::engine::configured_owner() != backup.owner {
        return Err(SurrealError::Backup(format!(
            "restored owner mismatch: configured owner `{}` does not match manifest owner `{}`",
            crate::engine::configured_owner(),
            backup.owner
        )));
    }

    engine.apply_schema().await?;
    engine.write_marker().await?;
    engine.health_check().await?;
    Ok((engine, backup, attestation))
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

    /// Identity-only target for manifest verification. It is never connected,
    /// so the endpoint only has to be a well-formed external URL; the
    /// namespace/database are what the manifest is checked against.
    fn verification_target() -> SurrealConfig {
        SurrealConfig {
            endpoint: SurrealEndpoint::Remote {
                url: "ws://127.0.0.1:8000".to_string(),
            },
            namespace: "phoenix".to_string(),
            database: "phoenix".to_string(),
            username: None,
            password: None,
            tuning: Default::default(),
        }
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
                owner: crate::engine::configured_owner(),
                schema_revision,
                bytes: data.len() as u64,
                checksum: checksum.clone(),
                created_at: chrono::Utc::now().to_rfc3339(),
                row_counts: BackupRowCounts::default(),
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
            owner: crate::engine::configured_owner(),
            schema_revision: crate::schema::SCHEMA_REVISION,
            bytes: data.len() as u64,
            checksum: digest.clone(),
            created_at: chrono::Utc::now().to_rfc3339(),
            row_counts: BackupRowCounts::default(),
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

    #[test]
    fn verification_refuses_a_manifest_target_mismatch() {
        let data = b"surreal snapshot";
        let checksum = format!("{:x}", Sha256::digest(data));
        let manifest = serde_json::to_string(&BackupManifest {
            version: MANIFEST_VERSION,
            snapshot: SNAPSHOT_NAME.to_string(),
            namespace: "someone-else".to_string(),
            database: "phoenix".to_string(),
            owner: crate::engine::configured_owner(),
            schema_revision: crate::schema::SCHEMA_REVISION,
            bytes: data.len() as u64,
            checksum,
            created_at: chrono::Utc::now().to_rfc3339(),
            row_counts: BackupRowCounts::default(),
        })
        .expect("serialize manifest");
        let directory = fixture(&manifest, data);
        let target = verification_target();
        let error = verify_backup_for_target(&directory, &target)
            .unwrap_err()
            .to_string();
        assert!(error.contains("target mismatch"), "{error}");
        remove_fixture(&directory);
    }

    #[tokio::test]
    async fn restore_refuses_existing_targets_before_open_or_import() {
        let data = b"not a database dump";
        let digest = format!("{:x}", Sha256::digest(data));
        let manifest = serde_json::to_string(&BackupManifest {
            version: MANIFEST_VERSION,
            snapshot: SNAPSHOT_NAME.to_string(),
            namespace: "phoenix".to_string(),
            database: "phoenix".to_string(),
            owner: crate::engine::configured_owner(),
            schema_revision: crate::schema::SCHEMA_REVISION,
            bytes: data.len() as u64,
            checksum: digest.clone(),
            created_at: chrono::Utc::now().to_rfc3339(),
            row_counts: BackupRowCounts::default(),
        })
        .expect("serialize manifest");
        let directory = fixture(&manifest, data);
        let target = tempfile::tempdir().unwrap();
        let sentinel = target.path().join("existing-user-data");
        std::fs::write(&sentinel, b"preserve me").unwrap();
        let config = SurrealConfig {
            endpoint: crate::config::SurrealEndpoint::Local {
                path: target.path().to_path_buf(),
            },
            namespace: "phoenix".to_string(),
            database: "phoenix".to_string(),
            username: None,
            password: None,
            tuning: Default::default(),
        };
        assert!(restore_backup(&directory, &config)
            .await
            .err()
            .unwrap()
            .to_string()
            .contains("refusing to restore into the active datastore"));
        assert_eq!(std::fs::read(&sentinel).unwrap(), b"preserve me");
        assert_eq!(std::fs::read_dir(target.path()).unwrap().count(), 1);
        remove_fixture(&directory);
    }

    #[tokio::test]
    async fn backup_refuses_existing_directories_without_overwriting() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let directory = tempfile::tempdir().unwrap();
        let sentinel = directory.path().join(MANIFEST_NAME);
        std::fs::write(&sentinel, b"existing backup").unwrap();
        assert!(write_backup(&engine, directory.path()).await.is_err());
        assert_eq!(std::fs::read(&sentinel).unwrap(), b"existing backup");
    }

    /// The records the dump really carries for the concurrently written probe
    /// table. Probe records are flat (`{ id: probe:key, written: true }`), so a
    /// plain record-id match counts them exactly.
    fn probe_records_in_dump(backup: &Backup) -> u64 {
        let dump = std::fs::read_to_string(&backup.snapshot).unwrap();
        u64::try_from(dump.matches("id: backup_writer_probe:").count()).unwrap()
    }

    /// The on-disk manifest must agree with the returned backup, and the dump
    /// must contain exactly the probe rows the manifest claims. Importing the
    /// whole dump is not usable here: the isolated schema carries indexes
    /// whose fields are not defined, which a fresh import rejects - a
    /// pre-existing dump/import incompatibility unrelated to row counts.
    fn assert_manifest_matches_dump(backup: &Backup) {
        let directory = backup.manifest.parent().unwrap();
        let verified = verify_backup(directory).unwrap();
        assert_eq!(verified.row_counts, backup.row_counts);
        assert_eq!(
            backup.row_counts.tables.get("backup_writer_probe"),
            Some(&probe_records_in_dump(backup)),
            "the dump must contain exactly the probe rows the manifest claims"
        );
    }

    #[tokio::test]
    async fn a_backup_is_never_published_with_row_counts_from_a_different_state() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let directory = tempfile::tempdir().unwrap();
        let backup_path = directory.path().join("backup-under-writes");
        let quiet_path = directory.path().join("backup-when-quiet");

        // The probe table exists before the backup starts, so a concurrent
        // write can only change its count (never create it mid-capture).
        engine
            .execute_with("CREATE backup_writer_probe SET written = true;", Vec::new())
            .await
            .unwrap();

        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let writes = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let writer_engine = engine.clone();
        let writer_stop = stop.clone();
        let writer_writes = writes.clone();
        let writer = tokio::spawn(async move {
            while !writer_stop.load(std::sync::atomic::Ordering::Relaxed) {
                if writer_engine
                    .execute_with("CREATE backup_writer_probe SET written = true;", Vec::new())
                    .await
                    .is_err()
                {
                    break;
                }
                writer_writes.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                tokio::task::yield_now().await;
            }
        });

        let result = write_backup(&engine, &backup_path).await;
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        writer
            .await
            .expect("the concurrent writer must stop cleanly");
        assert!(
            writes.load(std::sync::atomic::Ordering::Relaxed) > 1,
            "the writer must really have written while the backup ran"
        );

        match result {
            Ok(backup) => assert_manifest_matches_dump(&backup),
            Err(error) => {
                let message = error.to_string();
                assert!(
                    message.contains("the datastore changed while the backup was taken"),
                    "a refused backup must name the concurrent writes: {message}"
                );
                assert!(
                    !backup_path.exists(),
                    "a refused backup must not leave a partial directory behind"
                );
            }
        }

        // Once the writes stop the same engine must still back up, and that
        // backup's manifest must describe both its dump and the quiet state:
        // the guard may refuse, but it must never make a quiet backup
        // impossible or publish stale counts.
        let quiet = write_backup(&engine, &quiet_path).await.unwrap();
        assert_manifest_matches_dump(&quiet);
        assert_eq!(
            quiet.row_counts,
            capture_row_counts(&engine).await.unwrap(),
            "a quiet backup must describe the current state"
        );
    }

    #[test]
    fn stable_counts_require_equal_before_and_after() {
        let counts = BackupRowCounts {
            tables: BTreeMap::from([("thread".to_string(), 2_u64)]),
            captured: true,
        };
        assert!(counts_are_stable(&counts, &counts));

        // A row written between the two captures moves a table count.
        let grown = BackupRowCounts {
            tables: BTreeMap::from([("thread".to_string(), 3_u64)]),
            captured: true,
        };
        assert!(!counts_are_stable(&counts, &grown));

        // A table created between the two captures changes the table set even
        // when every previously known count is unchanged.
        let mut extra_table = counts.clone();
        extra_table.tables.insert("audit_event".to_string(), 0_u64);
        assert!(!counts_are_stable(&counts, &extra_table));

        // A legacy manifest without counts is not the same state as an
        // explicitly captured empty datastore.
        let legacy_empty = BackupRowCounts::default();
        let captured_empty = BackupRowCounts {
            captured: true,
            ..BackupRowCounts::default()
        };
        assert!(!counts_are_stable(&legacy_empty, &captured_empty));
        assert!(counts_are_stable(&captured_empty, &captured_empty));
    }

    fn target_manifest(namespace: &str, database: &str, owner: &str) -> String {
        serde_json::to_string(&BackupManifest {
            version: MANIFEST_VERSION,
            snapshot: SNAPSHOT_NAME.to_string(),
            namespace: namespace.to_string(),
            database: database.to_string(),
            owner: owner.to_string(),
            schema_revision: crate::schema::SCHEMA_REVISION,
            bytes: 1,
            checksum: format!("{:x}", Sha256::digest(b"x")),
            created_at: chrono::Utc::now().to_rfc3339(),
            row_counts: BackupRowCounts::default(),
        })
        .expect("serialize manifest")
    }

    #[test]
    fn verification_rejects_database_owner_and_legacy_identity_mismatches() {
        let data = b"x";
        let target = verification_target();
        let owner = crate::engine::configured_owner();

        for (namespace, database, owner_value, expected) in [
            ("phoenix", "other-db", owner.as_str(), "target mismatch"),
            ("phoenix", "phoenix", "someone-else", "target mismatch"),
        ] {
            let directory = fixture(&target_manifest(namespace, database, owner_value), data);
            let error = verify_backup_for_target(&directory, &target)
                .unwrap_err()
                .to_string();
            assert!(error.contains(expected), "{error}");
            remove_fixture(&directory);
        }

        // A legacy text manifest carries no identity at all: it must be
        // rejected rather than accepted into an empty target datastore.
        let digest = format!("{:x}", Sha256::digest(data));
        let legacy = fixture(
            &format!(
                "snapshot={SNAPSHOT_NAME}\ndigest={digest}\nbytes={}\n",
                data.len()
            ),
            data,
        );
        let error = verify_backup_for_target(&legacy, &target)
            .unwrap_err()
            .to_string();
        assert!(error.contains("legacy manifest"), "{error}");
        remove_fixture(&legacy);
    }

    #[test]
    fn versioned_manifest_without_owner_is_rejected_not_defaulted() {
        // A JSON manifest that omits `owner` used to be silently stamped with
        // the *current* configured owner by serde, so a backup taken under a
        // different owner could be restored into this install. The empty
        // serde default must make the target check reject it instead.
        let data = b"x";
        let checksum = format!("{:x}", Sha256::digest(data));
        let manifest = format!(
            r#"{{"version":{},"snapshot":"{}","namespace":"phoenix","database":"phoenix","schema_revision":{},"bytes":{},"checksum":"{}","created_at":"2026-01-01T00:00:00Z"}}"#,
            MANIFEST_VERSION,
            SNAPSHOT_NAME,
            crate::schema::SCHEMA_REVISION,
            data.len(),
            checksum,
        );
        let directory = fixture(&manifest, data);
        let target = verification_target();
        let error = verify_backup_for_target(&directory, &target)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("legacy manifest"),
            "an owner-less manifest must be rejected, not defaulted: {error}"
        );
        remove_fixture(&directory);
    }

    #[test]
    fn row_count_attestation_rejects_empty_and_different_restores() {
        let expected = BackupRowCounts {
            tables: BTreeMap::from([
                ("audit_event".to_string(), 7_u64),
                ("thread".to_string(), 2_u64),
            ]),
            captured: true,
        };
        assert!(verify_row_counts(&expected, &BackupRowCounts::default()).is_err());
        let empty_thread = BackupRowCounts {
            tables: BTreeMap::from([
                ("audit_event".to_string(), 7_u64),
                ("thread".to_string(), 0_u64),
            ]),
            captured: true,
        };
        let error = verify_row_counts(&expected, &empty_thread)
            .unwrap_err()
            .to_string();
        assert!(error.contains("thread"), "{error}");
        let extra = BackupRowCounts {
            tables: BTreeMap::from([
                ("audit_event".to_string(), 7_u64),
                ("thread".to_string(), 2_u64),
                ("foreign_table".to_string(), 99_u64),
            ]),
            captured: true,
        };
        assert!(verify_row_counts(&expected, &extra).is_err());
        assert_eq!(
            verify_row_counts(&expected, &expected).unwrap(),
            RowCountAttestation::Verified
        );
    }

    #[test]
    fn legacy_counts_are_unattested_and_captured_empty_counts_are_verified() {
        // A manifest without row counts is visibly unattested rather than
        // silently passing data verification.
        let legacy = BackupRowCounts::default();
        assert_eq!(
            attestation_from_counts(&legacy),
            RowCountAttestation::Unattested
        );
        assert_eq!(
            verify_row_counts(&legacy, &BackupRowCounts::default()).unwrap(),
            RowCountAttestation::Unattested
        );

        // An explicitly captured empty datastore still attests that nothing
        // unexpected was imported.
        let captured_empty = BackupRowCounts {
            captured: true,
            ..BackupRowCounts::default()
        };
        assert_eq!(
            attestation_from_counts(&captured_empty),
            RowCountAttestation::Counted
        );
        assert_eq!(
            verify_row_counts(&captured_empty, &BackupRowCounts::default()).unwrap(),
            RowCountAttestation::Verified
        );
        let unexpected = BackupRowCounts {
            tables: BTreeMap::from([("stray".to_string(), 1_u64)]),
            captured: true,
        };
        assert!(verify_row_counts(&captured_empty, &unexpected).is_err());
    }

    #[test]
    fn verification_reports_attestation_state_for_versioned_and_legacy_manifests() {
        let data = b"surreal snapshot";
        let checksum = format!("{:x}", Sha256::digest(data));
        let manifest = |counts: &BackupRowCounts| {
            serde_json::to_string(&BackupManifest {
                version: MANIFEST_VERSION,
                snapshot: SNAPSHOT_NAME.to_string(),
                namespace: "phoenix".to_string(),
                database: "phoenix".to_string(),
                owner: crate::engine::configured_owner(),
                schema_revision: crate::schema::SCHEMA_REVISION,
                bytes: data.len() as u64,
                checksum: checksum.clone(),
                created_at: chrono::Utc::now().to_rfc3339(),
                row_counts: counts.clone(),
            })
            .expect("serialize manifest")
        };

        let legacy = fixture(&manifest(&BackupRowCounts::default()), data);
        assert_eq!(
            verify_backup(&legacy).unwrap().attestation,
            RowCountAttestation::Unattested
        );
        remove_fixture(&legacy);

        let counted = BackupRowCounts {
            tables: BTreeMap::from([("thread".to_string(), 3_u64)]),
            captured: true,
        };
        let current = fixture(&manifest(&counted), data);
        assert_eq!(
            verify_backup(&current).unwrap().attestation,
            RowCountAttestation::Counted
        );
        remove_fixture(&current);
    }
}
