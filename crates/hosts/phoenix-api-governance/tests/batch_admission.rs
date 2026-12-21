//! Route-level delegation admission for the durable subagent batch create
//! route.
//!
//! Every case runs through this crate's real axum router mounted on a minimal
//! `AppState`, against an isolated database of the configured external
//! SurrealDB service - never a local or in-memory datastore. The negative comes
//! first: a bot at its child cap must be refused with the typed reason and
//! leave no batch row behind, while a bot with a different policy is admitted
//! in the same run.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use serde_json::{json, Value};
use tokio::sync::{Mutex, Notify, RwLock, Semaphore};
use tower::ServiceExt as _;

use phoenix_api_kernel::auth::AuthService;
use phoenix_api_kernel::background_jobs::BackgroundJobDispatcher;
use phoenix_api_kernel::{AppState, AppStateFields, PeerDiscoveryRuntime, RuntimeConfigState};
use phoenix_storage_surrealdb::{Store, SurrealRepositories, LOCAL_OWNER_SCOPE};

/// Opens this crate's route family on a fresh isolated database of the
/// external test store. Fails closed: there is no embedded fallback.
async fn external_app() -> (Router, SurrealRepositories, String) {
    let surreal = phoenix_storage_surrealdb::SurrealConfig::isolated_for_tests()
        .expect("the isolated external SurrealDB test store is configured");
    assert!(
        matches!(
            surreal.endpoint,
            phoenix_storage_surrealdb::config::SurrealEndpoint::Remote { .. }
        ),
        "the route tests run only against the external SurrealDB service"
    );
    let database = surreal.database.clone();
    let repositories = SurrealRepositories::open(&surreal, LOCAL_OWNER_SCOPE)
        .await
        .expect("open the isolated external database");
    let store = repositories.store_for_owner(LOCAL_OWNER_SCOPE);
    let config = phoenix_config::Config::default();
    let models = phoenix_models::build_router(&config, None, None).expect("build the model router");
    let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).expect("empty tool registry");
    let state = AppState::new(AppStateFields {
        store: store.clone(),
        background_job_dispatcher: BackgroundJobDispatcher::new(Arc::new(Semaphore::new(1))),
        background_job_queue_admission: Arc::new(Semaphore::new(1)),
        background_job_cancellations: Arc::default(),
        config: config.clone(),
        runtime_config: RuntimeConfigState::from_boot(&config),
        agent: phoenix_agent::AgentRunner::new(
            store.clone(),
            config.clone(),
            models.clone(),
            tools.clone(),
        ),
        tools,
        voice_tickets: phoenix_voice::VoiceTickets::default(),
        vitals_sampler: Arc::new(Mutex::new(phoenix_vitals::Sampler::new())),
        plugin_statuses: Vec::new(),
        plugin_health_checker: None,
        memory_plugin_available: false,
        memory: phoenix_memory::MemoryService::new(Arc::new(store.clone())),
        channels: Arc::new(RwLock::new(phoenix_channels::ChannelManager::new(
            store.clone(),
        ))),
        a2a_cards: Arc::default(),
        council_cases: Arc::default(),
        capability_ledger: None,
        memory_repository_injected: false,
        artifact_repository: None,
        file_intent_repository: None,
        plan_evolution_repository: None,
        assessment_repository: None,
        scope_repository: None,
        worktree_repository: None,
        session_snapshot_repository: None,
        provider_diagnostics_repository: None,
        run_recovery_repository: None,
        overnight_run_repository: None,
        company_os_repository: None,
        conversation_repository: None,
        cross_session_repository: None,
        session_search_repository: None,
        context_window_repository: None,
        run_repository: None,
        routing_repository: None,
        task_repository: None,
        mcp_task_repository: None,
        war_room_repository: None,
        mcp_task_worker_available: false,
        task_worker_available: false,
        bot_repository: None,
        delegation_repository: None,
        swarm_repository: None,
        agent_message_repository: None,
        bot_config_repository: None,
        managed_subagent_repository: None,
        goal_repository: None,
        goal_contract_repository: None,
        tool_ledger_repository: None,
        approval_repository: Arc::new(store.clone()),
        ownership_repository: Arc::new(store.clone()),
        usage_repository: None,
        audit_repository: None,
        scheduled_job_repository: None,
        cron_repository: None,
        notification_repository: None,
        operations_repository: None,
        repair_repository: None,
        estop_repository: None,
        mod_repository: None,
        skill_repository: None,
        assistant_repository: None,
        evolution_repository: Arc::new(store.clone()),
        capability_repository: None,
        learning_repository: None,
        workflow_repository: None,
        group_graph_repository: None,
        project_repository: None,
        proactive_candidate_repository: None,
        peer_repository: None,
        peer_discovery_runtime: Arc::new(PeerDiscoveryRuntime::default()),
        peer_agent_turn_admission: Arc::new(Mutex::new(0)),
        subagent_batch_recovery_notify: Arc::new(Notify::new()),
        health_repository: None,
        scorecard_repository: None,
        autopilot: None,
        models,
        auth: AuthService::new(store.clone(), &config).expect("the auth service builds"),
        automations: phoenix_scheduler::automations::AutomationService::new(Arc::new(
            store.clone(),
        )),
        capture: None,
        letta: None,
        graph: None,
        workflow_executor: None,
    });
    let app = Router::new()
        .merge(phoenix_api_governance::governance::batches::router())
        .with_state(state);
    (app, repositories, database)
}

async fn cleanup(repositories: SurrealRepositories, database: String) {
    repositories
        .engine
        .remove_database(&database)
        .await
        .expect("remove the isolated test database");
}

async fn request(
    app: &Router,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(path);
    let body = match body {
        Some(value) => {
            builder = builder.header("content-type", "application/json");
            Body::from(value.to_string())
        }
        None => Body::empty(),
    };
    let response = app
        .clone()
        .oneshot(builder.body(body).expect("a valid request"))
        .await
        .expect("the router answered");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("a readable body");
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("a JSON body")
    };
    (status, value)
}

/// Registers one bot record directly, with an optional delegation declaration.
async fn create_bot(store: &Store, name: &str, delegation: Option<Value>) -> String {
    let metadata = delegation.map(|policy| json!({"delegation": policy}));
    let bot = store
        .create_bot(phoenix_storage_surrealdb::BotSpec {
            name,
            display_name: None,
            role: "general",
            soul: None,
            model: None,
            department: None,
            capabilities: &[],
            toolsets: &[],
            skills: &[],
            budget: None,
            max_concurrency: 1,
            metadata: metadata.as_ref(),
            actor: "operator",
        })
        .await
        .expect("the bot is created");
    bot.id
}

/// Seeds one active child run attributed to the bot, the usage the child cap
/// is measured from.
async fn seed_active_child(store: &Store, bot_id: &str) {
    let parent_thread = phoenix_core::ThreadId::new();
    store
        .create_thread(parent_thread, None, None)
        .await
        .expect("the parent thread exists");
    let parent_run = phoenix_core::RunId::new();
    store
        .create_run(parent_run, parent_thread, "parent request")
        .await
        .expect("the parent run exists");
    let child_thread = phoenix_core::ThreadId::new();
    store
        .create_thread(child_thread, None, None)
        .await
        .expect("the child thread exists");
    let child_run = phoenix_core::RunId::new();
    store
        .create_run_with_parent(child_run, child_thread, "child task", Some(parent_run))
        .await
        .expect("the child run exists");
    store
        .set_run_agent(child_run, bot_id)
        .await
        .expect("the child run records its bot");
}

async fn batch_rows(app: &Router) -> Vec<Value> {
    let (status, listed) = request(app, "GET", "/api/subagents/batches", None).await;
    assert_eq!(status, StatusCode::OK, "listing batches: {listed}");
    listed["data"].as_array().expect("a batch list").clone()
}

#[tokio::test]
async fn a_bot_at_its_cap_is_refused_by_the_route_and_no_batch_row_is_created() {
    let (app, repositories, database) = external_app().await;
    let store = repositories.store_for_owner(LOCAL_OWNER_SCOPE);

    let bot_a = create_bot(
        &store,
        "cap-bot-a",
        Some(json!({"can_delegate": true, "max_children": 1})),
    )
    .await;
    seed_active_child(&store, &bot_a).await;

    let (status, refusal) = request(
        &app,
        "POST",
        "/api/subagents/batches",
        Some(json!({"bot_id": bot_a, "prompts": ["one"]})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "refusal: {refusal}");
    let detail = refusal["detail"].as_str().expect("a refusal message");
    assert!(detail.contains("child cap of 1"), "{detail}");
    assert!(detail.contains("1 active plus 1 requested"), "{detail}");
    assert!(
        batch_rows(&app).await.is_empty(),
        "a refused admission must not create a batch row"
    );

    // Bot B has a different policy and is admitted in the same run, even
    // though bot A is still at its cap.
    let bot_b = create_bot(
        &store,
        "cap-bot-b",
        Some(json!({"can_delegate": true, "max_children": 4})),
    )
    .await;
    let (status, created) = request(
        &app,
        "POST",
        "/api/subagents/batches",
        Some(json!({"bot_id": bot_b, "prompts": ["one", "two"]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "bot B: {created}");
    assert_eq!(created["data"]["task_count"], json!(2));
    assert_eq!(batch_rows(&app).await.len(), 1);

    cleanup(repositories, database).await;
}

#[tokio::test]
async fn a_cancelled_batch_cannot_be_recreated() {
    let (app, repositories, database) = external_app().await;
    let store = repositories.store_for_owner(LOCAL_OWNER_SCOPE);
    let bot = create_bot(
        &store,
        "cancel-bot",
        Some(json!({"can_delegate": true, "max_children": 4})),
    )
    .await;
    let (status, created) = request(
        &app,
        "POST",
        "/api/subagents/batches",
        Some(json!({"bot_id": bot, "prompts": ["one"]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let batch_id = created["data"]["id"]
        .as_str()
        .expect("the batch response carries data.id")
        .to_owned();

    let (status, cancelled) = request(
        &app,
        "PATCH",
        &format!("/api/subagents/batches/{batch_id}/state"),
        Some(json!({"state": "cancelled"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "cancelling: {cancelled}");

    let (status, refusal) = request(
        &app,
        "POST",
        "/api/subagents/batches",
        Some(json!({"bot_id": bot, "retry_of": batch_id, "prompts": ["again"]})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "recreating: {refusal}");
    assert!(
        refusal["detail"]
            .as_str()
            .expect("a refusal message")
            .contains("cancelled"),
        "{refusal}"
    );
    assert_eq!(
        batch_rows(&app).await.len(),
        1,
        "a cancelled batch is never duplicated"
    );

    cleanup(repositories, database).await;
}

#[tokio::test]
async fn a_bot_without_a_declared_policy_cannot_delegate() {
    let (app, repositories, database) = external_app().await;
    let store = repositories.store_for_owner(LOCAL_OWNER_SCOPE);
    let bot = create_bot(&store, "plain-bot", None).await;
    let (status, refusal) = request(
        &app,
        "POST",
        "/api/subagents/batches",
        Some(json!({"bot_id": bot, "prompts": ["one"]})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "an undeclared policy must fail closed: {refusal}"
    );
    assert!(
        refusal["detail"]
            .as_str()
            .expect("a refusal message")
            .contains("not allowed to delegate"),
        "{refusal}"
    );
    assert!(batch_rows(&app).await.is_empty());

    cleanup(repositories, database).await;
}

#[tokio::test]
async fn a_request_without_a_bot_keeps_the_legacy_batch_path() {
    let (app, repositories, database) = external_app().await;
    let (status, created) = request(
        &app,
        "POST",
        "/api/subagents/batches",
        Some(json!({"prompts": ["one", "two"]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(batch_rows(&app).await.len(), 1);

    cleanup(repositories, database).await;
}
