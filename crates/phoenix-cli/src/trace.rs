//! `phoenix trace THREAD_ID` — replay persisted rollout events for a thread.

use anyhow::{Context, Result};
use phoenix_config::{Config, ConfigError, DatabaseEngine};
use phoenix_core::ThreadId;
use phoenix_storage_surrealdb::RunRepository;
use std::sync::Arc;

pub async fn run(thread_id: &str, json: bool) -> Result<()> {
    let config = match Config::load() {
        Ok(config) => config,
        Err(ConfigError::NotFound(_)) => Config::default(),
        Err(error) => return Err(error.into()),
    };
    let repository: Arc<dyn RunRepository> = match config.database.engine {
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
            Arc::clone(&repositories.runs)
        }
    };
    let thread: ThreadId = thread_id
        .parse()
        .with_context(|| format!("`{thread_id}` is not a thread id"))?;
    let runs = repository.list_runs_for_thread(thread, 500).await?;
    if runs.is_empty() {
        println!("no runs recorded for thread {thread}");
        return Ok(());
    }
    for run in runs {
        let run_id: phoenix_core::RunId = run
            .id
            .parse()
            .with_context(|| format!("invalid run id `{}`", run.id))?;
        if !json {
            println!("run {} ({})", run.id, run.state);
        }
        let mut after_seq = 0_i64;
        loop {
            let events = repository
                .list_events_after(run_id, after_seq, 1_000)
                .await?;
            if events.is_empty() {
                break;
            }
            for event in &events {
                if json {
                    println!(
                        "{}",
                        serde_json::json!({
                            "run_id": event.run_id,
                            "seq": event.seq,
                            "kind": event.kind,
                            "severity": event.severity,
                            "message": event.message,
                            "payload": event.payload,
                            "created_at": event.created_at,
                        })
                    );
                } else {
                    println!("  [{}] {}", event.kind, event.payload);
                }
            }
            after_seq = events.last().expect("non-empty event page").seq;
            if events.len() < 1_000 {
                break;
            }
        }
    }
    Ok(())
}
