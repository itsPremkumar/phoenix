//! `phoenix trace THREAD_ID` — replay persisted rollout events for a thread.

use anyhow::{Context, Result};
use phoenix_config::Config;
use phoenix_core::ThreadId;
use phoenix_storage::Store;

pub async fn run(thread_id: &str, json: bool) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _) = crate::exec::open_store(&config, false)?;
    let thread: ThreadId = thread_id
        .parse()
        .with_context(|| format!("`{thread_id}` is not a thread id"))?;
    let runs = store.list_runs_for_thread(thread, 500).await?;
    if runs.is_empty() {
        println!("no runs recorded for thread {thread}");
        return Ok(());
    }
    for run in runs {
        let run_id: phoenix_core::RunId = run
            .id
            .parse()
            .with_context(|| format!("invalid run id `{}`", run.id))?;
        if json {
            let events = store.list_events(run_id, 10_000).await?;
            for event in events {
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
            }
        } else {
            println!("run {} ({})", run.id, run.state);
            let events = store.list_events(run_id, 10_000).await?;
            for event in events {
                println!("  [{}] {}", event.kind, event.payload);
            }
        }
    }
    Ok(())
}
