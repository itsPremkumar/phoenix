//! Session Handoff and Seamless Resume Engine.
//!
//! Preserves thought scratchpads, conversation history stacks, and active
//! subtask state so user workflows can hop between devices and survives interruptions.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

/// Serialized session snapshot for cross-client handoff.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSnapshot {
    pub session_id: String,
    pub user_id: String,
    pub workspace_id: String,
    pub active_project_id: Option<String>,
    pub thought_scratchpad: String,
    pub active_subagent_ids: Vec<String>,
    pub pending_approval_ids: Vec<String>,
    pub client_device_info: String,
    pub captured_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct SessionHandoffManager {
    sessions: Arc<RwLock<HashMap<String, SessionSnapshot>>>,
}

impl Default for SessionHandoffManager {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionHandoffManager {
    pub fn new() -> Self {
        Self {
            sessions: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Captures the active session state for handoff.
    pub async fn capture_snapshot(&self, snapshot: SessionSnapshot) {
        let mut map = self.sessions.write().await;
        map.insert(snapshot.session_id.clone(), snapshot);
    }

    /// Restores a session by ID upon reconnecting or switching clients.
    pub async fn restore_session(&self, session_id: &str) -> Option<SessionSnapshot> {
        let map = self.sessions.read().await;
        map.get(session_id).cloned()
    }

    /// Lists active session snapshots for a given user across devices.
    pub async fn list_user_sessions(&self, user_id: &str) -> Vec<SessionSnapshot> {
        let map = self.sessions.read().await;
        map.values()
            .filter(|s| s.user_id == user_id)
            .cloned()
            .collect()
    }
}
