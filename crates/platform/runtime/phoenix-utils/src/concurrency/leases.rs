use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerLease {
    pub task_id: String,
    pub worker_id: String,
    pub acquired_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub heartbeat_count: u64,
}

#[derive(Debug, Clone)]
pub struct LeaseManager {
    leases: Arc<RwLock<HashMap<String, WorkerLease>>>,
    lease_duration_secs: i64,
}

impl Default for LeaseManager {
    fn default() -> Self {
        Self::new(30)
    }
}

impl LeaseManager {
    #[must_use]
    pub fn new(lease_duration_secs: i64) -> Self {
        Self {
            leases: Arc::new(RwLock::new(HashMap::new())),
            lease_duration_secs,
        }
    }

    /// # Errors
    ///
    /// Returns an error when the task is already leased to another worker for
    /// a time that has not expired.
    pub async fn try_acquire(&self, task_id: &str, worker_id: &str) -> Result<WorkerLease, String> {
        let mut map = self.leases.write().await;
        let now = Utc::now();

        if let Some(existing) = map.get(task_id)
            && existing.expires_at > now
            && existing.worker_id != worker_id
        {
            return Err(format!(
                "Task {} is already leased to worker {} until {}",
                task_id, existing.worker_id, existing.expires_at
            ));
        }

        let lease = WorkerLease {
            task_id: task_id.to_string(),
            worker_id: worker_id.to_string(),
            acquired_at: now,
            expires_at: now + Duration::seconds(self.lease_duration_secs),
            heartbeat_count: 0,
        };

        map.insert(task_id.to_string(), lease.clone());
        Ok(lease)
    }

    /// # Errors
    ///
    /// Returns an error when no lease exists for the task or the worker does
    /// not own it.
    pub async fn heartbeat(&self, task_id: &str, worker_id: &str) -> Result<DateTime<Utc>, String> {
        let mut map = self.leases.write().await;
        let now = Utc::now();

        let lease = map
            .get_mut(task_id)
            .ok_or_else(|| format!("No active lease for task {task_id}"))?;
        if lease.worker_id != worker_id {
            return Err(format!(
                "Worker mismatch: owned by {}, got {worker_id}",
                lease.worker_id
            ));
        }

        lease.expires_at = now + Duration::seconds(self.lease_duration_secs);
        lease.heartbeat_count += 1;
        Ok(lease.expires_at)
    }

    pub async fn release(&self, task_id: &str, worker_id: &str) -> bool {
        let mut map = self.leases.write().await;
        if let Some(l) = map.get(task_id)
            && l.worker_id == worker_id
        {
            map.remove(task_id);
            return true;
        }
        false
    }

    pub async fn find_expired_leases(&self) -> Vec<WorkerLease> {
        let map = self.leases.read().await;
        let now = Utc::now();
        map.values()
            .filter(|l| l.expires_at < now)
            .cloned()
            .collect()
    }
}
