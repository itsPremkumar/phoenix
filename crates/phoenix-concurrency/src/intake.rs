//! Task Intake and Starvation-Free Priority Queues.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::sync::Arc;
use tokio::sync::Mutex;

/// Task priority class. Lower numerical base value = higher execution priority.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PriorityLevel {
    /// Foreground interactive user request (must never block)
    P0Interactive = 0,
    /// Standard background execution
    P1Standard = 10,
    /// Batch, crawler, or speculative background task
    P2Batch = 20,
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
        // BinaryHeap is a max-heap; lower effective priority number = higher priority,
        // so reverse ordering
        other.effective_priority.cmp(&self.effective_priority)
    }
}

/// Thread-safe priority intake queue with aging.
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
    pub fn new(aging_interval_secs: i64) -> Self {
        Self {
            heap: Arc::new(Mutex::new(BinaryHeap::new())),
            aging_interval_secs,
        }
    }

    /// Submits a task into the queue.
    pub async fn submit(&self, task: QueuedTask) {
        let mut heap = self.heap.lock().await;
        heap.push(task);
    }

    /// Pops the highest-priority ready task after applying aging.
    pub async fn pop_next(&self) -> Option<QueuedTask> {
        let mut heap = self.heap.lock().await;
        let now = Utc::now();

        // 1. Re-calculate effective priority with aging to prevent starvation
        let mut tasks: Vec<QueuedTask> = heap.drain().collect();
        for t in &mut tasks {
            let wait_secs = (now - t.queued_at).num_seconds().max(0);
            let age_boost = wait_secs / self.aging_interval_secs;
            t.effective_priority = (t.base_priority as i64) - age_boost;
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
