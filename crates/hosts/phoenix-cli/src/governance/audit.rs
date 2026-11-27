use anyhow::Result;
pub use phoenix_config::DatabaseEngine;
use phoenix_config::{Config, ConfigError};
use phoenix_core::AuditKind;
use phoenix_storage_surrealdb::AuditReadRepository;
use std::sync::Arc;

use crate::cli::{AuditArgs, AuditSubcommand};

pub async fn run(args: AuditArgs) -> Result<()> {
    let config = match Config::load() {
        Ok(config) => config,
        Err(ConfigError::NotFound(_)) => Config::default(),
        Err(error) => return Err(error.into()),
    };
    // The CLI has no HTTP principal; its owner is the configured local owner
    // (owner.json / PHOENIX_LOCAL_OWNER_SCOPE), not a hard-coded literal.
    let owner = phoenix_storage_surrealdb::configured_owner();
    let surreal = phoenix_storage_surrealdb::SurrealConfig::from_settings(&config.database.surreal)
        .map_err(anyhow::Error::msg)?;
    let repositories =
        phoenix_storage_surrealdb::SurrealRepositories::open(&surreal, &owner).await?;
    let repository: Arc<dyn AuditReadRepository> = Arc::clone(&repositories.audit);
    match args.command {
        AuditSubcommand::List { limit, kind, json } => {
            list(repository.as_ref(), &owner, limit, kind.as_deref(), json).await
        }
        AuditSubcommand::Show { id } => {
            let Some(row) = repository.get_for_owner(&owner, &id).await? else {
                anyhow::bail!("audit event `{id}` was not found");
            };
            println!("{}", serde_json::to_string_pretty(&row.to_event())?);
            Ok(())
        }
    }
}

async fn list(
    repository: &dyn AuditReadRepository,
    owner: &str,
    limit: usize,
    kind: Option<&str>,
    json: bool,
) -> Result<()> {
    let kind = kind.and_then(AuditKind::parse);
    let rows = repository
        .list_recent_for_owner(owner, limit.clamp(1, 1000))
        .await?;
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
