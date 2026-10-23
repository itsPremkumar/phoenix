//! `phoenix threads` — inspect persisted threads.

use anyhow::{bail, Context, Result};
use phoenix_config::Config;
use phoenix_core::ThreadId;

pub async fn list(json: bool) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _) = crate::exec::open_store(&config, false)?;
    let threads = store.list_threads(100).await?;
    if json {
        let payload: Vec<_> = threads
            .iter()
            .map(|thread| {
                serde_json::json!({
                    "id": thread.id,
                    "title": thread.title,
                    "updated_at": thread.updated_at,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }
    println!("{:<40} {:<24} {}", "ID", "TITLE", "UPDATED");
    for thread in threads {
        println!(
            "{:<40} {:<24} {}",
            thread.id,
            thread.title.unwrap_or_default(),
            thread.updated_at
        );
    }
    Ok(())
}

pub async fn show(id: &str) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _) = crate::exec::open_store(&config, false)?;
    let thread: ThreadId = id
        .parse()
        .with_context(|| format!("`{id}` is not a thread id"))?;
    let thread_row = store
        .get_thread(thread)
        .await?
        .ok_or_else(|| anyhow::anyhow!("thread not found"))?;
    println!("thread: {}", thread_row.id);
    println!("title:  {}", thread_row.title.unwrap_or_default());
    // The posture is part of the session's identity: the mode says what it may do, and
    // the name says how another session reaches it.
    let mode = store.thread_mode(&thread_row.id).await.unwrap_or_default();
    println!(
        "mode:   {} ({})",
        mode,
        phoenix_trust::SessionMode::parse(&mode)
            .map(|mode| mode.label())
            .unwrap_or("an unknown posture")
    );
    let name = store
        .thread_session_name(&thread_row.id)
        .await
        .unwrap_or(None);
    println!("name:   {}", name.unwrap_or_else(|| "-".to_string()));
    let runs = store.list_runs_for_thread(thread, 100).await?;
    println!("runs:   {}", runs.len());
    for run in runs {
        println!(
            "  {} ({}) {}",
            run.id,
            run.state,
            run.model.unwrap_or_default()
        );
    }
    Ok(())
}

/// Run `phoenix threads archive` (or `unarchive`).
pub async fn archive(id: &str, unarchive: bool) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _) = crate::exec::open_store(&config, false)?;
    let thread: ThreadId = id
        .parse()
        .with_context(|| format!("`{id}` is not a thread id"))?;
    let changed = if unarchive {
        store.unarchive_thread(thread).await?
    } else {
        store.archive_thread(thread).await?
    };
    if !changed {
        bail!("thread `{id}` not found");
    }
    println!(
        "{} thread `{id}`",
        if unarchive { "restored" } else { "archived" }
    );
    Ok(())
}

/// Run `phoenix threads delete`.
pub async fn delete(id: &str) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _) = crate::exec::open_store(&config, false)?;
    let thread: ThreadId = id
        .parse()
        .with_context(|| format!("`{id}` is not a thread id"))?;
    if !store.delete_thread(thread).await? {
        bail!("thread `{id}` not found");
    }
    println!("deleted thread `{id}`");
    Ok(())
}

/// Run `phoenix threads export`.
pub async fn export(id: &str, format: &str, output: Option<&str>) -> Result<()> {
    let format = phoenix_storage::ExportFormat::parse(format).ok_or_else(|| {
        anyhow::anyhow!("`{format}` is not a known format: json, markdown or html")
    })?;
    let config = Config::load().unwrap_or_default();
    let (store, _) = crate::exec::open_store(&config, false)?;
    let thread: ThreadId = id
        .parse()
        .with_context(|| format!("`{id}` is not a thread id"))?;
    let content = phoenix_storage::export_thread(&store, thread, format).await?;
    match output {
        Some(path) => {
            std::fs::write(path, content).with_context(|| format!("cannot write `{path}`"))?;
            println!("wrote {path}");
        }
        None => {
            print!("{content}");
            if !content.ends_with('\n') {
                println!();
            }
        }
    }
    Ok(())
}

/// Run `phoenix threads import`.
pub async fn import(file: &str) -> Result<()> {
    let content = std::fs::read_to_string(file).with_context(|| format!("cannot read `{file}`"))?;
    let export = phoenix_storage::parse_export(&content)?;
    let config = Config::load().unwrap_or_default();
    let (store, _) = crate::exec::open_store(&config, false)?;
    let (thread_id, imported) = phoenix_storage::import_thread(&store, &export).await?;
    println!("imported {imported} message(s) into thread `{thread_id}`");
    Ok(())
}
