//! The `phoenix backup` and `phoenix restore` commands.
//!
//! These operate on the whole local database, not on the memory subsystem: an operator
//! who is moving an installation, or recovering from a bad migration, needs the
//! threads, the runs, the approvals and the workforce too.
//!
//! The SQLite backup is a snapshot taken with `VACUUM INTO`, which is safe while the
//! database is open in WAL mode, plus a manifest with a checksum. The SurrealDB backup
//! is the engine's own export, also beside a checksummed manifest. Both restores refuse
//! a backup whose snapshot does not match its manifest.

use anyhow::{Context, Result};
use phoenix_config::{Config, ConfigError, DatabaseEngine};
use phoenix_storage_surrealdb::{SurrealConfig, SurrealEndpoint, SurrealEngine};
use std::path::{Path, PathBuf};

/// The database the SQLite configuration points at.
fn database_path(config: &Config) -> PathBuf {
    PathBuf::from(&config.database.url)
}

/// The SurrealDB connection the configuration points at.
fn surreal_config(config: &Config) -> Result<SurrealConfig> {
    SurrealConfig::from_phoenix_database(&config.database).map_err(anyhow::Error::msg)
}

/// `phoenix backup <path>`.
pub async fn run_backup(path: String) -> Result<()> {
    let config = load_config()?;
    backup_with_config(&config, Path::new(&path)).await
}

/// Back up the engine selected by `config`.
pub(crate) async fn backup_with_config(config: &Config, target: &Path) -> Result<()> {
    match config.database.engine {
        DatabaseEngine::Sqlite => backup_sqlite(config, target).await,
        DatabaseEngine::Surreal => backup_surreal(config, target).await,
    }
}

async fn backup_sqlite(config: &Config, target: &Path) -> Result<()> {
    let database = database_path(config);
    let manifest = phoenix_storage::backup::backup_database(&database, target)
        .await
        .map_err(anyhow::Error::from)?;
    println!(
        "backed up `{}` ({} bytes, schema version {}) to `{}`",
        database.display(),
        manifest.bytes,
        manifest.schema_version,
        phoenix_storage::backup::snapshot_path(target).display()
    );
    println!(
        "manifest: {}",
        phoenix_storage::backup::manifest_path(target).display()
    );
    Ok(())
}

async fn backup_surreal(config: &Config, target: &Path) -> Result<()> {
    let surreal = surreal_config(config)?;
    ensure_surreal_source_exists(&surreal)?;
    let engine = SurrealEngine::open(&surreal)
        .await
        .map_err(anyhow::Error::from)?;
    let backup = phoenix_storage_surrealdb::backup::write_backup(&engine, target)
        .await
        .map_err(anyhow::Error::from)?;
    println!(
        "backed up SurrealDB `{}` ({} bytes, schema revision {}) to `{}`",
        surreal.endpoint.as_url(),
        backup.bytes,
        phoenix_storage_surrealdb::schema::SCHEMA_REVISION,
        backup.snapshot.display()
    );
    println!("manifest: {}", backup.manifest.display());
    Ok(())
}

fn ensure_surreal_source_exists(config: &SurrealConfig) -> Result<()> {
    if let SurrealEndpoint::Local { path } = &config.endpoint {
        if !path.is_dir() {
            return Err(anyhow::anyhow!(
                "the SurrealDB datastore `{}` does not exist",
                path.display()
            ));
        }
    }
    Ok(())
}

/// `phoenix restore <path>`.
///
/// The restore replaces the database, so the server must not be running: the
/// command says so rather than corrupting a live database.
pub async fn run_restore(path: String) -> Result<()> {
    let config = load_config()?;
    restore_with_config(&config, Path::new(&path)).await
}

fn load_config() -> Result<Config> {
    match Config::load() {
        Ok(config) => Ok(config),
        Err(ConfigError::NotFound(_)) => Ok(Config::default()),
        Err(error) => Err(error.into()),
    }
}

/// Restore the engine selected by `config`.
pub(crate) async fn restore_with_config(config: &Config, backup: &Path) -> Result<()> {
    match config.database.engine {
        DatabaseEngine::Sqlite => restore_sqlite(config, backup),
        DatabaseEngine::Surreal => restore_surreal(config, backup).await,
    }
}

fn restore_sqlite(config: &Config, backup: &Path) -> Result<()> {
    let database = database_path(config);
    let manifest = phoenix_storage::backup::restore_database(backup, &database)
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

async fn restore_surreal(config: &Config, backup: &Path) -> Result<()> {
    let surreal = surreal_config(config)?;
    let restored = phoenix_storage_surrealdb::backup::restore_backup(backup, &surreal)
        .await
        .map_err(anyhow::Error::from)?;
    drop(restored);
    // Reopen through the normal path so the restored datastore passes the same
    // schema and metadata checks as a normal startup before the command reports
    // success.
    let engine = SurrealEngine::open(&surreal)
        .await
        .map_err(anyhow::Error::from)?;
    drop(engine);
    println!(
        "restored SurrealDB `{}` from `{}`",
        surreal.endpoint.as_url(),
        backup.display()
    );
    Ok(())
}

/// Read the manifest of a backup, for an operator who wants to inspect it first.
pub fn describe(path: String) -> Result<()> {
    let backup = PathBuf::from(&path);
    let surreal_manifest = backup.join(phoenix_storage_surrealdb::backup::MANIFEST_NAME);
    if surreal_manifest.exists() {
        let raw = std::fs::read_to_string(&surreal_manifest)
            .with_context(|| format!("cannot read `{}`", surreal_manifest.display()))?;
        let manifest: phoenix_storage_surrealdb::backup::BackupManifest =
            serde_json::from_str(&raw).with_context(|| {
                format!("`{}` is not a backup manifest", surreal_manifest.display())
            })?;
        println!("{}", serde_json::to_string_pretty(&manifest)?);
        return Ok(());
    }
    let manifest_path = phoenix_storage::backup::manifest_path(&backup);
    let raw = std::fs::read_to_string(&manifest_path)
        .with_context(|| format!("cannot read `{}`", manifest_path.display()))?;
    let manifest: phoenix_storage::BackupManifest = serde_json::from_str(&raw)
        .with_context(|| format!("`{}` is not a backup manifest", manifest_path.display()))?;
    println!("{}", serde_json::to_string_pretty(&manifest)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_storage_surrealdb::{SurrealCoreStore, ThreadRecord};
    use surrealdb::types::{Datetime, RecordId};

    fn config_for_surreal_path(path: PathBuf) -> Config {
        let mut config = Config::default();
        config.database.engine = DatabaseEngine::Surreal;
        config.database.surreal.path = Some(path.display().to_string());
        config
    }

    #[tokio::test]
    #[cfg(not(windows))]
    async fn surreal_backup_and_restore_use_the_surreal_dump_and_manifest() {
        let directory = tempfile::tempdir().unwrap();
        let source_path = directory.path().join("source").join("phoenix.surrealdb");
        let backup_path = directory.path().join("backup");
        let restore_path = directory.path().join("restored").join("phoenix.surrealdb");
        let source_config = config_for_surreal_path(source_path.clone());
        let restore_config = config_for_surreal_path(restore_path.clone());

        let source_surreal = surreal_config(&source_config).unwrap();
        let source_engine = SurrealEngine::open(&source_surreal).await.unwrap();
        SurrealCoreStore::new(source_engine.clone())
            .create_thread(&ThreadRecord {
                id: RecordId::new("thread", "thread-backup-check"),
                record_id: "thread-backup-check".to_string(),
                owner_id: "local-user".to_string(),
                title: Some("backup verification".to_string()),
                workspace: Some("default".to_string()),
                created_at: Datetime::now(),
                updated_at: Datetime::now(),
            })
            .await
            .unwrap();

        let backup = phoenix_storage_surrealdb::backup::write_backup(&source_engine, &backup_path)
            .await
            .unwrap();

        assert!(backup.bytes > 0);
        assert!(
            backup_path
                .join(phoenix_storage_surrealdb::backup::SNAPSHOT_NAME)
                .is_file()
        );
        assert!(
            backup_path
                .join(phoenix_storage_surrealdb::backup::MANIFEST_NAME)
                .is_file()
        );
        assert!(!phoenix_storage::backup::snapshot_path(&backup_path).exists());
        assert!(!phoenix_storage::backup::manifest_path(&backup_path).exists());

        drop(source_engine);
        // On Windows, the file lock isn't released synchronously. The SurrealKV
        // engine holds the directory open until all handles are dropped and the
        // async runtime has a chance to close them.
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;

        restore_with_config(&restore_config, &backup_path)
            .await
            .unwrap();

        let restored_surreal = surreal_config(&restore_config).unwrap();
        let restored_engine = SurrealEngine::open(&restored_surreal).await.unwrap();
        let restored = SurrealCoreStore::new(restored_engine)
            .get_thread("thread-backup-check")
            .await
            .unwrap()
            .expect("the restored thread exists");
        assert_eq!(restored.title.as_deref(), Some("backup verification"));
    }
}
