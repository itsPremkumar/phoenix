//! Dynamic Bounded Swarm & Worker Pool Management.
//!
//! Handles dynamic worker allocation, capability-based matchmaking, load leveling,
//! heartbeat health tracking, and graceful failover when an agent worker stalls or dies.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwarmWorkerState {
    Idle,
    Busy,
    Degraded,
    Drained,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwarmWorker {
    pub id: String,
    pub name: String,
    pub capabilities: Vec<String>,
    pub state: SwarmWorkerState,
    pub current_ticket_id: Option<String>,
    pub max_concurrent_tasks: usize,
    pub active_tasks: usize,
    pub last_heartbeat: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

impl SwarmWorker {
    pub fn new(id: impl Into<String>, name: impl Into<String>, capabilities: Vec<String>) -> Self {
        let now = Utc::now();
        Self {
            id: id.into(),
            name: name.into(),
            capabilities,
            state: SwarmWorkerState::Idle,
            current_ticket_id: None,
            max_concurrent_tasks: 1,
            active_tasks: 0,
            last_heartbeat: now,
            created_at: now,
        }
    }

    pub fn can_accept(&self, required_capabilities: &[String]) -> bool {
        if self.state != SwarmWorkerState::Idle && self.active_tasks >= self.max_concurrent_tasks {
            return false;
        }

        // All required capabilities must be present
        required_capabilities
            .iter()
            .all(|req| self.capabilities.iter().any(|c| c == req))
    }

    pub fn heartbeat(&mut self) {
        self.last_heartbeat = Utc::now();
    }
}

/// Swarm Pool coordinating dynamic agent workers.
pub struct SwarmPool {
    workers: HashMap<String, SwarmWorker>,
    max_pool_size: usize,
    heartbeat_timeout_secs: i64,
}

impl SwarmPool {
    pub fn new(max_pool_size: usize, heartbeat_timeout_secs: i64) -> Self {
        Self {
            workers: HashMap::new(),
            max_pool_size,
            heartbeat_timeout_secs,
        }
    }

    pub fn register_worker(&mut self, worker: SwarmWorker) -> Result<(), String> {
        if self.workers.len() >= self.max_pool_size {
            return Err(format!(
                "Swarm pool capacity reached (max {} workers)",
                self.max_pool_size
            ));
        }
        self.workers.insert(worker.id.clone(), worker);
        Ok(())
    }

    pub fn unregister_worker(&mut self, worker_id: &str) -> Option<SwarmWorker> {
        self.workers.remove(worker_id)
    }

    pub fn get_worker(&self, worker_id: &str) -> Option<&SwarmWorker> {
        self.workers.get(worker_id)
    }

    pub fn get_worker_mut(&mut self, worker_id: &str) -> Option<&mut SwarmWorker> {
        self.workers.get_mut(worker_id)
    }

    /// Finds the best available worker for a ticket with specific capability requirements.
    pub fn match_worker(&mut self, required_capabilities: &[String]) -> Option<&mut SwarmWorker> {
        self.workers
            .values_mut()
            .filter(|w| w.can_accept(required_capabilities))
            .min_by_key(|w| w.active_tasks)
    }

    /// Assigns a ticket to a worker.
    pub fn assign_task(&mut self, worker_id: &str, ticket_id: &str) -> Result<(), String> {
        let worker = self
            .workers
            .get_mut(worker_id)
            .ok_or_else(|| format!("Worker {worker_id} not found"))?;

        worker.active_tasks += 1;
        worker.current_ticket_id = Some(ticket_id.to_string());
        worker.state = SwarmWorkerState::Busy;
        worker.last_heartbeat = Utc::now();
        Ok(())
    }

    /// Releases a ticket from a worker.
    pub fn release_task(&mut self, worker_id: &str) {
        if let Some(worker) = self.workers.get_mut(worker_id) {
            worker.active_tasks = worker.active_tasks.saturating_sub(1);
            if worker.active_tasks == 0 {
                worker.state = SwarmWorkerState::Idle;
                worker.current_ticket_id = None;
            }
            worker.last_heartbeat = Utc::now();
        }
    }

    /// Scans for dead or unresponsive workers whose heartbeat expired.
    pub fn reap_unresponsive_workers(&mut self) -> Vec<String> {
        let now = Utc::now();
        let timeout = chrono::Duration::seconds(self.heartbeat_timeout_secs);
        let mut dead = Vec::new();

        for (id, worker) in self.workers.iter_mut() {
            if now.signed_duration_since(worker.last_heartbeat) > timeout {
                worker.state = SwarmWorkerState::Degraded;
                dead.push(id.clone());
            }
        }

        dead
    }

    pub fn total_workers(&self) -> usize {
        self.workers.len()
    }

    pub fn active_workers(&self) -> usize {
        self.workers
            .values()
            .filter(|w| w.state == SwarmWorkerState::Busy)
            .count()
    }
}
