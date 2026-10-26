//! The `phoenix migrate-surreal` command.
//!
//! Copies the SQLite compatibility database into the SurrealDB engine configured
//! under `[database.surreal]`. This is the cutover path for an installation that
//! wants `database.engine = "surreal"`: the SQLite file is the migration source,
//! and this command is the only supported way to carry its rows across.
//!
//! The command is read-only on the SQLite side and idempotent on the SurrealDB
//! side (rows are keyed by their source ids), but it must not race a live server
//! that owns the same datastore: stop `phoenix serve` first when the engine is a
//! local directory.

use anyhow::{Context, Result};
use phoenix_config::Config;
use phoenix_storage_surrealdb::{migrate_sqlite, SurrealConfig, SurrealEngine};
use std::path::PathBuf;

/// `phoenix migrate-surreal`.
pub async fn run() -> Result<()> {
    let config = Config::load().context("load phoenix.toml")?;
    let sqlite = PathBuf::from(&config.database.url);
    if !sqlite.is_file() {
        return Err(anyhow::anyhow!(
            "the SQLite database `{}` does not exist; nothing to migrate",
            sqlite.display()
        ));
    }
    let surreal =
        SurrealConfig::from_phoenix_database(&config.database).map_err(anyhow::Error::msg)?;
    println!(
        "migrating `{}` into SurrealDB `{}` (namespace `{}`, database `{}`)",
        sqlite.display(),
        surreal.endpoint.as_url(),
        surreal.namespace,
        surreal.database
    );
    println!("stop `phoenix serve` before migrating a local datastore that it owns");
    let engine = SurrealEngine::open(&surreal)
        .await
        .map_err(anyhow::Error::from)?;
    let report = migrate_sqlite(&sqlite, &engine)
        .await
        .map_err(anyhow::Error::from)?;
    for (table, count) in &report.rows {
        if *count > 0 {
            println!("moved {count} rows: {table}");
        }
    }
    for (table, count) in &report.archived_rows {
        if *count > 0 {
            println!("archived {count} rows: {table}");
        }
    }
    for (table, reason) in &report.skipped {
        println!("skipped {table}: {reason}");
    }
    println!(
        "{} rows handled ({} moved, {} archived)",
        report.total(),
        report.rows.values().sum::<usize>(),
        report.archived_rows.values().sum::<usize>()
    );
    if matches!(
        config.database.engine,
        phoenix_config::DatabaseEngine::Sqlite
    ) {
        println!("set `engine = \"surreal\"` under [database] to run on SurrealDB");
    }
    Ok(())
}
