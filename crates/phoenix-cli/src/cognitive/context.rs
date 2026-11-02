//! `phoenix context` — inspect the context window archive.
//!
//! A context window is the complete set of messages the model was holding when the
//! window filled up and the conversation had to be compacted. The archive keeps those
//! windows whole, so a long-running task can be read back one window at a time.

use anyhow::{bail, Context, Result};
use phoenix_config::Config;
use phoenix_core::ThreadId;

/// List the archived windows of a thread, oldest first.
pub async fn list(thread_id: &str, limit: usize, json: bool) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _) = crate::exec::open_store(&config, false).await?;
    let id = thread_id
        .parse::<ThreadId>()
        .with_context(|| format!("`{thread_id}` is not a thread id"))?;
    let mut windows = store.list_context_windows(&id.to_string(), limit).await?;
    // The store returns the newest first; a sequence of windows reads oldest first.
    windows.reverse();
    if json {
        let payload: Vec<_> = windows
            .iter()
            .map(|window| {
                serde_json::json!({
                    "seq": window.seq,
                    "reason": window.reason,
                    "message_count": window.message_count,
                    "truncated": window.truncated,
                    "original_message_count": window.original_message_count,
                    "thread_message_count": window.thread_message_count,
                    "bytes": window.bytes,
                    "prompt": window.prompt,
                    "summary": window.summary,
                    "created_at": window.created_at,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }
    if windows.is_empty() {
        println!("no context windows have been archived for this thread");
        return Ok(());
    }
    for window in &windows {
        println!(
            "window {} ({}): {} message(s), {} byte(s), archived {}{}",
            window.seq,
            window.reason,
            window.message_count,
            window.bytes,
            window.created_at,
            if window.truncated {
                format!(
                    " — stored in part: {} of {} message(s) kept",
                    window.message_count, window.original_message_count
                )
            } else {
                String::new()
            }
        );
        if !window.prompt.is_empty() {
            println!("  request: {}", window.prompt);
        }
        if !window.summary.is_empty() {
            println!("  summary: {}", window.summary);
        }
    }
    Ok(())
}

/// Read one archived window back, message by message.
pub async fn show(
    thread_id: &str,
    window: i64,
    offset: usize,
    limit: usize,
    json: bool,
) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _) = crate::exec::open_store(&config, false).await?;
    let id = thread_id
        .parse::<ThreadId>()
        .with_context(|| format!("`{thread_id}` is not a thread id"))?;
    let row = store
        .get_context_window_at(&id.to_string(), window)
        .await?
        .ok_or_else(|| anyhow::anyhow!("this thread has no archived context window {window}"))?;
    let messages = store
        .list_context_window_messages(&row.id, offset, limit)
        .await?;
    let total = store.count_context_window_messages(&row.id).await?;
    if json {
        let payload = serde_json::json!({
            "window": {
                "seq": row.seq,
                "reason": row.reason,
                "message_count": row.message_count,
                "bytes": row.bytes,
                "prompt": row.prompt,
                "summary": row.summary,
                "created_at": row.created_at,
            },
            "total": total,
            "offset": offset,
            "data": messages
                .iter()
                .map(|message| serde_json::json!({
                    "position": message.position,
                    "role": message.role,
                    "name": message.name,
                    "content": message.content,
                }))
                .collect::<Vec<_>>(),
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }
    println!(
        "window {} ({}): {total} message(s) in total, showing {} from offset {offset}",
        row.seq,
        row.reason,
        messages.len()
    );
    if !row.prompt.is_empty() {
        println!("request: {}", row.prompt);
    }
    if !row.summary.is_empty() {
        println!("summary: {}", row.summary);
    }
    for message in &messages {
        println!(
            "\n[{}] {}{}",
            message.role,
            message.content,
            message
                .name
                .as_deref()
                .map(|name| format!(" (tool: {name})"))
                .unwrap_or_default(),
        );
    }
    Ok(())
}

/// Search every archived window of a thread.
pub async fn search(thread_id: &str, query: &str, limit: usize, json: bool) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _) = crate::exec::open_store(&config, false).await?;
    let id = thread_id
        .parse::<ThreadId>()
        .with_context(|| format!("`{thread_id}` is not a thread id"))?;
    let term = query.trim();
    if term.is_empty() {
        bail!("the search needs a term");
    }
    let (hits, strategy) = store
        .search_context_window_messages(Some(&id.to_string()), term, limit)
        .await?;
    if json {
        let payload = serde_json::json!({
            "strategy": strategy,
            "query": term,
            "data": hits
                .iter()
                .map(|hit| serde_json::json!({
                    "window_seq": hit.window_seq,
                    "role": hit.role,
                    "message_id": hit.message_id,
                    "content": hit.content,
                }))
                .collect::<Vec<_>>(),
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }
    if hits.is_empty() {
        println!("no archived window of this thread mentions `{term}`");
        return Ok(());
    }
    for hit in &hits {
        println!(
            "window {} [{}] {}: {}",
            hit.window_seq, hit.role, hit.message_id, hit.content
        );
    }
    Ok(())
}
