use axum::body::{to_bytes, Body};
use http::{Request, StatusCode};
use phoenix_config::Config;
use phoenix_core::{ApprovalId, RunId, RunState, ThreadId};
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage_surrealdb::{ApprovalRepository, ConversationRepository, RunRepository};
use phoenix_storage_surrealdb::{
    SurrealApprovalRepository, SurrealConversationRepository, SurrealCoreStore, SurrealEngine,
    SurrealRunRepository,
};
use phoenix_tools::ToolRegistry;
use serde_json::Value;
use tower::ServiceExt;

#[tokio::test]
async fn approval_api_lists_and_decides_in_surreal_without_sqlite_rows() {
    let sqlite = phoenix_storage_surrealdb::SurrealRepositories::open_isolated("compat-sentinel")
        .await
        .unwrap()
        .store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    let config = Config::default();
    let models = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config.models, &config.providers),
        None,
        None,
    );
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    let core = SurrealCoreStore::new(SurrealEngine::open_isolated().await.unwrap());
    let conversations = SurrealConversationRepository::new(core.clone(), "local-user");
    let runs = SurrealRunRepository::new(core.clone(), "local-user");
    let approvals = SurrealApprovalRepository::new(core, "local-user");
    let thread_id = ThreadId::new();
    let run_id = RunId::new();
    conversations
        .create_thread(thread_id, Some("approval flow"), None)
        .await
        .unwrap();
    runs.create_run_with_parent(run_id, thread_id, "run with approval", None)
        .await
        .unwrap();
    for state in [RunState::Planning, RunState::Ready, RunState::Running] {
        runs.transition_state(run_id, state, None).await.unwrap();
    }
    let approval_id = ApprovalId::new();
    let approval = phoenix_storage_surrealdb::ApprovalRow {
        id: approval_id.to_string(),
        run_id: run_id.to_string(),
        thread_id: Some(thread_id.to_string()),
        call_id: Some("tool-call-1".into()),
        tool: "fs_write".into(),
        args_json: Some(r#"{"path":"note.txt","content":"safe"}"#.into()),
        argument_digest: Some("digest-1".into()),
        risk: "write".into(),
        reason: Some("write a local note".into()),
        state: "pending".into(),
        decision_scope: None,
        created_at: Some(chrono::Utc::now().to_rfc3339()),
        expires_at: Some((chrono::Utc::now() + chrono::Duration::minutes(15)).to_rfc3339()),
        decided_at: None,
        actor: None,
        consumed_at: None,
        note: None,
    };
    approvals
        .create_tool_approval(&approval, r#"{"steps":4}"#)
        .await
        .unwrap();
    assert!(sqlite.get_approval(approval_id).await.unwrap().is_none());

    let app = phoenix_api::router_with_extras(
        sqlite.clone(),
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            approval_repository: Some(std::sync::Arc::new(approvals.clone())),
            ..Default::default()
        },
    );
    let pending = app
        .clone()
        .oneshot(Request::get("/api/approvals").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(pending.status(), StatusCode::OK);
    let pending: Value =
        serde_json::from_slice(&to_bytes(pending.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    assert_eq!(pending["data"][0]["id"], approval_id.to_string());

    let decided = app
        .oneshot(
            Request::post(format!("/api/approvals/{approval_id}/decision"))
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"allow":true,"scope":"session","note":"reviewed"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(decided.status(), StatusCode::OK);
    let decided: Value =
        serde_json::from_slice(&to_bytes(decided.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    assert_eq!(decided["state"], "approved");
    assert_eq!(decided["decision_scope"], "session");
    assert_eq!(decided["actor"], "local-operator");
    assert!(sqlite.get_approval(approval_id).await.unwrap().is_none());
    assert_eq!(runs.get_run(run_id).await.unwrap().unwrap().state, "ready");
}
