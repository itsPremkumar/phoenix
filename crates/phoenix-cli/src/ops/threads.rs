//! `phoenix threads` — inspect persisted threads.

use anyhow::{bail, Context, Result};
use phoenix_config::{Config, ConfigError, DatabaseEngine};
use phoenix_core::ThreadId;
use phoenix_storage_surrealdb::{ConversationRepository, RunRepository};
use std::sync::Arc;

struct ThreadRepositories {
    conversations: Arc<dyn ConversationRepository>,
    runs: Arc<dyn RunRepository>,
}

async fn repositories(config: &Config) -> Result<ThreadRepositories> {
    match config.database.engine {
        DatabaseEngine::Sqlite => {
            let (store, _) = crate::exec::open_store(config, false)?;
            Ok(ThreadRepositories {
                conversations: Arc::new(store.clone()),
                runs: Arc::new(store.clone()),
            })
        }
        DatabaseEngine::Surreal => {
            let surreal =
                phoenix_storage_surrealdb::SurrealConfig::from_settings(&config.database.surreal)
                    .map_err(anyhow::Error::msg)?;
            let repositories =
                phoenix_storage_surrealdb::SurrealRepositories::open(&surreal, "local").await?;
            Ok(ThreadRepositories {
                conversations: Arc::clone(&repositories.conversations),
                runs: Arc::clone(&repositories.runs),
            })
        }
    }
}

fn load_config() -> Result<Config> {
    match Config::load() {
        Ok(config) => Ok(config),
        Err(ConfigError::NotFound(_)) => Ok(Config::default()),
        Err(error) => Err(error.into()),
    }
}

pub async fn list(json: bool) -> Result<()> {
    let config = load_config()?;
    let repositories = repositories(&config).await?;
    let threads = repositories.conversations.list_threads(100).await?;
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
    let config = load_config()?;
    let repositories = repositories(&config).await?;
    let thread: ThreadId = id
        .parse()
        .with_context(|| format!("`{id}` is not a thread id"))?;
    let thread_row = repositories
        .conversations
        .get_thread(thread)
        .await?
        .ok_or_else(|| anyhow::anyhow!("thread not found"))?;
    println!("thread: {}", thread_row.id);
    println!("title:  {}", thread_row.title.unwrap_or_default());
    // The posture is part of the session's identity: the mode says what it may do, and
    // the name says how another session reaches it.
    let mode = repositories.conversations.thread_mode(thread).await?;
    println!(
        "mode:   {} ({})",
        mode,
        phoenix_trust::SessionMode::parse(&mode)
            .map(|mode| mode.label())
            .unwrap_or("an unknown posture")
    );
    let name = repositories
        .conversations
        .thread_session_name(thread)
        .await?;
    println!("name:   {}", name.unwrap_or_else(|| "-".to_string()));
    let runs = repositories.runs.list_runs_for_thread(thread, 100).await?;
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
    let config = load_config()?;
    let repositories = repositories(&config).await?;
    let thread: ThreadId = id
        .parse()
        .with_context(|| format!("`{id}` is not a thread id"))?;
    let Some(row) = repositories.conversations.get_thread(thread).await? else {
        bail!("thread `{id}` not found");
    };
    let title = row.title.unwrap_or_default();
    let updated_title = if unarchive {
        title
            .strip_prefix("[archived] ")
            .unwrap_or(&title)
            .to_string()
    } else if title.starts_with("[archived] ") {
        title
    } else {
        format!("[archived] {title}")
    };
    if !repositories
        .conversations
        .update_thread(thread, Some(&updated_title), None)
        .await?
    {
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
    let config = load_config()?;
    let repositories = repositories(&config).await?;
    let thread: ThreadId = id
        .parse()
        .with_context(|| format!("`{id}` is not a thread id"))?;
    if !repositories.conversations.delete_thread(thread).await? {
        bail!("thread `{id}` not found");
    }
    println!("deleted thread `{id}`");
    Ok(())
}

/// Run `phoenix threads export`.
pub async fn export(id: &str, format: &str, output: Option<&str>) -> Result<()> {
    let format = phoenix_storage_surrealdb::ExportFormat::parse(format).ok_or_else(|| {
        anyhow::anyhow!("`{format}` is not a known format: json, markdown or html")
    })?;
    let config = load_config()?;
    let repositories = repositories(&config).await?;
    let thread: ThreadId = id
        .parse()
        .with_context(|| format!("`{id}` is not a thread id"))?;
    let content = phoenix_storage_surrealdb::export_thread_from_repositories(
        repositories.conversations.as_ref(),
        repositories.runs.as_ref(),
        thread,
        format,
    )
    .await?;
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
    let export = phoenix_storage_surrealdb::parse_export(&content)?;
    let config = load_config()?;
    let repositories = repositories(&config).await?;
    let (thread_id, imported) = phoenix_storage_surrealdb::import_thread_from_repository(
        repositories.conversations.as_ref(),
        &export,
    )
    .await?;
    println!("imported {imported} message(s) into thread `{thread_id}`");
    Ok(())
}
