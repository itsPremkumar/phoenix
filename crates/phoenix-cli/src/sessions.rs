//! `phoenix sessions` — the cross-session plane.
//!
//! A session is a conversation. This command shows the sessions this runtime can reach,
//! the notes that have travelled between them, and the decisions a human still owes on
//! a message that is waiting.

use anyhow::Result;
use phoenix_config::{Config, DatabaseEngine};
use phoenix_storage_surrealdb::CrossSessionRepository;
use std::sync::Arc;

async fn repository(config: &Config) -> Result<Arc<dyn CrossSessionRepository>> {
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
            Ok(Arc::clone(&repositories.cross_session))
        }
    }
}

/// Run `phoenix sessions list`: the sessions this runtime can reach.
pub async fn list(json: bool) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let repository = repository(&config).await?;
    let peers = repository.list_session_peers(false).await?;
    if json {
        let payload: Vec<_> = peers
            .iter()
            .map(|peer| {
                serde_json::json!({
                    "name": peer.name,
                    "session_id": peer.session_id,
                    "mode": peer.mode,
                    "status": peer.status,
                    "machine": peer.machine_id,
                    "inbox_bound": peer.inbox_bound,
                    "last_seen_at": peer.last_seen_at,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }
    if peers.is_empty() {
        println!("no session is reachable. A session becomes reachable when it binds its inbox.");
        return Ok(());
    }
    println!(
        "{:<24} {:<14} {:<16} {:<10} {}",
        "NAME", "MODE", "MACHINE", "STATUS", "SESSION"
    );
    for peer in peers {
        println!(
            "{:<24} {:<14} {:<16} {:<10} {}",
            peer.name,
            peer.mode,
            if peer.machine_id.is_empty() {
                "-"
            } else {
                &peer.machine_id
            },
            peer.status,
            peer.session_id
        );
    }
    Ok(())
}

/// Run `phoenix sessions messages`: the notes that travelled between sessions.
pub async fn messages(json: bool) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let repository = repository(&config).await?;
    let mut messages = Vec::new();
    for peer in repository.list_session_peers(false).await? {
        messages.extend(
            repository
                .list_session_messages(&peer.session_id, 50)
                .await?,
        );
    }
    messages.sort_by(|left, right| right.created_at.cmp(&left.created_at));
    if json {
        let payload: Vec<_> = messages
            .iter()
            .map(|message| {
                serde_json::json!({
                    "id": message.id,
                    "from": message.from_name,
                    "to": message.to_name,
                    "status": message.status,
                    "reason": message.reason,
                    "body": message.body,
                    "created_at": message.created_at,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }
    if messages.is_empty() {
        println!("no message has travelled between sessions.");
        return Ok(());
    }
    for message in messages {
        println!(
            "{} -> {}  [{}]  {}",
            message.from_name,
            message.to_name,
            message.status,
            message.body.lines().next().unwrap_or_default()
        );
        if let Some(reason) = message.reason {
            println!("    {reason}");
        }
    }
    Ok(())
}

/// Run `phoenix sessions mode`: the modes, and what this configuration asks for.
pub async fn mode(json: bool) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    if json {
        let payload = serde_json::json!({
            "modes": phoenix_trust::SessionMode::all()
                .iter()
                .map(|mode| serde_json::json!({
                    "id": mode.as_str(),
                    "label": mode.label(),
                    "settable_from_settings": mode.settable_from_settings(),
                }))
                .collect::<Vec<_>>(),
            "configured_default": config
                .permissions_default_mode_request()
                .map(|mode| mode.as_str()),
            "configured_default_honoured": config.permissions_default_mode().is_some(),
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }
    println!("{:<20} {:<32} {}", "MODE", "LABEL", "SETTABLE");
    for mode in phoenix_trust::SessionMode::all() {
        println!(
            "{:<20} {:<32} {}",
            mode.as_str(),
            mode.label(),
            if mode.settable_from_settings() {
                "yes"
            } else {
                "flag only"
            }
        );
    }
    match config.permissions_default_mode_request() {
        Some(requested) => {
            let honoured = config.permissions_default_mode().is_some();
            println!();
            println!(
                "configured default: {} ({})",
                requested.as_str(),
                if honoured {
                    "in effect"
                } else {
                    "refused: it widens what the operator's rules allow, so it needs --permission-mode"
                }
            );
        }
        None => println!("\nconfigured default: none"),
    }
    Ok(())
}
