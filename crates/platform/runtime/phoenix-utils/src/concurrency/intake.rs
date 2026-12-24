use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::sync::Arc;
use tokio::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PriorityLevel {
    P0Interactive = 0,
    P1Standard = 10,
    P2Batch = 20,
}

impl PriorityLevel {
    /// The numeric rank of the level, mirroring its declared discriminant.
    #[must_use]
    pub const fn rank(self) -> i64 {
        match self {
            PriorityLevel::P0Interactive => 0,
            PriorityLevel::P1Standard => 10,
            PriorityLevel::P2Batch => 20,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueuedTask {
    pub task_id: String,
    pub workspace_id: String,
    pub title: String,
    pub base_priority: PriorityLevel,
    pub effective_priority: i64,
    pub queued_at: DateTime<Utc>,
    pub dependencies: Vec<String>,
    pub required_capabilities: Vec<String>,
}

impl PartialEq for QueuedTask {
    fn eq(&self, other: &Self) -> bool {
        self.task_id == other.task_id
    }
}

impl Eq for QueuedTask {}

impl PartialOrd for QueuedTask {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for QueuedTask {
    fn cmp(&self, other: &Self) -> Ordering {
        other.effective_priority.cmp(&self.effective_priority)
    }
}

#[derive(Debug, Clone)]
pub struct TaskIntakeQueue {
    heap: Arc<Mutex<BinaryHeap<QueuedTask>>>,
    aging_interval_secs: i64,
}

impl Default for TaskIntakeQueue {
    fn default() -> Self {
        Self::new(30)
    }
}

impl TaskIntakeQueue {
    #[must_use]
    pub fn new(aging_interval_secs: i64) -> Self {
        Self {
            heap: Arc::new(Mutex::new(BinaryHeap::new())),
            aging_interval_secs,
        }
    }

    pub async fn submit(&self, task: QueuedTask) {
        let mut heap = self.heap.lock().await;
        heap.push(task);
    }

    pub async fn pop_next(&self) -> Option<QueuedTask> {
        let mut heap = self.heap.lock().await;
        let now = Utc::now();
        // A zero (or negative) interval would divide by zero or invert aging;
        // treat it as the smallest useful interval instead of panicking.
        let aging_interval_secs = self.aging_interval_secs.max(1);

        let mut tasks: Vec<QueuedTask> = heap.drain().collect();
        for t in &mut tasks {
            let wait_secs = (now - t.queued_at).num_seconds().max(0);
            let age_boost = wait_secs.div_euclid(aging_interval_secs);
            t.effective_priority = t.base_priority.rank() - age_boost;
        }

        heap.extend(tasks);
        heap.pop()
    }

    pub async fn len(&self) -> usize {
        self.heap.lock().await.len()
    }

    pub async fn is_empty(&self) -> bool {
        self.heap.lock().await.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(id: &str) -> QueuedTask {
        QueuedTask {
            task_id: id.into(),
            workspace_id: "default".into(),
            title: id.into(),
            base_priority: PriorityLevel::P1Standard,
            effective_priority: PriorityLevel::P1Standard.rank(),
            queued_at: Utc::now(),
            dependencies: Vec::new(),
            required_capabilities: Vec::new(),
        }
    }

    #[tokio::test]
    async fn a_zero_aging_interval_does_not_panic() {
        let queue = TaskIntakeQueue::new(0);
        queue.submit(task("t1")).await;
        assert_eq!(
            queue.pop_next().await.map(|queued| queued.task_id),
            Some("t1".to_string())
        );
    }
}
