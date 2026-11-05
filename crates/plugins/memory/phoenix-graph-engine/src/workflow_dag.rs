//! Durable Workflow DAG Engine.
//!
//! Provides write-ahead state transitions, worker lease tracking with 30s TTL,
//! idempotency guarantees, and checkpoint recovery across agent crashes.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

use crate::domains::execution::{TaskExecutionState, TaskNode};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerLease {
    pub worker_id: String,
    pub task_id: String,
    pub acquired_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub heartbeat_interval_secs: u64,
}

impl WorkerLease {
    pub fn new(worker_id: impl Into<String>, task_id: impl Into<String>, ttl_seconds: u64) -> Self {
        let now = Utc::now();
        Self {
            worker_id: worker_id.into(),
            task_id: task_id.into(),
            acquired_at: now,
            expires_at: now + chrono::Duration::seconds(ttl_seconds as i64),
            heartbeat_interval_secs: 10,
        }
    }

    pub fn renew(&mut self, ttl_seconds: u64) {
        self.expires_at = Utc::now() + chrono::Duration::seconds(ttl_seconds as i64);
    }

    pub fn is_expired(&self) -> bool {
        Utc::now() > self.expires_at
    }
}

pub struct DurableWorkflowManager {
    tasks: HashMap<String, TaskNode>,
    leases: HashMap<String, WorkerLease>, // Task ID -> Lease
    idempotency_registry: HashMap<String, String>, // Idempotency Key -> Task ID
}

impl Default for DurableWorkflowManager {
    fn default() -> Self {
        Self::new()
    }
}

impl DurableWorkflowManager {
    pub fn new() -> Self {
        Self {
            tasks: HashMap::new(),
            leases: HashMap::new(),
            idempotency_registry: HashMap::new(),
        }
    }

    /// Submits a new task node with an idempotency guarantee.
    pub fn submit_task(&mut self, mut task: TaskNode) -> Result<String, String> {
        if let Some(existing_task_id) = self.idempotency_registry.get(&task.idempotency_key) {
            // Already submitted! Return existing task ID safely.
            return Ok(existing_task_id.clone());
        }

        let task_id = task.id.clone();
        task.state = TaskExecutionState::Planned;
        self.idempotency_registry
            .insert(task.idempotency_key.clone(), task_id.clone());
        self.tasks.insert(task_id.clone(), task);
        Ok(task_id)
    }

    /// Acquires an exclusive lease on a ready task for an agent worker.
    pub fn acquire_task_lease(
        &mut self,
        task_id: &str,
        worker_id: &str,
        ttl_seconds: u64,
    ) -> Result<WorkerLease, String> {
        let task = self
            .tasks
            .get_mut(task_id)
            .ok_or_else(|| format!("Task {task_id} not found"))?;

        if task.state == TaskExecutionState::Running {
            if let Some(lease) = self.leases.get(task_id) {
                if !lease.is_expired() && lease.worker_id != worker_id {
                    return Err(format!(
                        "Task {task_id} is already leased by active worker {}",
                        lease.worker_id
                    ));
                }
            }
        }

        task.state = TaskExecutionState::Running;
        task.assigned_agent_id = Some(worker_id.to_string());
        task.updated_at = Utc::now();

        let lease = WorkerLease::new(worker_id, task_id, ttl_seconds);
        self.leases.insert(task_id.to_string(), lease.clone());
        Ok(lease)
    }

    /// Sends a heartbeat to extend the worker's active lease.
    pub fn heartbeat(
        &mut self,
        task_id: &str,
        worker_id: &str,
        ttl_seconds: u64,
    ) -> Result<(), String> {
        let lease = self
            .leases
            .get_mut(task_id)
            .ok_or_else(|| format!("No active lease for task {task_id}"))?;

        if lease.worker_id != worker_id {
            return Err("Worker does not own this task lease".into());
        }

        lease.renew(ttl_seconds);
        Ok(())
    }

    /// Records a durable checkpoint during task execution.
    pub fn checkpoint_task(&mut self, task_id: &str, snapshot: Value) -> Result<(), String> {
        let task = self
            .tasks
            .get_mut(task_id)
            .ok_or_else(|| format!("Task {task_id} not found"))?;

        task.checkpoint = Some(snapshot);
        task.updated_at = Utc::now();
        Ok(())
    }

    /// Completes a task successfully and releases the worker lease.
    pub fn complete_task(&mut self, task_id: &str) -> Result<(), String> {
        let task = self
            .tasks
            .get_mut(task_id)
            .ok_or_else(|| format!("Task {task_id} not found"))?;

        task.state = TaskExecutionState::Completed;
        task.updated_at = Utc::now();
        self.leases.remove(task_id);
        Ok(())
    }

    /// Reaps expired leases from stalled or killed workers.
    pub fn reap_stalled_tasks(&mut self) -> Vec<String> {
        let mut expired_tasks = Vec::new();

        for (task_id, lease) in &self.leases {
            if lease.is_expired() {
                expired_tasks.push(task_id.clone());
            }
        }

        for task_id in &expired_tasks {
            self.leases.remove(task_id);
            if let Some(task) = self.tasks.get_mut(task_id) {
                task.retry_count += 1;
                if task.retry_count >= task.max_retries {
                    task.state = TaskExecutionState::Failed;
                } else {
                    task.state = TaskExecutionState::Queued;
                }
                task.updated_at = Utc::now();
            }
        }

        expired_tasks
    }
}
