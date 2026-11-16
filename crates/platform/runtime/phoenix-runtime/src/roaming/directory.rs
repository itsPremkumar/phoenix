use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use iroh::EndpointId;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Inbound,
    Outbound,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerEntry {
    pub endpoint_id: String,
    pub label: Option<String>,
    pub direction: Direction,
    pub agent_id: Option<String>,
    pub first_seen_ms: u64,
    pub last_seen_ms: u64,
    pub connected: bool,
    #[serde(skip)]
    live_connections: u32,
}

#[derive(Clone, Default)]
pub struct Directory {
    inner: Arc<Mutex<HashMap<String, PeerEntry>>>,
    path: Option<PathBuf>,
}

impl Directory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn persistent(path: PathBuf) -> Self {
        let entries = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Vec<PeerEntry>>(&bytes).ok())
            .unwrap_or_default()
            .into_iter()
            .map(|mut e| {
                e.connected = false;
                (e.endpoint_id.clone(), e)
            })
            .collect::<HashMap<_, _>>();
        Self {
            inner: Arc::new(Mutex::new(entries)),
            path: Some(path),
        }
    }

    pub fn persistent_owned(path: PathBuf) -> Self {
        let dir = Self::persistent(path.clone());
        if let Ok(map) = dir.inner.try_lock() {
            let mut entries: Vec<&PeerEntry> = map.values().collect();
            entries.sort_by_key(|e| std::cmp::Reverse(e.last_seen_ms));
            if let Ok(json) = serde_json::to_vec_pretty(&entries) {
                static MEMORY_DIR: std::sync::OnceLock<
                    std::sync::Mutex<HashMap<std::path::PathBuf, Vec<u8>>>,
                > = std::sync::OnceLock::new();
                if let Ok(mut guard) = MEMORY_DIR
                    .get_or_init(|| std::sync::Mutex::new(HashMap::new()))
                    .lock()
                {
                    guard.insert(path.clone(), json);
                }
            }
        }
        dir
    }

    pub fn read_persisted(path: &std::path::Path) -> Vec<PeerEntry> {
        let mut entries = std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Vec<PeerEntry>>(&bytes).ok())
            .unwrap_or_default();
        entries.sort_by_key(|e| std::cmp::Reverse(e.last_seen_ms));
        entries
    }

    async fn flush(&self, map: &HashMap<String, PeerEntry>) {
        use fs2::FileExt as _;

        let Some(path) = &self.path else { return };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }

        let lock_path = path.with_extension("json.lock");
        let Ok(lock) = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
        else {
            return;
        };
        if lock.lock_exclusive().is_err() {
            return;
        }

        let mut merged: HashMap<String, PeerEntry> = std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Vec<PeerEntry>>(&bytes).ok())
            .unwrap_or_default()
            .into_iter()
            .map(|e| (e.endpoint_id.clone(), e))
            .collect();
        for entry in map.values() {
            match merged.get(&entry.endpoint_id) {
                Some(existing)
                    if entry.live_connections == 0
                        && existing.last_seen_ms >= entry.last_seen_ms => {}
                _ => {
                    merged.insert(entry.endpoint_id.clone(), entry.clone());
                }
            }
        }

        let mut entries: Vec<&PeerEntry> = merged.values().collect();
        entries.sort_by_key(|e| std::cmp::Reverse(e.last_seen_ms));
        if let Ok(json) = serde_json::to_vec_pretty(&entries) {
            let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, path);
            }
        }

        let _ = fs2::FileExt::unlock(&lock);
    }

    pub(crate) async fn record_connect(
        &self,
        endpoint_id: EndpointId,
        label: Option<String>,
        direction: Direction,
        agent_id: Option<String>,
        now_ms: u64,
    ) {
        let key = endpoint_id.to_string();
        let mut map = self.inner.lock().await;
        map.entry(key.clone())
            .and_modify(|e| {
                e.last_seen_ms = now_ms;
                e.connected = true;
                e.live_connections = e.live_connections.saturating_add(1);
                if label.is_some() {
                    e.label = label.clone();
                }
                if agent_id.is_some() {
                    e.agent_id = agent_id.clone();
                }
            })
            .or_insert(PeerEntry {
                endpoint_id: key,
                label,
                direction,
                agent_id,
                first_seen_ms: now_ms,
                last_seen_ms: now_ms,
                connected: true,
                live_connections: 1,
            });
        self.flush(&map).await;
    }

    pub(crate) async fn record_disconnect(&self, endpoint_id: EndpointId, now_ms: u64) {
        let key = endpoint_id.to_string();
        let mut map = self.inner.lock().await;
        if let Some(entry) = map.get_mut(&key) {
            entry.live_connections = entry.live_connections.saturating_sub(1);
            entry.connected = entry.live_connections > 0;
            entry.last_seen_ms = now_ms;
        }
        self.flush(&map).await;
    }

    pub async fn list(&self) -> Vec<PeerEntry> {
        let map = self.inner.lock().await;
        let mut entries: Vec<PeerEntry> = map.values().cloned().collect();
        entries.sort_by_key(|e| std::cmp::Reverse(e.last_seen_ms));
        entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iroh::SecretKey;

    #[tokio::test]
    async fn records_and_lists() {
        let dir = Directory::new();
        let peer = SecretKey::generate().public();
        dir.record_connect(
            peer,
            Some("laptop".into()),
            Direction::Inbound,
            Some("agent-1".into()),
            1_000,
        )
        .await;

        let list = dir.list().await;
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].label.as_deref(), Some("laptop"));
        assert!(list[0].connected);

        dir.record_disconnect(peer, 2_000).await;
        let after = dir.list().await;
        assert!(!after[0].connected);
        assert_eq!(after[0].last_seen_ms, 2_000);
    }
}
