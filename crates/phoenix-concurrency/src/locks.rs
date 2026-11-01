//! Resource and Non-Commutative Tool Locks.
//!
//! Prevents parallel agents from simultaneously modifying the same file or branch.

use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;

#[derive(Debug, Clone)]
pub struct ResourceLockManager {
    locks: Arc<Mutex<HashMap<String, Arc<Mutex<()>>>>>,
}

impl Default for ResourceLockManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ResourceLockManager {
    pub fn new() -> Self {
        Self {
            locks: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Obtains a lock on a named resource key (e.g. "git:phoenix:main" or "file:/path/to/db.sqlite").
    pub async fn get_lock(&self, resource_key: &str) -> Arc<Mutex<()>> {
        let mut map = self.locks.lock().await;
        map.entry(resource_key.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }
}
