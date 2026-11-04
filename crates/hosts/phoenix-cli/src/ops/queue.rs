//! `phoenix queue` — line up the next instruction for a thread.
//!
//! A queued message is delivered with the thread's next turn, so an operator can tell a
//! running session what to do next without interrupting it.

use anyhow::{bail, Result};
use phoenix_config::Config;
use phoenix_core::ThreadId;

/// Run `phoenix queue THREAD_ID MESSAGE` or `phoenix queue --list THREAD_ID`.
pub async fn run(thread_id: &str, message: Option<String>, list: bool) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _ephemeral) = crate::exec::open_store(&config, false).await?;
    let thread: ThreadId = thread_id
        .parse()
        .map_err(|_| anyhow::anyhow!("`{thread_id}` is not a thread id"))?;
    if list || message.is_none() {
        let queued = store.list_queued_messages(thread, 200).await?;
        if queued.is_empty() {
            println!("(nothing is queued for this thread)");
            return Ok(());
        }
        for entry in queued {
            println!(
                "[{}] {}",
                entry.id,
                entry.content.lines().next().unwrap_or("")
            );
        }
        return Ok(());
    }
    let message = message.unwrap_or_default();
    if message.trim().is_empty() {
        bail!("the queued message must not be empty");
    }
    let queued = store.queue_message(thread, &message).await?;
    println!("queued {} for thread {thread_id}", queued.id);
    Ok(())
}
