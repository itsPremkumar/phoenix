//! SurrealDB 4.0 `LIVE SELECT` push hub for Bot Mode, Company OS, Projects, and Swarms.
//!
//! In `surrealdb 4.0.1`, `db.select(table).live()` wires the engine's internal
//! `subscribe_live` notification stream on both embedded `kv-mem` / `kv-surrealkv`
//! and remote `ws://` datastores, whereas `db.query("LIVE SELECT ... WHERE ...")`
//! does not expose a public notification receiver. This module subscribes via
//! `db.select(table).live()` and applies owner/scope/project/swarm filtering in Rust.

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use surrealdb::types::{Action, Value as SdkValue};
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;
use tracing::{debug, warn};

use crate::engine::SurrealEngine;
use crate::error::{SurrealError, SurrealResult};

/// Filter applied to live notifications before delivery to a bot or service.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveScopeFilter {
    #[serde(default)]
    pub owner_id: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub swarm_id: Option<String>,
}

impl LiveScopeFilter {
    pub fn for_owner(owner_id: impl Into<String>) -> Self {
        Self {
            owner_id: Some(owner_id.into()),
            ..Default::default()
        }
    }

    pub fn matches(&self, record: &Json) -> bool {
        if let Some(expected) = self.owner_id.as_deref() {
            if record.get("owner_id").and_then(|v| v.as_str()) != Some(expected) {
                return false;
            }
        }
        if let Some(expected) = self.scope.as_deref() {
            if record.get("scope").and_then(|v| v.as_str()) != Some(expected) {
                return false;
            }
        }
        if let Some(expected) = self.project_id.as_deref() {
            let pid = record.get("project_id").and_then(|v| v.as_str());
            let matches_exact = pid == Some(expected);
            let matches_suffixed = pid.is_some_and(|v| v.ends_with(&format!(":{expected}")));
            if !matches_exact && !matches_suffixed {
                return false;
            }
        }
        if let Some(expected) = self.swarm_id.as_deref() {
            let sid = record.get("swarm_id").and_then(|v| v.as_str());
            let matches_exact = sid == Some(expected);
            let matches_suffixed = sid.is_some_and(|v| v.ends_with(&format!(":{expected}")));
            if !matches_exact && !matches_suffixed {
                return false;
            }
        }
        true
    }
}

/// Action type emitted by a SurrealDB live query.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LiveAction {
    Create,
    Update,
    Delete,
}

/// A filtered live record event pushed from SurrealDB to collaborating bots.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveRecordEvent {
    pub table: String,
    pub action: LiveAction,
    pub record: Json,
}

/// Handle to a running `db.select(table).live()` subscription.
/// Dropping the handle aborts the background forwarder and closes the stream.
pub struct LiveSubscription {
    pub table: String,
    pub events: mpsc::Receiver<LiveRecordEvent>,
    task: JoinHandle<()>,
}

impl Drop for LiveSubscription {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Multi-subscriber broadcast hub for one SurrealDB table.
/// Allows multiple bots in a Company/Project/Swarm to share a single live query.
pub struct SharedTableLiveHub {
    pub table: String,
    sender: broadcast::Sender<LiveRecordEvent>,
    task: JoinHandle<()>,
}

impl Drop for SharedTableLiveHub {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl SharedTableLiveHub {
    /// Open a shared `db.select(table).live()` stream fanning out to all subscribers.
    pub async fn start(
        engine: &SurrealEngine,
        table: impl Into<String>,
        channel_capacity: usize,
    ) -> SurrealResult<Self> {
        let table = table.into();
        let mut notifications: surrealdb::Stream<Vec<SdkValue>> = engine
            .db()
            .select(table.as_str())
            .live()
            .await
            .map_err(|e| SurrealError::Query(format!("cannot open live select on `{table}`: {e}")))?;

        let (sender, _) = broadcast::channel(channel_capacity.max(16));
        let tx = sender.clone();
        let table_name = table.clone();

        let task = tokio::spawn(async move {
            while let Some(item) = notifications.next().await {
                match item {
                    Ok(notification) => {
                        let action = match notification.action {
                            Action::Create => LiveAction::Create,
                            Action::Update => LiveAction::Update,
                            Action::Delete => LiveAction::Delete,
                            Action::Killed => {
                                debug!(table = %table_name, "live select stream killed");
                                break;
                            }
                            _ => continue,
                        };
                        let record = notification.data.into_json_value();
                        let _ = tx.send(LiveRecordEvent {
                            table: table_name.clone(),
                            action,
                            record,
                        });
                    }
                    Err(error) => {
                        warn!(table = %table_name, error = %error, "live select stream error");
                        break;
                    }
                }
            }
        });

        Ok(Self {
            table,
            sender,
            task,
        })
    }

    /// Subscribe to this table's live events, optionally filtered by owner/scope/project/swarm.
    pub fn subscribe(&self, filter: LiveScopeFilter) -> mpsc::Receiver<LiveRecordEvent> {
        let mut rx = self.sender.subscribe();
        let (tx, out) = mpsc::channel(128);
        tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(ev) => {
                        if filter.matches(&ev.record) && tx.send(ev).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(skipped)) => {
                        warn!(skipped, "shared live hub subscriber lagged");
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        });
        out
    }
}

/// Open a dedicated filtered `db.select(table).live()` subscription for a single consumer.
pub async fn subscribe_table_live(
    engine: &SurrealEngine,
    table: impl Into<String>,
    filter: LiveScopeFilter,
    buffer: usize,
) -> SurrealResult<LiveSubscription> {
    let table = table.into();
    let mut notifications: surrealdb::Stream<Vec<SdkValue>> = engine
        .db()
        .select(table.as_str())
        .live()
        .await
        .map_err(|e| SurrealError::Query(format!("cannot open live select on `{table}`: {e}")))?;

    let (tx, events) = mpsc::channel(buffer.max(16));
    let table_name = table.clone();

    let task = tokio::spawn(async move {
        while let Some(item) = notifications.next().await {
            match item {
                Ok(notification) => {
                    let action = match notification.action {
                        Action::Create => LiveAction::Create,
                        Action::Update => LiveAction::Update,
                        Action::Delete => LiveAction::Delete,
                        Action::Killed => break,
                        _ => continue,
                    };
                    let record = notification.data.into_json_value();
                    if !filter.matches(&record) {
                        continue;
                    }
                    if tx
                        .send(LiveRecordEvent {
                            table: table_name.clone(),
                            action,
                            record,
                        })
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                Err(error) => {
                    warn!(table = %table_name, error = %error, "live select error");
                    break;
                }
            }
        }
    });

    Ok(LiveSubscription {
        table,
        events,
        task,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SurrealConfig;
    use crate::engine::{value, SurrealEngine};
    use std::time::Duration;

    #[tokio::test]
    async fn live_subscription_delivers_filtered_project_handoff_events() {
        let engine = SurrealEngine::open(SurrealConfig::memory()).await.unwrap();
        let mut sub = subscribe_table_live(
            &engine,
            "project_handoff",
            LiveScopeFilter::for_owner("alice"),
            32,
        )
        .await
        .unwrap();

        // Create a project first to satisfy record<project> FK.
        engine
            .execute_with(
                "CREATE project:p1 CONTENT { record_id: 'p1', owner_id: 'alice', name: 'Alpha', status: 'active', created_at: time::now(), updated_at: time::now() };",
                vec![],
            )
            .await
            .unwrap();

        // Write a handoff for another owner (must be filtered out) and for alice (must arrive).
        engine
            .execute_with(
                "CREATE project_handoff:h_bob CONTENT { record_id: 'h_bob', owner_id: 'bob', project_id: project:p1, from_agent: 'bot1', to_agent: 'bot2', summary: 'ignore me', context: '{}', state: 'offered', created_at: time::now() };",
                vec![],
            )
            .await
            .unwrap();
        engine
            .execute_with(
                "CREATE project_handoff:h_alice CONTENT { record_id: 'h_alice', owner_id: 'alice', project_id: project:p1, from_agent: 'bot1', to_agent: 'bot2', summary: $summary, context: '{}', state: 'offered', created_at: time::now() };",
                vec![("summary", value("implement diskann"))],
            )
            .await
            .unwrap();

        let ev = tokio::time::timeout(Duration::from_secs(3), sub.events.recv())
            .await
            .expect("timed out waiting for live event")
            .expect("live channel closed");

        assert_eq!(ev.table, "project_handoff");
        assert_eq!(ev.action, LiveAction::Create);
        assert_eq!(
            ev.record.get("record_id").and_then(|v| v.as_str()),
            Some("h_alice")
        );
    }
}

/// Multi-table reactive watcher for Bot Mode, Company OS, Projects, and Swarms.
/// Subscribes to `project_handoff`, `project_lock`, `project_conflict`,
/// `memory_blackboard`, and `swarm_member` via `db.select(table).live()` and
/// merges all filtered events into one `mpsc::Receiver<LiveRecordEvent>`.
pub struct BotCollaborationWatcher {
    pub events: mpsc::Receiver<LiveRecordEvent>,
    _subs: Vec<LiveSubscription>,
    _forwarders: Vec<JoinHandle<()>>,
}

impl Drop for BotCollaborationWatcher {
    fn drop(&mut self) {
        for handle in &self._forwarders {
            handle.abort();
        }
    }
}

impl BotCollaborationWatcher {
    pub const DEFAULT_TABLES: &'static [&'static str] = &[
        "project_handoff",
        "project_lock",
        "project_conflict",
        "memory_blackboard",
        "swarm_member",
    ];

    /// Start watching all default collaboration tables for the given filter.
    pub async fn start(
        engine: &SurrealEngine,
        filter: LiveScopeFilter,
        buffer: usize,
    ) -> SurrealResult<Self> {
        let (tx, events) = mpsc::channel(buffer.max(32));
        let mut subs = Vec::with_capacity(Self::DEFAULT_TABLES.len());
        let mut forwarders = Vec::with_capacity(Self::DEFAULT_TABLES.len());

        for &table in Self::DEFAULT_TABLES {
            let mut sub = subscribe_table_live(engine, table, filter.clone(), 64).await?;
            let tx_clone = tx.clone();
            let mut rx = {
                // Swap out the receiver so `LiveSubscription` stays alive for Drop cleanup.
                let (_dummy_tx, dummy_rx) = mpsc::channel(1);
                std::mem::replace(&mut sub.events, dummy_rx)
            };
            let forwarder = tokio::spawn(async move {
                while let Some(ev) = rx.recv().await {
                    if tx_clone.send(ev).await.is_err() {
                        break;
                    }
                }
            });
            subs.push(sub);
            forwarders.push(forwarder);
        }

        Ok(Self {
            events,
            _subs: subs,
            _forwarders: forwarders,
        })
    }
}
