use anyhow::{Context, Result};
use phoenix_config::{Config, ConfigError};
use phoenix_storage_surrealdb::{SurrealConfig, SurrealEndpoint, SurrealEngine};
use std::path::{Path, PathBuf};

fn surreal_config(config: &Config) -> Result<SurrealConfig> {
    SurrealConfig::from_settings(&config.database.surreal).map_err(anyhow::Error::msg)
}

/// Human-readable schema revision for the backup announcement.
///
/// The compile-time `SCHEMA_REVISION` deliberately stays on the base migration
/// set: staged consolidation files are not part of the unconditional boot set.
/// When the explicit opt-in is on this process has applied them, so the CLI
/// says so without changing the revision recorded in the manifest.
fn revision_label(consolidation_enabled: bool) -> String {
    use phoenix_storage_surrealdb::schema::{migrations, SCHEMA_REVISION};
    if !consolidation_enabled {
        return SCHEMA_REVISION.to_string();
    }
    let staged = migrations::consolidation_migrations(migrations::OwnerConfig::defaults())
        .last()
        .map(|migration| migration.version)
        .unwrap_or(SCHEMA_REVISION);
    format!("{SCHEMA_REVISION} (staged consolidation through {staged} active)")
}

pub async fn run_backup(path: String) -> Result<()> {
    let config = load_config()?;
    backup_with_config(&config, Path::new(&path)).await
}

pub(crate) async fn backup_with_config(config: &Config, target: &Path) -> Result<()> {
    backup_surreal(config, target).await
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
        revision_label(phoenix_storage_surrealdb::schema::migrations::consolidation_boot_enabled()),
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

pub async fn run_restore(path: String, activate: bool) -> Result<()> {
    let config = load_config()?;
    restore_with_config(&config, Path::new(&path), activate).await
}

pub(crate) fn load_config() -> Result<Config> {
    match Config::load() {
        Ok(config) => Ok(config),
        Err(ConfigError::NotFound(_)) => Ok(Config::default()),
        Err(error) => Err(error.into()),
    }
}

pub(crate) async fn restore_with_config(
    config: &Config,
    backup: &Path,
    activate: bool,
) -> Result<()> {
    restore_surreal(config, backup, activate).await
}

async fn restore_surreal(config: &Config, backup: &Path, activate: bool) -> Result<()> {
    let surreal = surreal_config(config)?;
    phoenix_storage_surrealdb::backup::verify_backup_for_target(backup, &surreal)
        .map_err(anyhow::Error::from)?;
    if activate {
        let active = match &surreal.endpoint {
            SurrealEndpoint::Local { path } => path.clone(),
            SurrealEndpoint::Remote { .. } => {
                return Err(anyhow::anyhow!(
                    "--activate requires a local [database.surreal] path; restore into a new \
                     database name and switch configuration manually for a remote target"
                ));
            }
            SurrealEndpoint::Memory => {
                return Err(anyhow::anyhow!(
                    "--activate requires a persistent local datastore; an in-memory endpoint \
                     cannot be switched or verified across restarts"
                ));
            }
        };
        let switched = phoenix_storage_surrealdb::backup::restore_backup_and_activate(
            backup, &surreal, &active,
        )
        .await
        .map_err(anyhow::Error::from)?;
        println!(
            "restored and activated SurrealDB from `{}`; old datastore quarantined at `{}`",
            backup.display(),
            switched.quarantined.display()
        );
        return Ok(());
    }
    let restored = phoenix_storage_surrealdb::backup::restore_backup(backup, &surreal)
        .await
        .map_err(anyhow::Error::from)?;
    drop(restored);
    println!(
        "restored SurrealDB `{}` from `{}`",
        surreal.endpoint.as_url(),
        backup.display()
    );
    println!(
        "the restored datastore is NOT active yet: re-run with --activate to switch it atomically, \
         or point [database.surreal] at the new location and restart the Phoenix service"
    );
    Ok(())
}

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
    Err(anyhow::anyhow!(
        "no SurrealDB backup manifest found in `{}`",
        backup.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_config::DatabaseEngine;
    use phoenix_storage_surrealdb::{SurrealCoreStore, ThreadRecord};
    use surrealdb::types::{Datetime, RecordId};

    /// The CLI prints `SCHEMA_REVISION` in the backup summary. Staged
    /// consolidation files (0026-0029) must not advance that revision just by
    /// being present in `crates/platform/storage/phoenix-storage-schema/migrations`:
    /// they only apply behind the
    /// explicit `PHOENIX_STORAGE_CONSOLIDATION=1` boot opt-in. The revision
    /// does track unconditional base files, including 0100.
    #[test]
    fn backup_revision_excludes_staged_consolidation_files() {
        assert_eq!(
            phoenix_storage_surrealdb::schema::SCHEMA_REVISION,
            phoenix_storage_surrealdb::schema::migrations::latest_base_migration_version(),
            "a staged consolidation migration leaked into SCHEMA_REVISION"
        );
    }

    fn config_for_surreal_path(path: PathBuf) -> Config {
        let mut config = Config::default();
        config.database.engine = DatabaseEngine::Surreal;
        config.database.surreal.path = Some(path.display().to_string());
        config
    }

    #[test]
    fn backup_label_keeps_the_base_revision_and_announces_staged_opt_in() {
        use phoenix_storage_surrealdb::schema::{migrations, SCHEMA_REVISION};

        assert_eq!(revision_label(false), SCHEMA_REVISION.to_string());
        let enabled = revision_label(true);
        assert!(enabled.starts_with(&SCHEMA_REVISION.to_string()));
        assert!(enabled.contains("staged consolidation"));
        assert!(enabled.contains(
            &migrations::consolidation_migrations(migrations::OwnerConfig::defaults())
                .last()
                .expect("staged migrations are embedded")
                .version
                .to_string()
        ));
        assert_eq!(
            SCHEMA_REVISION,
            migrations::latest_base_migration_version(),
            "staged files must not bump the manifest revision"
        );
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
                mode: "chat".to_string(),
                session_name: None,
                forked_from: None,
                forked_at_message_id: None,
                history_seq: 0,
                created_at: Datetime::now(),
                updated_at: Datetime::now(),
            })
            .await
            .unwrap();

        let backup = phoenix_storage_surrealdb::backup::write_backup(&source_engine, &backup_path)
            .await
            .unwrap();

        assert!(backup.bytes > 0);
        assert!(backup_path
            .join(phoenix_storage_surrealdb::backup::SNAPSHOT_NAME)
            .is_file());
        assert!(backup_path
            .join(phoenix_storage_surrealdb::backup::MANIFEST_NAME)
            .is_file());
        assert!(!backup_path.with_extension("db").exists());
        assert!(!backup_path.with_extension("json").exists());

        drop(source_engine);
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;

        restore_with_config(&restore_config, &backup_path, false)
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
