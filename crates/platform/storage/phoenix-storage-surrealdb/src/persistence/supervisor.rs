//! Service Supervision Tree and Plugin Quarantine.
//!
//! Supervises child background tasks, worker pools, and plugins with exponential
//! backoff and jitter. Quarantines components that crash repeatedly.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SupervisionState {
    pub component_id: String,
    pub restart_count: u32,
    pub last_restart_at: Option<DateTime<Utc>>,
    pub is_quarantined: bool,
    pub current_backoff_ms: u64,
}

#[derive(Debug, Clone)]
pub struct ServiceSupervisor {
    states: Arc<RwLock<HashMap<String, SupervisionState>>>,
    max_restarts_within_window: u32,
    window_duration_secs: i64,
    base_backoff_ms: u64,
    max_backoff_ms: u64,
}

impl Default for ServiceSupervisor {
    fn default() -> Self {
        Self::new(3, 300, 1000, 60000) // 3 crashes in 5 mins -> quarantine
    }
}

impl ServiceSupervisor {
    pub fn new(
        max_restarts_within_window: u32,
        window_duration_secs: i64,
        base_backoff_ms: u64,
        max_backoff_ms: u64,
    ) -> Self {
        Self {
            states: Arc::new(RwLock::new(HashMap::new())),
            max_restarts_within_window,
            window_duration_secs,
            base_backoff_ms,
            max_backoff_ms,
        }
    }

    /// Reports a crash for a supervised component. Returns the backoff duration before restart,
    /// or an error if the component has been quarantined.
    pub async fn handle_crash(&self, component_id: &str) -> Result<u64, String> {
        let mut map = self.states.write().await;
        let now = Utc::now();

        let state = map
            .entry(component_id.to_string())
            .or_insert_with(|| SupervisionState {
                component_id: component_id.to_string(),
                restart_count: 0,
                last_restart_at: None,
                is_quarantined: false,
                current_backoff_ms: self.base_backoff_ms,
            });

        if state.is_quarantined {
            return Err(format!(
                "Component {component_id} is quarantined due to repeated failures"
            ));
        }

        // Reset restart counter if previous crash was outside the time window
        if let Some(last) = state.last_restart_at {
            if now - last > Duration::seconds(self.window_duration_secs) {
                state.restart_count = 0;
                state.current_backoff_ms = self.base_backoff_ms;
            }
        }

        state.restart_count += 1;
        state.last_restart_at = Some(now);

        if state.restart_count >= self.max_restarts_within_window {
            state.is_quarantined = true;
            tracing::error!(
                "Supervision: Quarantining component {} (failed {} times within window)",
                component_id,
                state.restart_count
            );
            return Err(format!(
                "Component {component_id} quarantined: exceeded {} crashes in window",
                self.max_restarts_within_window
            ));
        }

        let backoff = state.current_backoff_ms;
        state.current_backoff_ms = (state.current_backoff_ms * 2).min(self.max_backoff_ms);

        tracing::warn!(
            "Supervision: Restarting {} in {} ms (attempt {})",
            component_id,
            backoff,
            state.restart_count
        );
        Ok(backoff)
    }

    /// Manually clears quarantine for a repaired component.
    pub async fn unquarantine(&self, component_id: &str) {
        let mut map = self.states.write().await;
        if let Some(state) = map.get_mut(component_id) {
            state.is_quarantined = false;
            state.restart_count = 0;
            state.current_backoff_ms = self.base_backoff_ms;
        }
    }
}
