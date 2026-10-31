//! `phoenix estop` — the global pause sentinel.
//!
//! Cancelling a run stops the work in flight. The sentinel stops the work that has not
//! started: while one is holding, no new run begins. It is a stored row, so it survives
//! the restart it is most likely needed for.

use anyhow::{bail, Result};
use phoenix_config::{Config, DatabaseEngine};
use phoenix_storage_surrealdb::{estop::SCOPE_GLOBAL, EstopRepository};
use std::sync::Arc;

async fn repository(config: &Config) -> Result<Arc<dyn EstopRepository>> {
    match config.database.engine {
        DatabaseEngine::Sqlite => {
            let (store, _) = crate::exec::open_store(config, false)?;
            Ok(Arc::new(store))
        }
        DatabaseEngine::Surreal => {
            let surreal =
                phoenix_storage_surrealdb::SurrealConfig::from_settings(&config.database.surreal)
                    .map_err(anyhow::Error::msg)?;
            let repositories =
                phoenix_storage_surrealdb::SurrealRepositories::open(&surreal, "local").await?;
            Ok(repositories.estops)
        }
    }
}

/// Who the operator is, for the record.
fn operator() -> String {
    std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .ok()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "operator".to_string())
}

/// Show the sentinel that is holding, and the ones that were released.
pub async fn status(json: bool) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let repository = repository(&config).await?;
    let active = repository.global_estop().await?;
    let history = repository.list_estops(20).await?;
    if json {
        for estop in &history {
            println!(
                "{}",
                serde_json::json!({
                    "id": estop.id,
                    "scope": estop.scope,
                    "reason": estop.reason,
                    "state": estop.state,
                    "active": estop.is_active(),
                    "raised_by": estop.raised_by,
                    "created_at": estop.created_at,
                    "cleared_at": estop.cleared_at,
                })
            );
        }
        return Ok(());
    }
    match active {
        Some(estop) => println!(
            "the emergency stop is holding since {}: {} (raised by {})",
            estop.created_at, estop.reason, estop.raised_by
        ),
        None => println!("no emergency stop is holding"),
    }
    for estop in history.iter().filter(|estop| !estop.is_active()) {
        println!(
            "  released {}  {}  {}",
            estop.id,
            estop.cleared_at.clone().unwrap_or_default(),
            estop.reason
        );
    }
    Ok(())
}

/// Raise the sentinel.
pub async fn raise(reason: &str, scope: &str) -> Result<()> {
    if reason.trim().is_empty() {
        bail!(
            "the sentinel needs a reason: without one nobody can tell whether it is still needed"
        );
    }
    let config = Config::load().unwrap_or_default();
    let estop = repository(&config)
        .await?
        .raise_estop(scope, reason, &operator())
        .await?;
    if estop.scope == SCOPE_GLOBAL {
        println!("the emergency stop is holding: {}", estop.reason);
    } else {
        println!(
            "the emergency stop is holding for {}: {}",
            estop.scope, estop.reason
        );
    }
    Ok(())
}

/// Release the sentinel.
pub async fn clear(id: Option<&str>, note: Option<&str>) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let repository = repository(&config).await?;
    let id = match id {
        Some(id) => id.to_string(),
        None => match repository.global_estop().await? {
            Some(estop) => estop.id,
            None => bail!("no emergency stop is holding"),
        },
    };
    match repository.clear_estop(&id, &operator(), note).await? {
        Some(estop) => {
            println!("released {} ({})", estop.id, estop.reason);
            Ok(())
        }
        None => bail!("no emergency stop with that identifier is holding"),
    }
}
