//! `phoenix repair` — the repair queue and the failure classifier.
//!
//! The self-healing loop is bounded, and when the bound is reached or the failure is one
//! no automatic fix is known for, the work is handed to a human rather than dropped.
//! This command is that handoff from the terminal.

use anyhow::Result;
use phoenix_config::{Config, DatabaseEngine};
use phoenix_orchestrator::repair;
use phoenix_storage_surrealdb::RepairRepository;
use std::sync::Arc;

async fn repository(config: &Config) -> Result<Arc<dyn RepairRepository>> {
    match config.database.engine {
        DatabaseEngine::Sqlite => {
            let (store, _) = crate::exec::open_store(config, false)?;
            Ok(Arc::new(store))
        }
        DatabaseEngine::Surreal => {
            let surreal =
                phoenix_storage_surrealdb::SurrealConfig::from_settings(&config.database.surreal).map_err(phoenix_core::PhoenixError::Config)?;
            let repositories =
                phoenix_storage_surrealdb::SurrealRepositories::open(&surreal, "local").await?;
            Ok(repositories.repair)
        }
    }
}

/// The handoffs waiting for a human.
pub async fn queue(json: bool) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let handoffs = repository(&config)
        .await?
        .list_handoffs(Some("open"), 100)
        .await?;
    if json {
        for handoff in &handoffs {
            println!(
                "{}",
                serde_json::json!({
                    "id": handoff.id,
                    "loop_id": handoff.loop_id,
                    "reason": handoff.reason,
                    "summary": handoff.summary,
                    "attempts": handoff.attempts,
                    "created_at": handoff.created_at,
                })
            );
        }
        return Ok(());
    }
    if handoffs.is_empty() {
        println!("no repair is waiting for a human");
        return Ok(());
    }
    println!("{} repair(s) waiting for a human:", handoffs.len());
    for handoff in &handoffs {
        println!(
            "  {}  {:<28} {} attempt(s)  {}",
            handoff.id, handoff.reason, handoff.attempts, handoff.created_at
        );
        println!("      {}", handoff.summary);
    }
    Ok(())
}

/// Close a handoff somebody has picked up.
pub async fn resolve(id: &str, resolution: &str) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let repository = repository(&config).await?;
    let owner = std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .ok()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "operator".to_string());
    match repository.resolve_handoff(id, &owner, resolution).await? {
        Some(handoff) => {
            println!("closed {} ({})", handoff.id, handoff.reason);
            Ok(())
        }
        None => anyhow::bail!("no open repair with that identifier"),
    }
}

/// Classify what a test run printed, and say whether a fix is known.
pub fn classify(output: &str) -> Result<()> {
    let class = repair::classify_output(output);
    let fix = repair::propose_fix(class, output);
    println!("class:   {}", class.as_str());
    println!("rule:    {}", class.rule());
    println!("retryable: {}", class.is_retryable());
    println!("needs human: {}", class.needs_human());
    match fix {
        Some(fix) => println!("fix:     {} ({})", fix.description, fix.command),
        None => println!("fix:     none known for this failure"),
    }
    let summary = repair::summarize(output, 8);
    if !summary.is_empty() {
        println!("---");
        println!("{summary}");
    }
    Ok(())
}
