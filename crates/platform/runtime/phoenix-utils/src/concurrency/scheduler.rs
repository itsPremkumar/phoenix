use crate::concurrency::intake::{PriorityLevel, QueuedTask, TaskIntakeQueue};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskExecutionState {
    Created,
    Queued,
    Ready,
    Leased,
    Running,
    Waiting,
    Succeeded,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManagedTask {
    pub task_id: String,
    pub title: String,
    pub state: TaskExecutionState,
    pub priority: PriorityLevel,
    pub dependencies: Vec<String>,
    pub dependents: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct DagScheduler {
    tasks: Arc<RwLock<HashMap<String, ManagedTask>>>,
    queue: TaskIntakeQueue,
}

impl DagScheduler {
    #[must_use]
    pub fn new(queue: TaskIntakeQueue) -> Self {
        Self {
            tasks: Arc::new(RwLock::new(HashMap::new())),
            queue,
        }
    }

    /// # Errors
    ///
    /// Currently never fails; the signature is kept for callers that validate
    /// task lists in the future.
    pub async fn register_dag(&self, task_list: Vec<ManagedTask>) -> Result<(), String> {
        let mut map = self.tasks.write().await;
        for t in task_list {
            map.insert(t.task_id.clone(), t);
        }
        Ok(())
    }

    pub async fn schedule_ready(&self) -> Vec<String> {
        let mut map = self.tasks.write().await;
        let mut ready_to_queue = Vec::new();

        let succeeded_ids: HashSet<String> = map
            .values()
            .filter(|t| t.state == TaskExecutionState::Succeeded)
            .map(|t| t.task_id.clone())
            .collect();

        for task in map.values_mut() {
            if task.state == TaskExecutionState::Created {
                let all_deps_met = task
                    .dependencies
                    .iter()
                    .all(|dep| succeeded_ids.contains(dep));
                if all_deps_met {
                    task.state = TaskExecutionState::Ready;
                    ready_to_queue.push(task.clone());
                }
            }
        }

        let mut ready_ids = Vec::new();
        for t in ready_to_queue {
            ready_ids.push(t.task_id.clone());
            self.queue
                .submit(QueuedTask {
                    task_id: t.task_id.clone(),
                    workspace_id: "default".into(),
                    title: t.title.clone(),
                    base_priority: t.priority,
                    effective_priority: t.priority.rank(),
                    queued_at: Utc::now(),
                    dependencies: t.dependencies.clone(),
                    required_capabilities: vec![],
                })
                .await;
        }

        ready_ids
    }

    pub async fn mark_succeeded(&self, task_id: &str) -> Vec<String> {
        {
            let mut map = self.tasks.write().await;
            if let Some(t) = map.get_mut(task_id) {
                t.state = TaskExecutionState::Succeeded;
            }
        }
        self.schedule_ready().await
    }

    pub async fn mark_failed(&self, task_id: &str) -> Vec<String> {
        let mut map = self.tasks.write().await;
        let mut cancelled_ids = Vec::new();

        if let Some(t) = map.get_mut(task_id) {
            t.state = TaskExecutionState::Failed;
        }

        let mut queue = vec![task_id.to_string()];
        while let Some(current) = queue.pop() {
            if let Some(t) = map.get(&current) {
                let dependents = t.dependents.clone();
                for dep in dependents {
                    if let Some(child) = map.get_mut(&dep)
                        && child.state != TaskExecutionState::Cancelled
                        && child.state != TaskExecutionState::Succeeded
                    {
                        child.state = TaskExecutionState::Cancelled;
                        cancelled_ids.push(dep.clone());
                        queue.push(dep);
                    }
                }
            }
        }

        cancelled_ids
    }
}
