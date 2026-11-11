//! The runtime executor: the part of the scheduler that actually does the work.
//!
//! The three payload kinds map onto the machinery Phoenix already has:
//!
//! * `system_event` — a system message is enqueued into the job's thread. No model call.
//! * `agent_message` — a real agent turn through the same [`phoenix_agent::AgentRunner`] the
//!   chat surface uses, so the turn is persisted, budgeted and auditable.
//! * `command` — an explicit argv that goes through the `exec_command` *tool*, so the shell
//!   allowlist, the path jail, the process sandbox and the output bounds all apply exactly as
//!   they do for a model-driven call. A scheduled command is never a way around the policy.

use phoenix_scheduler::automations::{
    AutomationExecutor, AutomationJob, ExecutionOutcome, Payload, SessionTarget,
};
use phoenix_core::{MessageId, ThreadId};
use phoenix_storage_surrealdb::{ConversationRepository, MessageRow, Store};
use phoenix_tools::ToolRegistry;
use serde_json::json;
use std::sync::Arc;

/// The token a command payload prints when its result should not be shown.
pub const NO_REPLY: &str = "NO_REPLY";

/// Executes automations against the live runtime.
pub struct RuntimeExecutor {
    store: Store,
    conversation_repository: Option<Arc<dyn ConversationRepository>>,
    agent: phoenix_agent::AgentRunner,
    tools: ToolRegistry,
    workspace: Option<String>,
}

impl RuntimeExecutor {
    /// Build the executor.
    pub fn new(
        store: Store,
        agent: phoenix_agent::AgentRunner,
        tools: ToolRegistry,
        workspace: Option<String>,
    ) -> Self {
        Self {
            store,
            conversation_repository: None,
            agent,
            tools,
            workspace,
        }
    }

    /// Use an injected conversation backend for automation thread and message persistence.
    ///
    /// Keeping the repository optional preserves the existing Store-backed SQLite path.
    pub fn with_conversation_repository(
        mut self,
        repository: Arc<dyn ConversationRepository>,
    ) -> Self {
        self.agent = self
            .agent
            .clone()
            .with_conversation_repository(repository.clone());
        self.conversation_repository = Some(repository);
        self
    }

    /// Resolve the thread a job's work happens in.
    ///
    /// A `main` job uses its bound thread, a `custom` job uses its named thread, and an
    /// `isolated` job gets a thread derived from its id so runs never contaminate each other
    /// but the history still accumulates.
    async fn resolve_thread(&self, job: &AutomationJob) -> Result<ThreadId, String> {
        let id = match &job.session_target {
            SessionTarget::Main => job
                .thread_id
                .as_deref()
                .and_then(|value| value.parse::<ThreadId>().ok()),
            SessionTarget::Custom { name } => job
                .thread_id
                .as_deref()
                .and_then(|value| value.parse::<ThreadId>().ok())
                .or_else(|| Some(deterministic_thread_id(name))),
            SessionTarget::Isolated => Some(phoenix_scheduler::automations::service::isolated_thread_id(job)),
        };
        let id = id.unwrap_or_else(|| deterministic_thread_id(&job.id));
        let existing = match self.conversation_repository.as_ref() {
            Some(repository) => repository.get_thread(id).await,
            None => self.store.get_thread(id).await,
        }
        .map_err(|error| error.to_string())?;
        if existing.is_none() {
            match self.conversation_repository.as_ref() {
                Some(repository) => {
                    repository
                        .create_thread(
                            id,
                            Some(&format!("automation: {}", job.name)),
                            self.workspace.as_deref(),
                        )
                        .await
                }
                None => {
                    self.store
                        .create_thread(
                            id,
                            Some(&format!("automation: {}", job.name)),
                            self.workspace.as_deref(),
                        )
                        .await
                }
            }
            .map_err(|error| error.to_string())?;
        }
        Ok(id)
    }

    /// Enqueue a system event into a thread.
    async fn enqueue_system_event(&self, thread_id: ThreadId, text: &str) -> Result<(), String> {
        let row = MessageRow {
            id: MessageId::new().to_string(),
            thread_id: thread_id.to_string(),
            role: "system".into(),
            parts: json!([{"type": "text", "text": text}]).to_string(),
            tool_calls: None,
            tool_call_id: None,
            name: Some("automation".into()),
            created_at: chrono::Utc::now().to_rfc3339(),
            run_id: None,
        };
        match self.conversation_repository.as_ref() {
            Some(repository) => repository.insert_message(&row).await,
            None => self.store.insert_message(&row).await,
        }
        .map_err(|error| error.to_string())
    }

    /// Run a command through the `exec_command` tool.
    async fn run_command(&self, argv: &[String], cwd: Option<&str>) -> ExecutionOutcome {
        if argv.is_empty() {
            return ExecutionOutcome::error("the command payload has no argv");
        }
        let program = argv[0].clone();
        let args = argv[1..].to_vec();
        let mut arguments = json!({
            "program": program,
            "args": args,
            "yield_time_ms": 30_000,
        });
        if let Some(cwd) = cwd {
            arguments["cwd"] = json!(cwd);
        }
        // The tool applies the shell allowlist, the path jail, the sandbox and the output
        // bounds. A scheduled command is never a way around them.
        let output = self.tools.execute("exec_command", &arguments).await;
        if output.is_error {
            return ExecutionOutcome::error(output.content);
        }
        // A command that prints only the silent token produced a result nobody should see.
        if output.content.trim() == NO_REPLY {
            return ExecutionOutcome::silent();
        }
        ExecutionOutcome::ok(output.content)
    }
}

#[async_trait::async_trait]
impl AutomationExecutor for RuntimeExecutor {
    async fn execute(&self, job: &AutomationJob) -> ExecutionOutcome {
        let thread_id = match self.resolve_thread(job).await {
            Ok(thread_id) => thread_id,
            Err(error) => return ExecutionOutcome::error(error),
        };
        match &job.payload {
            Payload::SystemEvent { text } => {
                match self.enqueue_system_event(thread_id, text).await {
                    Ok(()) => ExecutionOutcome::ok(format!(
                        "enqueued a system event into thread {thread_id}"
                    )),
                    Err(error) => ExecutionOutcome::error(error),
                }
            }
            Payload::AgentMessage { message, .. } => {
                let timeout = std::time::Duration::from_secs(1800);
                // The turn runs with the current automation bound, so a next-check proposal
                // the model makes applies to this job and to no other.
                let turn = phoenix_scheduler::automations::scope_current_automation(
                    Some(job.id.clone()),
                    self.agent.execute_turn(thread_id, message),
                );
                let turn = tokio::time::timeout(timeout, turn).await;
                match turn {
                    Ok(Ok(row)) => {
                        let text = serde_json::from_str::<serde_json::Value>(&row.parts)
                            .ok()
                            .and_then(|value| {
                                value
                                    .as_array()
                                    .and_then(|parts| parts.first().cloned())
                                    .and_then(|part| {
                                        part.get("text")
                                            .and_then(serde_json::Value::as_str)
                                            .map(str::to_string)
                                    })
                            })
                            .unwrap_or_else(|| row.parts.clone());
                        ExecutionOutcome::ok(text)
                    }
                    Ok(Err(error)) => ExecutionOutcome::error(error.to_string()),
                    Err(_) => ExecutionOutcome::error("the automation turn timed out"),
                }
            }
            Payload::Command { argv, cwd, .. } => self.run_command(argv, cwd.as_deref()).await,
        }
    }
}

/// A thread identifier derived from a name, so the same automation always finds its thread.
pub(crate) fn deterministic_thread_id(name: &str) -> ThreadId {
    let mut hash: u64 = 1469598103934665603;
    for byte in name.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1099511628211);
    }
    let bytes = hash.to_be_bytes();
    let mut raw = [0u8; 16];
    raw[..8].copy_from_slice(&bytes);
    raw[6] = (raw[6] & 0x0f) | 0x50;
    raw[8] = (raw[8] & 0x3f) | 0x80;
    ThreadId::from_uuid(uuid::Uuid::from_bytes(raw))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Utc};
    use phoenix_scheduler::automations::{AutomationJob, Payload, Schedule, SessionTarget};

    #[tokio::test]
    async fn injected_conversation_repository_owns_automation_thread_and_messages() {
        let directory = tempfile::tempdir().unwrap();
        let sqlite = Store::new(&directory.path().join("sentinel.sqlite")).unwrap();
        let surreal = phoenix_storage_surrealdb::SurrealRepositories::open_in_memory("owner-a")
            .await
            .unwrap();

        let config = phoenix_config::Config::default();
        let models = phoenix_models::build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], false, &[]).unwrap();
        let agent = phoenix_agent::AgentRunner::new(sqlite.clone(), config, models, tools.clone());
        let executor = RuntimeExecutor::new(sqlite.clone(), agent, tools, None)
            .with_conversation_repository(surreal.conversations.clone());
        let job = AutomationJob::new(
            "repository-test",
            Schedule::at(Utc::now() + Duration::hours(1)),
            Payload::SystemEvent {
                text: "persist through the injected repository".to_string(),
            },
            SessionTarget::Custom {
                name: "repository-test".to_string(),
            },
            Some("owner-a".to_string()),
        );

        let thread_id = executor.resolve_thread(&job).await.unwrap();
        executor
            .enqueue_system_event(thread_id, "persist through the injected repository")
            .await
            .unwrap();

        assert!(surreal
            .conversations
            .get_thread(thread_id)
            .await
            .unwrap()
            .is_some());
        let messages = surreal
            .conversations
            .list_messages(thread_id, 10)
            .await
            .unwrap();
        assert_eq!(messages.len(), 1);
        assert!(messages[0]
            .parts
            .contains("persist through the injected repository"));

        // A SQLite row here would prove the injected adapter was bypassed.
        assert!(sqlite.get_thread(thread_id).await.unwrap().is_none());
        assert!(sqlite
            .list_messages(thread_id, 10)
            .await
            .unwrap()
            .is_empty());
    }
}
