//! `PlannerWorkerSwarm` (`swarms/structs/planner_worker_swarm.py` port): a
//! planner emits a task queue (with priorities and dependencies), workers claim
//! and execute concurrently (dependency-respecting, optimistic-versioned
//! completion), and a judge decides whether another cycle is needed.

use crate::swarms::agent::SwarmAgent;
use crate::swarms::conversation::Conversation;
use crate::swarms::error::{Result, SwarmsError};
use crate::swarms::llm::{request_json, LlmRequest};
use crate::swarms::structures::util::run_bounded;
use crate::swarms::structures::{impl_structure, SwarmContext};
use crate::swarms::types::{generate_id, OutputType, SwarmType};
use parking_lot::RwLock;
use serde_json::{json, Value};
use std::sync::Arc;

/// Task priority (`TaskPriority`).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum TaskPriority {
    Low = 0,
    Medium = 1,
    High = 2,
    Critical = 3,
}

/// Task lifecycle status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlannerTaskStatus {
    Pending,
    Running,
    Completed,
    Failed,
}

/// One queued task (`PlannerTask`) with optimistic concurrency (`version`).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PlannerTask {
    pub id: String,
    pub title: String,
    pub description: String,
    pub priority: i64,
    pub depends_on: Vec<String>,
    pub status: PlannerTaskStatus,
    pub assigned_worker: Option<String>,
    pub result: Option<String>,
    pub error: Option<String>,
    pub retries: u32,
    pub max_retries: u32,
    pub version: u64,
}

impl PlannerTask {
    pub fn new(
        title: impl Into<String>,
        description: impl Into<String>,
        priority: i64,
        depends_on: Vec<String>,
    ) -> Self {
        Self {
            id: generate_id("ptask"),
            title: title.into(),
            description: description.into(),
            priority,
            depends_on,
            status: PlannerTaskStatus::Pending,
            assigned_worker: None,
            result: None,
            error: None,
            retries: 0,
            max_retries: 2,
            version: 0,
        }
    }
}

/// Thread-safe dependency-respecting task queue.
#[derive(Debug, Default)]
pub struct TaskQueue {
    tasks: RwLock<Vec<PlannerTask>>,
}

impl TaskQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&self, task: PlannerTask) {
        self.tasks.write().push(task);
    }

    /// Claim the highest-priority pending task whose dependencies are complete.
    pub fn claim(&self, worker_name: &str) -> Option<PlannerTask> {
        let mut tasks = self.tasks.write();
        let completed: Vec<String> = tasks
            .iter()
            .filter(|t| t.status == PlannerTaskStatus::Completed)
            .map(|t| t.title.clone())
            .collect();
        let index = tasks
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                t.status == PlannerTaskStatus::Pending
                    && t.depends_on.iter().all(|d| completed.contains(d))
            })
            .max_by_key(|(_, t)| t.priority)
            .map(|(i, _)| i)?;
        let task = &mut tasks[index];
        task.status = PlannerTaskStatus::Running;
        task.assigned_worker = Some(worker_name.to_owned());
        task.version += 1;
        Some(task.clone())
    }

    /// Complete a task with a version check (`complete(task_id, expected_version)`).
    pub fn complete(
        &self,
        task_id: &str,
        worker: &str,
        result: &str,
        expected_version: u64,
    ) -> bool {
        let mut tasks = self.tasks.write();
        let Some(task) = tasks.iter_mut().find(|t| t.id == task_id) else {
            return false;
        };
        if task.version != expected_version || task.assigned_worker.as_deref() != Some(worker) {
            return false;
        }
        task.status = PlannerTaskStatus::Completed;
        task.result = Some(result.to_owned());
        task.version += 1;
        true
    }

    /// Fail a task; retry when the retry budget remains.
    pub fn fail(&self, task_id: &str, worker: &str, error: &str, expected_version: u64) -> bool {
        let mut tasks = self.tasks.write();
        let Some(task) = tasks.iter_mut().find(|t| t.id == task_id) else {
            return false;
        };
        if task.version != expected_version || task.assigned_worker.as_deref() != Some(worker) {
            return false;
        }
        task.retries += 1;
        task.error = Some(error.to_owned());
        task.version += 1;
        if task.retries > task.max_retries {
            task.status = PlannerTaskStatus::Failed;
        } else {
            task.status = PlannerTaskStatus::Pending;
            task.assigned_worker = None;
        }
        true
    }

    pub fn is_all_done(&self) -> bool {
        self.tasks.read().iter().all(|t| {
            matches!(
                t.status,
                PlannerTaskStatus::Completed | PlannerTaskStatus::Failed
            )
        })
    }

    /// Results of completed tasks keyed by title.
    pub fn dependency_results(&self) -> Vec<(String, String)> {
        self.tasks
            .read()
            .iter()
            .filter(|t| t.status == PlannerTaskStatus::Completed)
            .map(|t| (t.title.clone(), t.result.clone().unwrap_or_default()))
            .collect()
    }

    pub fn snapshot(&self) -> Vec<PlannerTask> {
        self.tasks.read().clone()
    }
}

/// One planner-emitted task spec (`PlannerTaskOutput`).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PlannerTaskOutput {
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub priority: i64,
    #[serde(default)]
    pub depends_on_titles: Vec<String>,
}

/// Judge verdict for a cycle (`CycleVerdict`).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CycleVerdict {
    pub is_complete: bool,
    #[serde(default)]
    pub overall_quality: i64,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub gaps: Vec<String>,
    #[serde(default)]
    pub follow_up_instructions: String,
    #[serde(default)]
    pub needs_fresh_start: bool,
}

/// Planner → worker pool → judge cycles.
pub struct PlannerWorkerSwarm {
    ctx: SwarmContext,
    name: String,
    agents: Vec<Arc<SwarmAgent>>,
    max_loops: usize,
    max_workers: usize,
    output_type: OutputType,
    conversation: RwLock<Arc<Conversation>>,
}

impl PlannerWorkerSwarm {
    pub fn new(
        ctx: SwarmContext,
        name: impl Into<String>,
        agents: Vec<Arc<SwarmAgent>>,
        max_loops: usize,
        max_workers: usize,
        output_type: OutputType,
    ) -> Result<Self> {
        if agents.is_empty() {
            return Err(SwarmsError::invalid(
                "PlannerWorkerSwarm requires worker agents",
            ));
        }
        Ok(Self {
            ctx,
            name: name.into(),
            agents,
            max_loops: max_loops.max(1),
            max_workers: max_workers.max(1),
            output_type,
            conversation: RwLock::new(Arc::new(Conversation::new(None, None, None, "User", 8192))),
        })
    }

    /// Planner emits the task spec for a cycle.
    async fn plan(
        &self,
        task: &str,
        previous: Option<&CycleVerdict>,
    ) -> Result<Vec<PlannerTaskOutput>> {
        let schema = json!({
            "type": "object",
            "properties": {
                "plan": {"type": "string"},
                "tasks": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "title": {"type": "string"},
                            "description": {"type": "string"},
                            "priority": {"type": "integer", "description": "0=low..3=critical"},
                            "depends_on_titles": {"type": "array", "items": {"type": "string"}}
                        },
                        "required": ["title", "description"]
                    }
                }
            },
            "required": ["tasks"]
        });
        let mut request = LlmRequest::new(self.ctx.default_model.clone(), Vec::new());
        request.messages.push(crate::swarms::types::ChatTurn::system(
            "You are the planner of a worker swarm. Decompose the task into concrete, independently executable subtasks with priorities and dependencies. Respond only through the emit_tasks function.",
        ));
        let mut user = format!("Goal: {task}");
        if let Some(verdict) = previous {
            user.push_str(&format!(
                "\n\nJudge feedback from the previous cycle:\nGaps: {}\nFollow-up instructions: {}",
                verdict.gaps.join("; "),
                verdict.follow_up_instructions
            ));
        }
        request
            .messages
            .push(crate::swarms::types::ChatTurn::user(user));
        let value = request_json(self.ctx.llm.as_ref(), &request, "emit_tasks", schema).await?;
        let tasks: Vec<PlannerTaskOutput> = value
            .get("tasks")
            .and_then(|t| serde_json::from_value(t.clone()).ok())
            .unwrap_or_default();
        if tasks.is_empty() {
            return Err(SwarmsError::Parse("planner emitted no tasks".into()));
        }
        Ok(tasks)
    }

    /// Judge evaluates the cycle's outputs.
    async fn judge(&self, task: &str, results: &[(String, String)]) -> Result<CycleVerdict> {
        let schema = json!({
            "type": "object",
            "properties": {
                "is_complete": {"type": "boolean"},
                "overall_quality": {"type": "integer"},
                "summary": {"type": "string"},
                "gaps": {"type": "array", "items": {"type": "string"}},
                "follow_up_instructions": {"type": "string"},
                "needs_fresh_start": {"type": "boolean"}
            },
            "required": ["is_complete", "summary"]
        });
        let mut request = LlmRequest::new(self.ctx.default_model.clone(), Vec::new());
        request.messages.push(crate::swarms::types::ChatTurn::system(
            "You are the quality judge of a worker swarm. Decide whether the accumulated worker output fully completes the goal. Respond only through the cycle_verdict function.",
        ));
        request
            .messages
            .push(crate::swarms::types::ChatTurn::user(format!(
                "Goal: {task}\n\nWorker results:\n{}",
                results
                    .iter()
                    .map(|(title, result)| format!("## {title}\n{result}"))
                    .collect::<Vec<_>>()
                    .join("\n\n")
            )));
        let value = request_json(self.ctx.llm.as_ref(), &request, "cycle_verdict", schema).await?;
        serde_json::from_value(value).map_err(|e| SwarmsError::Parse(e.to_string()))
    }

    pub(crate) async fn run_impl(&self, task: &str) -> Result<Value> {
        let run_id = self
            .ctx
            .begin_run(SwarmType::PlannerWorkerSwarm, &self.name, task)
            .await;
        let result = self.execute(task).await;
        self.ctx.finish_run(&run_id, result.as_ref()).await;
        result
    }

    async fn execute(&self, task: &str) -> Result<Value> {
        let conversation = Arc::new(Conversation::new(None, None, None, "User", 8192));
        conversation.add_user(task);
        *self.conversation.write() = conversation.clone();
        let queue = Arc::new(TaskQueue::new());
        let mut verdict: Option<CycleVerdict> = None;
        let mut all_results: Vec<(String, String)> = Vec::new();
        for cycle in 0..self.max_loops {
            let specs = self.plan(task, verdict.as_ref()).await?;
            for spec in specs {
                queue.add(PlannerTask::new(
                    spec.title.clone(),
                    spec.description.clone(),
                    spec.priority,
                    spec.depends_on_titles.clone(),
                ));
            }
            conversation.add_system(format!(
                "Cycle {}: planner queued {} task(s)",
                cycle + 1,
                queue.snapshot().len()
            ));
            // Drain the queue with bounded concurrent workers.
            while !queue.is_all_done() {
                let claimed: Vec<PlannerTask> = self
                    .agents
                    .iter()
                    .filter_map(|agent| queue.claim(&agent.name))
                    .collect();
                if claimed.is_empty() {
                    break; // deadlock (unmet dependencies) or nothing claimable
                }
                let jobs: Vec<_> = claimed
                    .into_iter()
                    .map(|planner_task| {
                        let conversation = conversation.clone();
                        let agent = self
                            .agents
                            .iter()
                            .find(|a| {
                                a.name == planner_task.assigned_worker.clone().unwrap_or_default()
                            })
                            .cloned()
                            .unwrap_or_else(|| self.agents[0].clone());
                        let queue = queue.clone();
                        async move {
                            let prompt =
                                format!("{}: {}", planner_task.title, planner_task.description);
                            let answer = agent.run_shared(&conversation, Some(&prompt), None).await;
                            match answer {
                                Ok(output) => {
                                    queue.complete(
                                        &planner_task.id,
                                        &agent.name,
                                        &output,
                                        planner_task.version,
                                    );
                                    Ok::<_, SwarmsError>((planner_task.title, output))
                                }
                                Err(e) => {
                                    queue.fail(
                                        &planner_task.id,
                                        &agent.name,
                                        &e.to_string(),
                                        planner_task.version,
                                    );
                                    Err(SwarmsError::Agent {
                                        agent: agent.name.clone(),
                                        message: e.to_string(),
                                    })
                                }
                            }
                        }
                    })
                    .collect();
                let results = run_bounded(jobs, self.max_workers).await;
                for (title, output) in results.into_iter().flatten() {
                    conversation.add(&title, output.clone(), None, None);
                    all_results.push((title, output));
                }
            }
            let verdict_round = self.judge(task, &queue.dependency_results()).await?;
            conversation.add_system(format!(
                "Cycle {}: judge verdict — complete: {} (quality {})",
                cycle + 1,
                verdict_round.is_complete,
                verdict_round.overall_quality
            ));
            let complete = verdict_round.is_complete;
            verdict = Some(verdict_round);
            if complete {
                break;
            }
        }
        Ok(match self.output_type {
            OutputType::Final => Value::String(
                all_results
                    .last()
                    .map(|(_, output)| output.clone())
                    .unwrap_or_default(),
            ),
            _ => {
                let mut map = serde_json::Map::new();
                map.insert(
                    "tasks".to_owned(),
                    serde_json::to_value(queue.snapshot()).unwrap_or(Value::Null),
                );
                if let Some(verdict) = verdict {
                    map.insert(
                        "verdict".to_owned(),
                        serde_json::to_value(verdict).unwrap_or(Value::Null),
                    );
                }
                Value::Object(map)
            }
        })
    }
}

impl_structure!(PlannerWorkerSwarm, SwarmType::PlannerWorkerSwarm);
