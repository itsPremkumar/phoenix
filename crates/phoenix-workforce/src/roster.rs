//! Agent workforce roster and role assignment.

use chrono::{DateTime, Utc};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerSpec {
    pub worker_id: String,
    pub name: String,
    pub role: String,
    pub capabilities: Vec<String>,
    pub max_concurrent_tasks: u32,
    pub assigned_tasks: u32,
    pub active: bool,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default)]
pub struct WorkforceRoster {
    workers: Arc<RwLock<HashMap<String, WorkerSpec>>>,
}

impl WorkforceRoster {
    pub fn new() -> Self {
        Self {
            workers: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub fn list(&self) -> Vec<WorkerSpec> {
        self.workers.read().values().cloned().collect()
    }

    pub fn register(&self, mut spec: WorkerSpec) -> WorkerSpec {
        spec.updated_at = Utc::now();
        let mut w = self.workers.write();
        w.insert(spec.worker_id.clone(), spec.clone());
        spec
    }

    pub fn get(&self, worker_id: &str) -> Option<WorkerSpec> {
        self.workers.read().get(worker_id).cloned()
    }
}
