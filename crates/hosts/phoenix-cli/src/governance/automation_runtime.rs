use phoenix_core::{MessageId, ThreadId};
use phoenix_scheduler::automations::{
    AutomationExecutor, AutomationJob, ExecutionOutcome, Payload, SessionTarget,
};
use phoenix_storage_surrealdb::{ConversationRepository, MessageRow, Store};
use phoenix_tools::ToolRegistry;
use serde_json::json;
use std::sync::Arc;

pub const NO_REPLY: &str = "NO_REPLY";

/// Default bound on one automation agent turn when the payload carries no
/// `timeout_seconds`. A payload value is clamped to the scheduler's documented
/// maximum, so a job can shorten or lengthen its turn but never exceed the
/// shared budget ceiling.
pub const DEFAULT_AUTOMATION_TURN_TIMEOUT_SECONDS: u64 = 1800;

pub struct RuntimeExecutor {
    store: Store,
    conversation_repository: Option<Arc<dyn ConversationRepository>>,
    agent: phoenix_agent::AgentRunner,
    tools: ToolRegistry,
    workspace: Option<String>,
}

impl RuntimeExecutor {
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
            SessionTarget::Isolated => Some(
                phoenix_scheduler::automations::service::isolated_thread_id(job),
            ),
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
        let output = self.tools.execute("exec_command", &arguments).await;
        if output.is_error {
            return ExecutionOutcome::error(output.content);
        }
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
            Payload::AgentMessage {
                message,
                timeout_seconds,
                ..
            } => {
                // The executor applies the same resolved model the scheduler
                // preflight probed: job-level selection first, then the
                // payload's own model, else the agent default. Dropping it here
                // used to run (and record) the default model while the
                // preflight checked a different one.
                let agent = match job.requested_model() {
                    Some(model) => match self.agent.with_model_override(model) {
                        Ok(agent) => agent,
                        Err(error) => return ExecutionOutcome::error(error.to_string()),
                    },
                    None => self.agent.clone(),
                };
                let timeout = std::time::Duration::from_secs(
                    timeout_seconds
                        .unwrap_or(DEFAULT_AUTOMATION_TURN_TIMEOUT_SECONDS)
                        .clamp(
                            1,
                            phoenix_scheduler::automations::job::MAX_AGENT_TIMEOUT_SECONDS,
                        ),
                );
                let turn = phoenix_scheduler::automations::scope_current_automation(
                    Some(job.id.clone()),
                    agent.execute_turn(thread_id, message),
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
    use serde_json::Value;

    #[tokio::test]
    async fn injected_conversation_repository_owns_automation_thread_and_messages() {
        let directory = tempfile::tempdir().unwrap();
        let sqlite = Store::new(&directory.path().join("sentinel.sqlite")).unwrap();
        let surreal = phoenix_storage_surrealdb::SurrealRepositories::open_isolated("owner-a")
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

        assert!(sqlite.get_thread(thread_id).await.unwrap().is_none());
        assert!(sqlite
            .list_messages(thread_id, 10)
            .await
            .unwrap()
            .is_empty());
    }

    /// A provider that records the model of every request it serves, so the
    /// test can assert which model actually ran.
    #[derive(Clone, Default)]
    struct RecordingProvider {
        requested_models: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    }

    #[async_trait::async_trait]
    impl phoenix_models::ChatProvider for RecordingProvider {
        fn id(&self) -> &str {
            "record"
        }
        fn kind(&self) -> phoenix_core::ProviderKind {
            phoenix_core::ProviderKind::OpenAiCompatible
        }
        async fn complete(
            &self,
            request: &phoenix_models::ChatRequest,
        ) -> phoenix_core::Result<phoenix_models::ChatResponse> {
            self.requested_models
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(request.model.clone());
            Ok(phoenix_models::ChatResponse {
                content: "automation answer".into(),
                tool_calls: Vec::new(),
                reasoning_content: None,
                finish_reason: phoenix_core::FinishReason::Stop,
                usage: Some(phoenix_core::Usage::default()),
                model: request.model.clone(),
                latency_ms: 0,
                raw_finish: None,
            })
        }
        async fn stream(
            &self,
            _request: phoenix_models::ChatRequest,
        ) -> phoenix_core::Result<phoenix_models::ChatStream> {
            Err(phoenix_core::PhoenixError::Internal(
                "the automation executor uses the buffered path".into(),
            ))
        }
        async fn list_models(&self) -> phoenix_core::Result<Vec<phoenix_models::UpstreamModel>> {
            Ok(Vec::new())
        }
        async fn embeddings(
            &self,
            _model: &str,
            _texts: &[String],
        ) -> phoenix_core::Result<Vec<Vec<f32>>> {
            Ok(Vec::new())
        }
    }

    #[tokio::test]
    async fn automation_payload_model_is_the_model_that_runs_and_is_recorded_on_the_attempt() {
        let surreal =
            phoenix_storage_surrealdb::SurrealRepositories::open_isolated("automation-model")
                .await
                .unwrap();
        // Complete the schema with the documented release step: a normal boot
        // defers the reviewed data groups (which also carry historical DDL).
        surreal.engine.apply_pending_data_backfills().await.unwrap();
        let store = surreal.store_for_owner("automation-model");

        let provider = RecordingProvider::default();
        let mut config = phoenix_config::Config {
            default_model: Some("default-model".into()),
            ..phoenix_config::Config::default()
        };
        config.providers.push(phoenix_config::ProviderConfig {
            id: "record".into(),
            kind: phoenix_core::ProviderKind::OpenAiCompatible,
            ..phoenix_config::ProviderConfig::default()
        });
        for model_id in ["default-model", "payload-model"] {
            config.models.push(phoenix_config::ModelConfig {
                id: model_id.into(),
                provider: "record".into(),
                model: model_id.into(),
                ..phoenix_config::ModelConfig::default()
            });
        }
        let registry = phoenix_models::ModelRegistry::build(&config.models, &config.providers);
        let models = phoenix_models::ModelRouter::new(
            vec![std::sync::Arc::new(provider.clone())],
            registry,
            None,
            None,
        );
        let tools = ToolRegistry::new(&[], false, &[]).unwrap();
        let agent = phoenix_agent::AgentRunner::new(store.clone(), config, models, tools.clone());
        let executor = RuntimeExecutor::new(store.clone(), agent, tools, None);
        let job = AutomationJob::new(
            "payload-model-test",
            Schedule::at(Utc::now() + Duration::hours(1)),
            Payload::AgentMessage {
                message: "answer with the payload model".to_string(),
                model: Some("payload-model".to_string()),
                timeout_seconds: None,
            },
            SessionTarget::Isolated,
            None,
        );

        let outcome = executor.execute(&job).await;
        assert_eq!(
            outcome.status,
            phoenix_scheduler::automations::RunStatus::Ok,
            "the automation turn must succeed: {:?}",
            outcome.error
        );

        let requested = provider.requested_models.lock().unwrap().clone();
        assert_eq!(
            requested,
            vec!["payload-model".to_string()],
            "the executor must send the payload model, not the configured default"
        );

        let thread_id = phoenix_scheduler::automations::service::isolated_thread_id(&job);
        let runs = store.list_runs_for_thread(thread_id, 10).await.unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(
            runs[0].model.as_deref(),
            Some("payload-model"),
            "the durable run attempt must record the effective model"
        );
        let run_id: phoenix_core::RunId = runs[0].id.parse().unwrap();
        let model_requests: Vec<Value> = store
            .list_events_after(run_id, 0, 50)
            .await
            .unwrap()
            .into_iter()
            .filter(|event| event.kind == "model.request")
            .filter_map(|event| serde_json::from_str::<Value>(&event.payload).ok())
            .collect();
        assert!(
            !model_requests.is_empty(),
            "the provider attempt must be recorded in the run journal"
        );
        assert_eq!(model_requests[0]["model"], "payload-model");
    }
}
