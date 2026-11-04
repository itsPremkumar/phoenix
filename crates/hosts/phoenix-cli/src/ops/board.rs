//! `phoenix board` — read and post inter-agent board messages.

use anyhow::{bail, Result};
use phoenix_config::Config;
use phoenix_core::{TaskId, ThreadId};

/// Run `phoenix board list`.
pub async fn list(thread: Option<&str>, task: Option<&str>, json: bool) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _) = crate::exec::open_store(&config, false).await?;
    let thread_id = match thread {
        Some(id) => Some(
            id.parse::<ThreadId>()
                .map_err(|_| anyhow::anyhow!("`{id}` is not a thread id"))?,
        ),
        None => None,
    };
    let task_id = match task {
        Some(id) => Some(
            id.parse::<TaskId>()
                .map_err(|_| anyhow::anyhow!("`{id}` is not a task id"))?,
        ),
        None => None,
    };
    let messages = store.list_board_messages(thread_id, task_id, 100).await?;
    if json {
        let payload: Vec<_> = messages
            .iter()
            .map(|message| {
                serde_json::json!({
                    "id": message.id,
                    "thread_id": message.thread_id,
                    "task_id": message.task_id,
                    "topic": message.topic,
                    "from_agent": message.from_agent,
                    "content": message.content,
                    "status": message.status,
                    "created_at": message.created_at,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }
    if messages.is_empty() {
        println!("(the board is empty)");
        return Ok(());
    }
    for message in messages {
        println!(
            "[{}] {} {} :: {}",
            message.status,
            message.topic,
            message.from_agent.as_deref().unwrap_or("-"),
            message.content.lines().next().unwrap_or("")
        );
    }
    Ok(())
}

/// Run `phoenix board post`.
pub async fn post(
    thread: Option<&str>,
    task: Option<&str>,
    topic: &str,
    from: Option<&str>,
    content: &str,
) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _) = crate::exec::open_store(&config, false).await?;
    let thread_id = match thread {
        Some(id) => Some(
            id.parse::<ThreadId>()
                .map_err(|_| anyhow::anyhow!("`{id}` is not a thread id"))?,
        ),
        None => None,
    };
    let task_id = match task {
        Some(id) => Some(
            id.parse::<TaskId>()
                .map_err(|_| anyhow::anyhow!("`{id}` is not a task id"))?,
        ),
        None => None,
    };
    if thread_id.is_none() && task_id.is_none() {
        bail!("a board message needs --thread or --task");
    }
    let message = store
        .post_board_message(thread_id, task_id, topic, from, content)
        .await?;
    println!("posted {} on topic `{}`", message.id, message.topic);
    Ok(())
}
