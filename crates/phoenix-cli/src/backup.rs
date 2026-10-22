//! The `phoenix backup` and `phoenix restore` commands.
//!
//! These operate on the whole local database, not on the memory subsystem: an operator
//! who is moving an installation, or recovering from a bad migration, needs the
//! threads, the runs, the approvals and the workforce too.
//!
//! The backup is a SQLite snapshot taken with `VACUUM INTO`, which is safe while the
//! database is open in WAL mode, plus a manifest with a checksum. The restore refuses a
//! backup whose snapshot does not match its manifest.

use anyhow::{Context, Result};
use phoenix_config::Config;
use std::path::PathBuf;

/// The database the configuration points at.
fn database_path(config: &Config) -> PathBuf {
    PathBuf::from(&config.database.url)
}

/// `phoenix backup <path>`.
pub async fn run_backup(path: String) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let database = database_path(&config);
    let target = PathBuf::from(&path);
    let manifest = phoenix_storage::backup::backup_database(&database, &target)
        .await
        .map_err(anyhow::Error::from)?;
    println!(
        "backed up `{}` ({} bytes, schema version {}) to `{}`",
        database.display(),
        manifest.bytes,
        manifest.schema_version,
        phoenix_storage::backup::snapshot_path(&target).display()
    );
    println!(
        "manifest: {}",
        phoenix_storage::backup::manifest_path(&target).display()
    );
    Ok(())
}

/// `phoenix restore <path>`.
///
/// The restore replaces the database file, so the server must not be running: the
/// command says so rather than corrupting a live database.
pub fn run_restore(path: String) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let database = database_path(&config);
    let backup = PathBuf::from(&path);
    let manifest = phoenix_storage::backup::restore_database(&backup, &database)
        .map_err(anyhow::Error::from)?;
    println!(
        "restored `{}` from `{}` ({} bytes, schema version {})",
        database.display(),
        backup.display(),
        manifest.bytes,
        manifest.schema_version
    );
    if !database.exists() {
        return Err(anyhow::anyhow!(
            "the restored database `{}` is missing",
            database.display()
        ));
    }
    Ok(())
}

/// Read the manifest of a backup, for an operator who wants to inspect it first.
pub fn describe(path: String) -> Result<()> {
    let backup = PathBuf::from(&path);
    let manifest_path = phoenix_storage::backup::manifest_path(&backup);
    let raw = std::fs::read_to_string(&manifest_path)
        .with_context(|| format!("cannot read `{}`", manifest_path.display()))?;
    let manifest: phoenix_storage::BackupManifest = serde_json::from_str(&raw)
        .with_context(|| format!("`{}` is not a backup manifest", manifest_path.display()))?;
    println!("{}", serde_json::to_string_pretty(&manifest)?);
    Ok(())
}
