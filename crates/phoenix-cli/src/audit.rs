//! `phoenix audit` — the durable audit stream.
//!
//! The stream is metadata only: it records that something happened and how it ended, never
//! what was said. The cursor lets an operator read "everything since I last looked".

use anyhow::Result;
use phoenix_config::{Config, ConfigError, DatabaseEngine};
use phoenix_core::AuditKind;
use phoenix_storage_surrealdb::AuditReadRepository;
use std::sync::Arc;

use crate::cli::{AuditArgs, AuditSubcommand};

/// Run `phoenix audit`.
pub async fn run(args: AuditArgs) -> Result<()> {
    let config = match Config::load() {
        Ok(config) => config,
        Err(ConfigError::NotFound(_)) => Config::default(),
        Err(error) => return Err(error.into()),
    };
    let repository: Arc<dyn AuditReadRepository> = match config.database.engine {
        DatabaseEngine::Sqlite => {
            let (store, _) = crate::exec::open_store(&config, false)?;
            Arc::new(store)
        }
        DatabaseEngine::Surreal => {
            let surreal =
                phoenix_storage_surrealdb::SurrealConfig::from_settings(&config.database.surreal)
                    .map_err(anyhow::Error::msg)?;
            let repositories =
                phoenix_storage_surrealdb::SurrealRepositories::open(&surreal, "local").await?;
            Arc::clone(&repositories.audit)
        }
    };
    match args.command {
        AuditSubcommand::List { limit, kind, json } => {
            list(repository.as_ref(), limit, kind.as_deref(), json).await
        }
        AuditSubcommand::Show { id } => {
            let Some(row) = repository.get(&id).await? else {
                anyhow::bail!("audit event `{id}` was not found");
            };
            println!("{}", serde_json::to_string_pretty(&row.to_event())?);
            Ok(())
        }
    }
}

async fn list(
    repository: &dyn AuditReadRepository,
    limit: usize,
    kind: Option<&str>,
    json: bool,
) -> Result<()> {
    let kind = kind.and_then(AuditKind::parse);
    let rows = repository.list_recent(limit.clamp(1, 1000)).await?;
    let rows = match kind {
        Some(kind) => rows
            .into_iter()
            .filter(|row| row.kind == kind.as_str())
            .collect(),
        None => rows,
    };
    if json {
        let events = rows.iter().map(|row| row.to_event()).collect::<Vec<_>>();
        println!("{}", serde_json::to_string_pretty(&events)?);
        return Ok(());
    }
    if rows.is_empty() {
        println!("The audit stream is empty.");
        return Ok(());
    }
    println!(
        "{:<8} {:<14} {:<14} {:<12} {}",
        "SEQ", "KIND", "OUTCOME", "ACTION", "SUMMARY"
    );
    for row in &rows {
        println!(
            "{:<8} {:<14} {:<14} {:<12} {}",
            row.seq, row.kind, row.outcome, row.action, row.summary
        );
    }
    Ok(())
}
