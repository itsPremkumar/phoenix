//! Comms channels (`swarms/structs/*_channel.py` port).
//!
//! A [`CommsChannel`] is an append-only message board agents read as prior turns
//! and post to. Structures attach one channel to a shared conversation; agents
//! post tasks and final answers to it. Implementations: in-file markdown
//! ([`FileChannel`]), an in-process queue ([`QueueChannel`]), a remote HTTP board
//! ([`HttpChannel`], feature `http`), and a SurrealDB-backed board
//! ([`SurrealChannel`], feature `surrealdb`).

use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::store::{now_string, ConversationRecord, SwarmsStore};
use crate::swarms::types::generate_id;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// One posted message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommsMessage {
    pub agent_name: String,
    pub content: String,
    pub created_at: String,
}

/// Append-only message board contract.
#[async_trait]
pub trait CommsChannel: Send + Sync {
    async fn post(&self, agent_name: &str, content: &str) -> Result<()>;
    async fn messages(&self) -> Result<Vec<CommsMessage>>;
    async fn clear(&self) -> Result<()> {
        Err(SwarmsError::invalid("clear not supported for this channel"))
    }
}

// ---------------------------------------------------------------------------
// FileChannel
// ---------------------------------------------------------------------------

/// Markdown file channel: `## @{agent_name}` headers delimit messages
/// (`.md`/`.txt` paths only, matching the Python contract).
pub struct FileChannel {
    path: std::path::PathBuf,
    lock: std::sync::Arc<tokio::sync::Mutex<()>>,
}

impl FileChannel {
    pub fn new(path: impl Into<std::path::PathBuf>) -> Result<Self> {
        let path = path.into();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_lowercase);
        match ext.as_deref() {
            Some("md") | Some("txt") => {}
            _ => {
                return Err(SwarmsError::invalid(
                    "FileChannel requires a .md or .txt path",
                ))
            }
        }
        Ok(Self {
            path,
            lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
        })
    }

    fn parse(content: &str) -> Vec<CommsMessage> {
        let mut messages = Vec::new();
        let mut current: Option<(String, Vec<String>)> = None;
        for line in content.lines() {
            let trimmed = line.trim_end();
            if let Some(name) = trimmed.strip_prefix("## @") {
                if let Some((agent, body)) = current.take() {
                    messages.push(CommsMessage {
                        agent_name: agent,
                        content: body.join("\n").trim().to_owned(),
                        created_at: String::new(),
                    });
                }
                current = Some((name.trim().to_owned(), Vec::new()));
            } else if let Some((_, body)) = current.as_mut() {
                body.push(line.to_owned());
            }
        }
        if let Some((agent, body)) = current {
            messages.push(CommsMessage {
                agent_name: agent,
                content: body.join("\n").trim().to_owned(),
                created_at: String::new(),
            });
        }
        messages
    }
}

#[async_trait]
impl CommsChannel for FileChannel {
    async fn post(&self, agent_name: &str, content: &str) -> Result<()> {
        let _guard = self.lock.lock().await;
        use tokio::io::AsyncWriteExt;
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .await?;
        file.write_all(format!("## @{agent_name}\n\n{content}\n\n").as_bytes())
            .await?;
        Ok(())
    }

    async fn messages(&self) -> Result<Vec<CommsMessage>> {
        let _guard = self.lock.lock().await;
        match tokio::fs::read_to_string(&self.path).await {
            Ok(content) => Ok(Self::parse(&content)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e.into()),
        }
    }

    async fn clear(&self) -> Result<()> {
        let _guard = self.lock.lock().await;
        match tokio::fs::remove_file(&self.path).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}

// ---------------------------------------------------------------------------
// QueueChannel
// ---------------------------------------------------------------------------

/// In-process queue channel with a history (`queue.Queue` equivalent); `wait`
/// blocks until a message arrives or the timeout elapses.
pub struct QueueChannel {
    state: Arc<parking_lot::Mutex<Vec<CommsMessage>>>,
    notify: Arc<tokio::sync::Notify>,
}

impl QueueChannel {
    pub fn new() -> Self {
        Self {
            state: Arc::new(parking_lot::Mutex::new(Vec::new())),
            notify: Arc::new(tokio::sync::Notify::new()),
        }
    }

    pub async fn wait(&self, timeout: std::time::Duration) -> Option<CommsMessage> {
        let started = std::time::Instant::now();
        loop {
            {
                let state = self.state.lock();
                if let Some(message) = state.last() {
                    return Some(message.clone());
                }
            }
            if started.elapsed() >= timeout {
                return None;
            }
            let _ = tokio::time::timeout(
                timeout.saturating_sub(started.elapsed()),
                self.notify.notified(),
            )
            .await;
        }
    }
}

impl Default for QueueChannel {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl CommsChannel for QueueChannel {
    async fn post(&self, agent_name: &str, content: &str) -> Result<()> {
        self.state.lock().push(CommsMessage {
            agent_name: agent_name.to_owned(),
            content: content.to_owned(),
            created_at: now_string(),
        });
        self.notify.notify_waiters();
        Ok(())
    }

    async fn messages(&self) -> Result<Vec<CommsMessage>> {
        Ok(self.state.lock().clone())
    }

    async fn clear(&self) -> Result<()> {
        self.state.lock().clear();
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// HttpChannel (feature "http")
// ---------------------------------------------------------------------------

/// Remote HTTP board. Contract: `GET {url}` → JSON array of
/// `{"agent_name", "content"}`; `POST {url}` body `{"agent_name", "content"}`
/// appends; `DELETE {url}` clears.
#[cfg(feature = "http")]
pub struct HttpChannel {
    url: String,
    client: reqwest::Client,
}

#[cfg(feature = "http")]
impl HttpChannel {
    pub fn new(url: impl Into<String>) -> Result<Self> {
        Ok(Self {
            url: url.into(),
            client: reqwest::Client::new(),
        })
    }
}

#[cfg(feature = "http")]
#[async_trait]
impl CommsChannel for HttpChannel {
    async fn post(&self, agent_name: &str, content: &str) -> Result<()> {
        self.client
            .post(&self.url)
            .json(&serde_json::json!({"agent_name": agent_name, "content": content}))
            .send()
            .await
            .map_err(|e| SwarmsError::Http(e.to_string()))?
            .error_for_status()
            .map_err(|e| SwarmsError::Http(e.to_string()))?;
        Ok(())
    }

    async fn messages(&self) -> Result<Vec<CommsMessage>> {
        let response = self
            .client
            .get(&self.url)
            .send()
            .await
            .map_err(|e| SwarmsError::Http(e.to_string()))?
            .error_for_status()
            .map_err(|e| SwarmsError::Http(e.to_string()))?;
        let raw: Vec<CommsMessage> = response
            .json()
            .await
            .map_err(|e| SwarmsError::Http(e.to_string()))?;
        Ok(raw)
    }

    async fn clear(&self) -> Result<()> {
        self.client
            .delete(&self.url)
            .send()
            .await
            .map_err(|e| SwarmsError::Http(e.to_string()))?
            .error_for_status()
            .map_err(|e| SwarmsError::Http(e.to_string()))?;
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// SurrealChannel (feature "surrealdb")
// ---------------------------------------------------------------------------

/// SurrealDB-backed board: each channel is one `ConversationRecord` whose
/// `messages` array grows with every post (durable, shared across hosts).
#[cfg(feature = "surrealdb")]
pub struct SurrealChannel {
    store: Arc<dyn SwarmsStore>,
    channel_name: String,
    conversation_id: String,
    lock: std::sync::Arc<tokio::sync::Mutex<()>>,
}

#[cfg(feature = "surrealdb")]
impl SurrealChannel {
    pub fn new(store: Arc<dyn SwarmsStore>, channel_name: impl Into<String>) -> Self {
        let channel_name = channel_name.into();
        Self {
            store,
            conversation_id: generate_id("channel"),
            channel_name,
            lock: std::sync::Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    fn to_message(value: &serde_json::Value) -> Option<CommsMessage> {
        Some(CommsMessage {
            agent_name: value.get("role")?.as_str()?.to_owned(),
            content: value.get("content")?.as_str()?.to_owned(),
            created_at: value
                .get("timestamp")
                .and_then(|t| t.as_str())
                .unwrap_or_default()
                .to_owned(),
        })
    }

    fn to_row(message: &CommsMessage) -> serde_json::Value {
        serde_json::json!({
            "role": message.agent_name,
            "content": message.content,
            "timestamp": message.created_at,
        })
    }
}

#[cfg(feature = "surrealdb")]
#[async_trait]
impl CommsChannel for SurrealChannel {
    async fn post(&self, agent_name: &str, content: &str) -> Result<()> {
        let _guard = self.lock.lock().await;
        let mut rows = self.messages().await?;
        rows.push(CommsMessage {
            agent_name: agent_name.to_owned(),
            content: content.to_owned(),
            created_at: now_string(),
        });
        self.store
            .put_conversation(&ConversationRecord {
                conversation_id: self.conversation_id.clone(),
                name: format!("channel:{}", self.channel_name),
                swarm_type: None,
                run_id: None,
                messages: rows.iter().map(Self::to_row).collect(),
                created_at: now_string(),
                updated_at: now_string(),
            })
            .await
    }

    async fn messages(&self) -> Result<Vec<CommsMessage>> {
        let _guard = self.lock.lock().await;
        match self.store.get_conversation(&self.conversation_id).await? {
            Some(record) => Ok(record
                .messages
                .iter()
                .filter_map(Self::to_message)
                .collect()),
            None => Ok(Vec::new()),
        }
    }

    async fn clear(&self) -> Result<()> {
        let _guard = self.lock.lock().await;
        self.store.delete_conversation(&self.conversation_id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn file_channel_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("board.md");
        let channel = FileChannel::new(&path).unwrap();
        channel.post("alpha", "first message").await.unwrap();
        channel.post("beta", "second message").await.unwrap();
        let messages = channel.messages().await.unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].agent_name, "alpha");
        assert_eq!(messages[1].content, "second message");
        channel.clear().await.unwrap();
        assert!(channel.messages().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn queue_channel_posts_and_clears() {
        let channel = QueueChannel::new();
        channel.post("alpha", "hello").await.unwrap();
        let messages = channel.messages().await.unwrap();
        assert_eq!(messages.len(), 1);
        channel.clear().await.unwrap();
        assert!(channel.messages().await.unwrap().is_empty());
    }
}
