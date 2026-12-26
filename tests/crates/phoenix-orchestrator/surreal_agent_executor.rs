use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use async_trait::async_trait;
use phoenix_agent::AgentRunner;
use phoenix_config::Config;
use phoenix_core::{FinishReason, GoalId, ProviderKind, TaskId, Usage};
use phoenix_models::{
    ChatProvider, ChatRequest, ChatResponse, ChatStream, ModelRegistry, ModelRouter, UpstreamModel,
};
use phoenix_storage_surrealdb::{
    ContextWindowRepository, ConversationRepository, GoalRow, RunRepository, TaskRepository,
    TaskRow,
};
use phoenix_storage_surrealdb::{
    SurrealContextWindowRepository, SurrealConversationRepository, SurrealCoreStore, SurrealEngine,
    SurrealRunRepository, SurrealTaskRepository,
};
use phoenix_tools::ToolRegistry;

const OWNER: &str = "local-user";
const WORKER: &str = "surreal-worker";

struct ScriptedProvider {
    responses: Mutex<VecDeque<ChatResponse>>,
}

#[async_trait]
impl ChatProvider for ScriptedProvider {
    fn id(&self) -> &str {
        "mock"
    }

    fn kind(&self) -> ProviderKind {
        ProviderKind::OpenAiCompatible
    }

    async fn complete(&self, _request: &ChatRequest) -> phoenix_core::Result<ChatResponse> {
        self.responses
            .lock()
            .unwrap()
            .pop_front()
            .ok_or_else(|| phoenix_core::PhoenixError::Internal("mock queue empty".into()))
    }

    async fn stream(&self, _request: ChatRequest) -> phoenix_core::Result<ChatStream> {
        Err(phoenix_core::PhoenixError::Unavailable(
            "mock streaming is not implemented".into(),
        ))
    }

    async fn list_models(&self) -> phoenix_core::Result<Vec<UpstreamModel>> {
        Ok(Vec::new())
    }

    async fn embeddings(
        &self,
        _model: &str,
        _texts: &[String],
    ) -> phoenix_core::Result<Vec<Vec<f32>>> {
        Err(phoenix_core::PhoenixError::Unavailable(
            "mock embeddings are not implemented".into(),
        ))
    }
}

fn response(content: &str) -> ChatResponse {
    ChatResponse {
        content: content.into(),
        tool_calls: Vec::new(),
        reasoning_content: None,
        finish_reason: FinishReason::Stop,
        usage: Some(Usage::default()),
        model: "mock-model".into(),
        latency_ms: 1,
        raw_finish: None,
    }
}

fn config() -> Config {
    let mut config = Config {
        default_model: Some("surreal-executor-model".into()),
        providers: vec![phoenix_config::ProviderConfig {
            id: "mock".into(),
            kind: ProviderKind::OpenAiCompatible,
            ..Default::default()
        }],
        models: vec![phoenix_config::ModelConfig {
            id: "surreal-executor-model".into(),
            provider: "mock".into(),
            model: "mock-model".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    config.learning.background_review_enabled = false;
    config
}

#[tokio::test]
async fn agent_executor_runs_a_claimed_task_on_surreal_repositories() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("open embedded SurrealDB");
    let core = SurrealCoreStore::new(engine.clone());
    let conversations: Arc<dyn ConversationRepository> =
        Arc::new(SurrealConversationRepository::new(core.clone(), OWNER));
    let runs: Arc<dyn RunRepository> = Arc::new(SurrealRunRepository::new(core.clone(), OWNER));
    let tasks: Arc<dyn TaskRepository> = Arc::new(SurrealTaskRepository::new(core, OWNER));
    let context_windows: Arc<dyn ContextWindowRepository> =
        Arc::new(SurrealContextWindowRepository::new(engine));

    let goal_id = GoalId::new();
    let task_id = TaskId::new();
    tasks
        .insert_goal(&GoalRow {
            id: goal_id.to_string(),
            title: "Surreal executor acceptance".into(),
            description: None,
            state: "active".into(),
            plan: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            updated_at: None,
            completed_at: None,
            budget: None,
            result: None,
        })
        .await
        .expect("create goal");
    tasks
        .insert_task(&TaskRow {
            id: task_id.to_string(),
            goal_id: goal_id.to_string(),
            parent_id: None,
            title: "execute through the agent runner".into(),
            description: Some("Return the scripted answer.".into()),
            role: None,
            state: "pending".into(),
            priority: 10,
            acceptance: Some("the final answer is persisted".into()),
            result: None,
            error: None,
            attempts: 0,
            max_attempts: 1,
            model: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            updated_at: None,
            started_at: None,
            ended_at: None,
            tokens_in: 0,
            tokens_out: 0,
            cost_micros: 0,
            owner_agent: None,
            board_id: "default".into(),
            column_id: "todo".into(),
            project_id: None,
            project_name: None,
            company_id: None,
            blocked_reason: None,
            evidence: None,
            deadline: None,
            progress: None,
            payload: None,
        })
        .await
        .expect("create task");
    let claim = tasks
        .claim_next_task(WORKER, 1, 30)
        .await
        .expect("claim task")
        .expect("task is claimable");

    let sqlite = phoenix_storage_surrealdb::SurrealRepositories::open_isolated("compat-sentinel")
        .await
        .expect("open isolated compatibility store")
        .store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    let config = config();
    let registry = ModelRegistry::build(&config.models, &config.providers);
    let models = ModelRouter::new(
        vec![Arc::new(ScriptedProvider {
            responses: Mutex::new(VecDeque::from([response(
                "completed by the Surreal executor",
            )])),
        })],
        registry,
        None,
        None,
    );
    let tools = ToolRegistry::new(&[], true, &[]).expect("empty tool registry");
    let runner = AgentRunner::new(sqlite.clone(), config, models, tools)
        .with_conversation_repository(conversations.clone())
        .with_run_repository(runs.clone())
        .with_task_repository(tasks.clone())
        .with_context_window_repository(context_windows);

    let answer = runner
        .execute_claimed_task(&claim, WORKER)
        .await
        .expect("execute claimed task");
    let run_id = answer
        .run_id
        .as_deref()
        .expect("answer has a run id")
        .parse()
        .expect("valid run id");
    let thread_id = answer.thread_id.parse().expect("answer has a thread id");

    let run = runs
        .get_run(run_id)
        .await
        .expect("read run")
        .expect("run exists in SurrealDB");
    assert_eq!(run.state, "completed");
    assert_eq!(
        run.output.as_deref(),
        Some("completed by the Surreal executor")
    );
    assert_eq!(
        tasks
            .list_task_run_ids(task_id)
            .await
            .expect("list run links"),
        vec![run_id]
    );
    let transcript = conversations
        .list_messages(thread_id, 20)
        .await
        .expect("read transcript");
    assert!(transcript.iter().any(|row| row.role == "user"));
    assert!(transcript.iter().any(|row| {
        row.role == "assistant" && row.parts.contains("completed by the Surreal executor")
    }));

    // The compatibility store must hold none of the run, task, goal, thread or transcript.
    assert!(sqlite
        .get_run(run_id)
        .await
        .expect("read SQLite run")
        .is_none());
    assert!(sqlite
        .list_messages(thread_id, 20)
        .await
        .expect("read SQLite transcript")
        .is_empty());
    assert!(sqlite
        .get_task(task_id)
        .await
        .expect("read SQLite task")
        .is_none());
    assert!(sqlite
        .get_goal(goal_id)
        .await
        .expect("read SQLite goal")
        .is_none());
}
