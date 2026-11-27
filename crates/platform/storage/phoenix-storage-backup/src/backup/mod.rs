use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use surrealdb::types::SurrealValue;

use crate::config::{SurrealConfig, SurrealEndpoint};
use crate::engine::SurrealEngine;
use crate::error::{SurrealError, SurrealResult};

/// Per-table row counts captured at export time. Older manifests omit this
/// field; their counts cannot be verified and are reported explicitly rather
/// than treated as an empty datastore.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct BackupRowCounts {
    #[serde(default)]
    pub tables: BTreeMap<String, u64>,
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
        _ => return Ok(BackupRowCounts::default()),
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
    Ok(BackupRowCounts { tables: snapshot })
}

/// A restore that imports an empty (or different) datastore must not be
/// reported healthy just because the checksum and engine marker are present.
fn verify_row_counts(
    expected: &BackupRowCounts,
    actual: &BackupRowCounts,
) -> SurrealResult<()> {
    if expected.tables.is_empty() {
        // Legacy backups carry no attestation; identity checks still apply.
        return Ok(());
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
        Ok(())
    } else {
        Err(SurrealError::Backup(format!(
            "restored data does not match the backup manifest: {}",
            problems.join("; ")
        )))
    }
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

    // Consistent export: establish a committed durability barrier before the
    // snapshot so the dump cannot straddle an in-flight write batch.
    engine.checkpoint().await?;
    let row_counts = capture_row_counts(engine).await?;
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

    Ok(Backup {
        snapshot,
        manifest,
        digest: actual,
        bytes: actual_bytes,
        namespace: parsed.3,
        database: parsed.4,
        owner: parsed.5,
        row_counts: parsed.6,
    })
}

/// Verify a backup and refuse to import it into a different namespace,
/// database or owner. A legacy (text) manifest has no target identity and is
/// rejected rather than restored into an unknown target.
pub fn verify_backup_for_target(
    directory: &Path,
    target: &SurrealConfig,
) -> SurrealResult<Backup> {
    let backup = verify_backup(directory)?;
    if backup.namespace.is_empty()
        || backup.database.is_empty()
        || backup.owner.is_empty()
    {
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

pub async fn restore_backup(
    directory: &Path,
    target: &SurrealConfig,
) -> SurrealResult<SurrealEngine> {
    let directory = directory.to_path_buf();
    let target = target.clone();
    let verify_target = target.clone();
    let backup = tokio::task::spawn_blocking(move || {
        verify_backup_for_target(&directory, &verify_target)
    })
        .await
        .map_err(|error| SurrealError::Backup(format!("backup verifier stopped: {error}")))??;
    refuse_active_target(&target)?;
    let engine = SurrealEngine::create_restore_target(&target).await?;

    engine
        .db()
        .import(&backup.snapshot)
        .await
        .map_err(|error| SurrealError::Backup(format!("cannot import the snapshot: {error}")))?;

    // Verify the imported data *before* apply_schema can create new migration
    // rows. A wrong-namespace/owner snapshot that imports as an empty store
    // must never reach health_check with a green result.
    let restored_counts = capture_row_counts(&engine).await?;
    verify_row_counts(&backup.row_counts, &restored_counts)?;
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
    Ok(engine)
}

/// Deterministic plan for swapping a validated, staged restore into the
/// location the running server reads. The previous store is quarantined, not
/// deleted, so an operator can roll back after a failed verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveStoreSwitch {
    pub staged: PathBuf,
    pub active: PathBuf,
    pub quarantined: PathBuf,
    pub receipt: PathBuf,
}

fn absolute_lexical(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Refuse obviously unsafe switches before any filesystem mutation.
pub fn plan_active_store_switch(active: &Path, staged: &Path) -> SurrealResult<ActiveStoreSwitch> {
    if !active.is_dir() {
        return Err(SurrealError::Backup(format!(
            "the active datastore `{}` does not exist; refusing to activate a restore",
            active.display()
        )));
    }
    if !staged.is_dir() {
        return Err(SurrealError::Backup(format!(
            "the staged restore `{}` is missing or not a directory",
            staged.display()
        )));
    }
    let same = std::fs::canonicalize(active)
        .ok()
        .zip(std::fs::canonicalize(staged).ok())
        .is_some_and(|(left, right)| left == right)
        || absolute_lexical(active) == absolute_lexical(staged);
    if same {
        return Err(SurrealError::Backup(
            "refusing to restore into the active datastore: a validated restore must be staged \
             in a NEW directory before it can be switched into place"
                .into(),
        ));
    }
    let file_name = active
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .ok_or_else(|| SurrealError::Backup("the active datastore has no file name".into()))?;
    let stamp = chrono::Utc::now().timestamp_millis().to_string();
    let parent = active.parent().unwrap_or_else(|| Path::new("."));
    let quarantined = parent.join(format!("{file_name}.phoenix-pre-restore-{stamp}"));
    let receipt = parent.join(format!("{file_name}.phoenix-activation-{stamp}.json"));
    if quarantined.exists() || receipt.exists() {
        return Err(SurrealError::Backup(
            "a restore activation with this timestamp already exists; retry after it is resolved"
                .into(),
        ));
    }
    Ok(ActiveStoreSwitch {
        staged: staged.to_path_buf(),
        active: active.to_path_buf(),
        quarantined,
        receipt,
    })
}

/// Atomically rename the staged store into the active location, keeping the
/// previous store as a quarantine directory. A failed publish rolls the swap
/// back so the old datastore remains the active one.
pub fn switch_active_store(plan: &ActiveStoreSwitch) -> SurrealResult<()> {
    std::fs::rename(&plan.active, &plan.quarantined).map_err(|error| {
        SurrealError::Backup(format!(
            "cannot quarantine the active datastore `{}` (is the Phoenix service still running?): {error}",
            plan.active.display()
        ))
    })?;
    if let Err(error) = std::fs::rename(&plan.staged, &plan.active) {
        let rollback = std::fs::rename(&plan.quarantined, &plan.active);
        return Err(SurrealError::Backup(format!(
            "cannot publish the staged restore into `{}`: {error}; active store rollback: {:?}",
            plan.active.display(),
            rollback
        )));
    }
    let receipt = format!(
        "{{\"active\":\"{}\",\"quarantined\":\"{}\",\"switch\":\"switch_active_store\"}}\n",
        plan.active.display(),
        plan.quarantined.display()
    );
    let write_receipt = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&plan.receipt)
        .and_then(|mut file| {
            file.write_all(receipt.as_bytes())?;
            file.sync_all()
        });
    if let Err(error) = write_receipt {
        // Do not leave an unreported activation: undo both renames.
        let _ = std::fs::rename(&plan.active, &plan.staged);
        let _ = std::fs::rename(&plan.quarantined, &plan.active);
        return Err(SurrealError::Backup(format!(
            "cannot write the activation receipt `{}`: {error}; the switch was rolled back",
            plan.receipt.display()
        )));
    }
    Ok(())
}

/// Validate and restore into a staging directory, then switch it into the
/// active location. Remote targets are refused: their switch is a config
/// change to a new database name and must be done by the operator.
pub async fn restore_backup_and_activate(
    directory: &Path,
    target: &SurrealConfig,
    active: &Path,
) -> SurrealResult<ActiveStoreSwitch> {
    let staged = match &target.endpoint {
        SurrealEndpoint::Local { path } => path.clone(),
        SurrealEndpoint::Remote { .. } => {
            return Err(SurrealError::Backup(
                "atomic active-store switching is only supported for local datastores; \
                 restore a remote target into a NEW database name and switch configuration \
                 after verifying the restored database".into(),
            ))
        }
        SurrealEndpoint::Memory => {
            return Err(SurrealError::Backup(
                "a restore must target a persistent datastore".into(),
            ))
        }
    };
    if absolute_lexical(active) == absolute_lexical(&staged) {
        return Err(SurrealError::Backup(
            "refusing to restore into the active datastore: a validated restore must be staged \
             in a NEW directory before it can be switched into place"
                .into(),
        ));
    }
    let engine = restore_backup(directory, target).await?;
    engine.shutdown().await?;
    drop(engine);
    // Only now does the staged directory exist and the validated restore can
    // be swapped in. The active path was captured before any mutation.
    let plan = plan_active_store_switch(active, &staged)?;
    switch_active_store(&plan)?;
    Ok(plan)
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
        let target = SurrealConfig::default();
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
            ..SurrealConfig::default()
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
        let engine = SurrealEngine::open_in_memory().await.unwrap();
        let directory = tempfile::tempdir().unwrap();
        let sentinel = directory.path().join(MANIFEST_NAME);
        std::fs::write(&sentinel, b"existing backup").unwrap();
        assert!(write_backup(&engine, directory.path()).await.is_err());
        assert_eq!(std::fs::read(&sentinel).unwrap(), b"existing backup");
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
        let target = SurrealConfig::default();
        let owner = crate::engine::configured_owner();

        for (namespace, database, owner_value, expected) in [
            ("phoenix", "other-db", owner.as_str(), "target mismatch"),
            (
                "phoenix",
                "phoenix",
                "someone-else",
                "target mismatch",
            ),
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
        let target = SurrealConfig::default();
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
        };
        assert!(verify_row_counts(&expected, &BackupRowCounts::default()).is_err());
        let empty_thread = BackupRowCounts {
            tables: BTreeMap::from([
                ("audit_event".to_string(), 7_u64),
                ("thread".to_string(), 0_u64),
            ]),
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
        };
        assert!(verify_row_counts(&expected, &extra).is_err());
        assert!(verify_row_counts(&expected, &expected).is_ok());
    }

    #[test]
    fn active_store_switch_refuses_same_path_and_keeps_a_quarantine_and_receipt() {
        let root = tempfile::tempdir().unwrap();
        let active = root.path().join("active-store");
        let staged = root.path().join("staged-store");
        std::fs::create_dir(&active).unwrap();
        std::fs::create_dir(&staged).unwrap();
        std::fs::write(active.join("old"), b"old data").unwrap();
        std::fs::write(staged.join("new"), b"restored data").unwrap();

        assert!(plan_active_store_switch(&active, &active).is_err());
        let plan = plan_active_store_switch(&active, &staged).unwrap();
        switch_active_store(&plan).unwrap();
        assert_eq!(std::fs::read(active.join("new")).unwrap(), b"restored data");
        assert_eq!(
            std::fs::read(plan.quarantined.join("old")).unwrap(),
            b"old data"
        );
        assert!(plan.receipt.is_file());
    }

    #[tokio::test]
    async fn restore_and_activate_refuses_an_active_or_remote_target() {
        let root = tempfile::tempdir().unwrap();
        let active = root.path().join("active-store");
        std::fs::create_dir(&active).unwrap();
        let config = SurrealConfig {
            endpoint: SurrealEndpoint::Local {
                path: active.clone(),
            },
            ..SurrealConfig::default()
        };
        let directory = fixture(
            &target_manifest("phoenix", "phoenix", &crate::engine::configured_owner()),
            b"x",
        );
        let error = restore_backup_and_activate(&directory, &config, &active)
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("refusing to restore into the active datastore"), "{error}");

        let remote = SurrealConfig {
            endpoint: SurrealEndpoint::Remote {
                url: "ws://localhost:9500".to_string(),
            },
            ..SurrealConfig::default()
        };
        let error = restore_backup_and_activate(&directory, &remote, &active)
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("only supported for local datastores"), "{error}");
        remove_fixture(&directory);
    }
}
