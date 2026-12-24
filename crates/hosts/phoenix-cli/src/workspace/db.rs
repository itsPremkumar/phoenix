use anyhow::Result;
use phoenix_storage_surrealdb::{MigrationStatus, SurrealConfig, SurrealEngine};
use std::path::Path;

use crate::cli::{DbArgs, DbSubcommand};
use crate::config::load_config;

/// The database and the binary agree and nothing is pending.
pub const EXIT_OK: i32 = 0;
/// The database is usable but has pending migrations.
pub const EXIT_MIGRATION_REQUIRED: i32 = 1;
/// The database cannot be used by this binary (schema drift, or an unsafe request).
pub const EXIT_INCOMPATIBLE: i32 = 2;

pub async fn run(args: DbArgs) -> Result<i32> {
    let config = load_config()?;
    let surreal =
        SurrealConfig::from_settings(&config.database.surreal).map_err(anyhow::Error::msg)?;
    match args.command {
        DbSubcommand::Status => status(&surreal).await,
        DbSubcommand::Migrate { backup, no_backup } => {
            migrate(&surreal, backup.as_deref().map(Path::new), no_backup).await
        }
    }
}

fn status_exit_code(status: &MigrationStatus) -> i32 {
    if status.drift.is_some() {
        EXIT_INCOMPATIBLE
    } else if status.pending.is_empty() && status.pending_data_backfills.is_empty() {
        EXIT_OK
    } else {
        EXIT_MIGRATION_REQUIRED
    }
}

fn print_status(endpoint: &str, status: &MigrationStatus) {
    println!("database:  {endpoint}");
    println!(
        "applied:   {} migration(s); database at version {}",
        status.applied.len(),
        status.database_latest()
    );
    println!(
        "binary:    supports through version {}",
        status.supported_latest
    );
    if status.pending.is_empty() && status.pending_data_backfills.is_empty() {
        println!("pending:   none");
    } else {
        if !status.pending.is_empty() {
            let versions = status
                .pending
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            println!("pending:   {versions}");
        }
        if !status.pending_data_backfills.is_empty() {
            let groups = status
                .pending_data_backfills
                .iter()
                .map(|(version, group)| format!("{version}/{group}"))
                .collect::<Vec<_>>()
                .join(", ");
            println!("backfills: {groups} (run `phoenix db migrate`)");
        }
    }
    match &status.drift {
        Some(drift) => eprintln!("incompatible: {drift}"),
        None if status.pending.is_empty() && status.pending_data_backfills.is_empty() => {
            println!("state:     up to date")
        }
        None => println!("state:     migrations pending; run `phoenix db migrate --backup <dir>`"),
    }
}

async fn status(surreal: &SurrealConfig) -> Result<i32> {
    let engine = SurrealEngine::open_for_verification(surreal)
        .await
        .map_err(anyhow::Error::from)?;
    let status = engine
        .migration_status()
        .await
        .map_err(anyhow::Error::from)?;
    print_status(&surreal.endpoint.as_url(), &status);
    Ok(status_exit_code(&status))
}

async fn migrate(surreal: &SurrealConfig, backup: Option<&Path>, no_backup: bool) -> Result<i32> {
    // Preflight first: never mutate a database this binary cannot use.
    let inspection = SurrealEngine::open_for_verification(surreal)
        .await
        .map_err(anyhow::Error::from)?;
    let before = inspection
        .migration_status()
        .await
        .map_err(anyhow::Error::from)?;
    print_status(&surreal.endpoint.as_url(), &before);
    if let Some(drift) = &before.drift {
        eprintln!("refusing to migrate: the database is not compatible with this binary: {drift}");
        return Ok(EXIT_INCOMPATIBLE);
    }
    if before.pending.is_empty() && before.pending_data_backfills.is_empty() {
        println!("nothing to migrate; the schema is up to date");
        return Ok(EXIT_OK);
    }
    match backup {
        Some(target) => {
            let report = phoenix_storage_surrealdb::backup::write_backup(&inspection, target)
                .await
                .map_err(anyhow::Error::from)?;
            println!(
                "backup written to `{}` ({} bytes; manifest `{}`)",
                report.snapshot.display(),
                report.bytes,
                report.manifest.display()
            );
        }
        None if no_backup => {
            eprintln!("warning: migrating without a backup (--no-backup)");
        }
        None => {
            eprintln!(
                "refusing to migrate without a backup: pass --backup <dir> (recommended) \
                 or --no-backup"
            );
            return Ok(EXIT_INCOMPATIBLE);
        }
    }
    drop(inspection);
    // The same runner the server uses at startup, plus the data backfills a
    // normal boot deliberately leaves for this explicit release step.
    let engine = SurrealEngine::open_for_migration(surreal)
        .await
        .map_err(anyhow::Error::from)?;
    let backfills = engine
        .apply_pending_data_backfills()
        .await
        .map_err(anyhow::Error::from)?;
    if backfills > 0 {
        println!("{backfills} data backfill group(s) applied");
    }
    let after = engine
        .migration_status()
        .await
        .map_err(anyhow::Error::from)?;
    println!(
        "migrations applied; database is at version {}",
        after.database_latest()
    );
    Ok(EXIT_OK)
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_storage_surrealdb::schema::migrations::{AppliedMigration, MigrationDrift};

    fn applied(version: u32, name: &str) -> AppliedMigration {
        AppliedMigration {
            version,
            name: name.to_string(),
            checksum: "0".repeat(64),
        }
    }

    fn status(
        applied: Vec<AppliedMigration>,
        pending: Vec<u32>,
        drift: Option<MigrationDrift>,
    ) -> MigrationStatus {
        MigrationStatus {
            applied,
            supported_latest: 101,
            pending,
            pending_data_backfills: Vec::new(),
            drift,
        }
    }

    #[test]
    fn an_up_to_date_database_exits_zero() {
        let status = status(
            vec![applied(101, "0101_task_legacy_defaults")],
            Vec::new(),
            None,
        );
        assert_eq!(status_exit_code(&status), EXIT_OK);
        assert_eq!(status.database_latest(), 101);
    }

    #[test]
    fn pending_migrations_ask_for_an_explicit_migrate() {
        let status = status(
            vec![applied(100, "0100_usage_cost_micros_optional")],
            vec![101],
            None,
        );
        assert_eq!(status_exit_code(&status), EXIT_MIGRATION_REQUIRED);
    }

    #[test]
    fn pending_data_backfills_ask_for_an_explicit_migrate() {
        let mut status = status(
            vec![applied(106, "0106_memory_item_defaults")],
            Vec::new(),
            None,
        );
        assert_eq!(status_exit_code(&status), EXIT_OK);
        status.pending_data_backfills = vec![(106, 0)];
        assert_eq!(status_exit_code(&status), EXIT_MIGRATION_REQUIRED);
    }

    #[test]
    fn a_database_ahead_of_the_binary_is_incompatible() {
        let status = status(
            vec![applied(102, "0102_future")],
            Vec::new(),
            Some(MigrationDrift::UnknownVersion(102)),
        );
        assert_eq!(status_exit_code(&status), EXIT_INCOMPATIBLE);
        assert!(!status.is_compatible());
    }
}
