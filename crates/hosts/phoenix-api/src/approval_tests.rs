use axum::body::{to_bytes, Body};
use axum::http::{header, Request, StatusCode};
use axum::response::Response;
use axum::Router;
use phoenix_core::{ApprovalId, Budget, BudgetTracker, MessageId, RunId, ThreadId};
use phoenix_storage_surrealdb::engine::value;
use phoenix_storage_surrealdb::{
    ApprovalRow, MessageRow, SurrealRepositories, ToolInvocationStatus,
};
use serde_json::{json, Value};
use surrealdb::types::RecordId;
use tower::ServiceExt;

const ORIGIN: &str = "http://127.0.0.1:3033";
const PASSWORD: &str = "Isolated-Approval-2026!";

async fn request(
    app: &Router,
    method: &str,
    path: &str,
    body: Option<Value>,
    cookie: Option<&str>,
) -> Response {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::ORIGIN, ORIGIN);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    let body = if let Some(body) = body {
        request = request.header(header::CONTENT_TYPE, "application/json");
        Body::from(body.to_string())
    } else {
        Body::empty()
    };
    app.clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap()
}

async fn json(response: Response) -> Value {
    serde_json::from_slice(&to_bytes(response.into_body(), 64 * 1024).await.unwrap()).unwrap()
}

async fn login(app: &Router, email: &str) -> (String, String) {
    let response = request(
        app,
        "POST",
        "/api/v1/auth/login/local",
        Some(json!({"email":email,"password":PASSWORD})),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let cookie = response.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let id = json(response).await["id"].as_str().unwrap().to_string();
    (cookie, id)
}

async fn parked(repositories: &SurrealRepositories) -> (String, RunId) {
    let thread = ThreadId::new();
    repositories
        .conversations
        .create_thread(thread, Some("authorization fixture"), None)
        .await
        .unwrap();
    let run = RunId::new();
    repositories
        .runs
        .create_run_with_parent(run, thread, "fixture", None)
        .await
        .unwrap();
    repositories
        .engine
        .execute_with(
            "UPDATE $run SET state = 'running';",
            vec![("run", value(RecordId::new("run", run.to_string())))],
        )
        .await
        .unwrap();
    let id = ApprovalId::new().to_string();
    repositories
        .approvals
        .create_tool_approval(
            &ApprovalRow {
                id: id.clone(),
                run_id: run.to_string(),
                thread_id: Some(thread.to_string()),
                call_id: Some("fixture-write".into()),
                tool: "fs_write".into(),
                args_json: Some(r#"{"path":"proof.txt","content":"fixture"}"#.into()),
                argument_digest: Some("a".repeat(64)),
                risk: "mutating".into(),
                reason: Some("review".into()),
                state: "pending".into(),
                decision_scope: None,
                created_at: Some(chrono::Utc::now().to_rfc3339()),
                expires_at: Some((chrono::Utc::now() + chrono::Duration::minutes(10)).to_rfc3339()),
                decided_at: None,
                actor: None,
                consumed_at: None,
                note: None,
            },
            &serde_json::to_string(&BudgetTracker::new(Budget::default()).snapshot()).unwrap(),
        )
        .await
        .unwrap();
    (id, run)
}

#[tokio::test]
async fn owned_read_only_accounts_cannot_decide_resume_or_cancel_and_owner_decisions_are_attributed(
) {
    let repositories =
        SurrealRepositories::open_isolated(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE)
            .await
            .unwrap();
    let mut config = phoenix_config::Config::default();
    config.auth.enabled = true;
    config.auth.secure_cookies = false;
    config.auth.allow_registration = true;
    config.server.cors_origins = vec![ORIGIN.into()];
    let models = phoenix_models::build_router(&config, None, None).unwrap();
    let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).unwrap();
    let app = crate::router_with_extras(
        repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE),
        config,
        models,
        tools,
        Vec::new(),
        crate::Extras {
            identity_repository: Some(repositories.identity.clone()),
            ownership_repository: Some(repositories.ownership.clone()),
            run_repository: Some(repositories.runs.clone()),
            conversation_repository: Some(repositories.conversations.clone()),
            approval_repository: Some(repositories.approvals.clone()),
            health_repository: Some(repositories.health.clone()),
            ..Default::default()
        },
    );
    assert_eq!(
        request(
            &app,
            "POST",
            "/api/v1/auth/initialize",
            Some(json!({"email":"owner@fixture.test","password":PASSWORD})),
            None
        )
        .await
        .status(),
        StatusCode::OK
    );
    let (owner_cookie, owner_id) = login(&app, "owner@fixture.test").await;
    assert_eq!(
        request(
            &app,
            "POST",
            "/api/v1/auth/register",
            Some(json!({"email":"viewer@fixture.test","password":PASSWORD})),
            None
        )
        .await
        .status(),
        StatusCode::OK
    );
    let (viewer_cookie, viewer_id) = login(&app, "viewer@fixture.test").await;
    let viewer = repositories.scoped_to(&viewer_id);
    let (approval, run) = parked(&viewer).await;
    assert_eq!(
        request(
            &app,
            "POST",
            "/api/workflows/missing-workflow/plans/1/approve",
            None,
            Some(&viewer_cookie),
        )
        .await
        .status(),
        StatusCode::FORBIDDEN,
        "read-only account must not approve workflow plans"
    );
    assert_eq!(
        request(
            &app,
            "POST",
            "/api/workflows/runs/missing-run/approvals/gate",
            Some(json!({"decision":"approved","expected_revision":1})),
            Some(&viewer_cookie),
        )
        .await
        .status(),
        StatusCode::FORBIDDEN,
        "read-only account must not decide workflow approvals"
    );
    for (path, body) in [
        ("/api/workflows/missing-workflow/plans/1/approve", None),
        (
            "/api/workflows/runs/missing-run/approvals/gate",
            Some(json!({"decision":"approved","expected_revision":1})),
        ),
    ] {
        assert_eq!(
            request(&app, "POST", path, body, Some(&owner_cookie))
                .await
                .status(),
            StatusCode::NOT_FOUND,
            "workflow writers pass authorization before resource lookup: {path}"
        );
    }
    for (path, body) in [
        (
            format!("/api/approvals/{approval}/decision"),
            Some(json!({"allow":true,"scope":"once"})),
        ),
        (format!("/api/approvals/{approval}/resume"), None),
        (format!("/api/approvals/{approval}/resume/async"), None),
        (format!("/api/runs/{run}/cancel"), None),
        (format!("/api/runs/{run}/resume"), None),
    ] {
        assert_eq!(
            request(&app, "POST", &path, body, Some(&viewer_cookie))
                .await
                .status(),
            StatusCode::FORBIDDEN,
            "{path}"
        );
    }
    assert_eq!(
        viewer
            .approvals
            .get_approval(&approval)
            .await
            .unwrap()
            .unwrap()
            .state,
        "pending"
    );
    assert_eq!(
        viewer.runs.get_run(run).await.unwrap().unwrap().state,
        "awaiting_approval"
    );
    assert_eq!(
        request(
            &app,
            "POST",
            &format!("/api/approvals/{approval}/decision"),
            Some(json!({"allow":true})),
            Some(&owner_cookie)
        )
        .await
        .status(),
        StatusCode::FORBIDDEN
    );
    let owner = repositories.scoped_to(&owner_id);
    let (approval, _) = parked(&owner).await;
    let response = request(
        &app,
        "POST",
        &format!("/api/approvals/{approval}/decision"),
        Some(json!({"allow":true,"scope":"once"})),
        Some(&owner_cookie),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let decided = json(response).await;
    assert_eq!(decided["actor"], owner_id);
    assert!(decided.get("args_json").is_none());
    assert!(decided.get("arguments").is_none());
    let review = request(
        &app,
        "GET",
        "/api/approvals/review",
        None,
        Some(&owner_cookie),
    )
    .await;
    assert_eq!(review.status(), StatusCode::OK);
    let rows = json(review).await;
    assert_eq!(rows["data"].as_array().unwrap().len(), 1);
    assert_eq!(rows["data"][0]["state"], "approved");
    assert!(rows["data"][0].get("args_json").is_none());
}

#[tokio::test]
async fn workflow_triggers_and_quarantine_require_authorized_owners(
) -> Result<(), Box<dyn std::error::Error>> {
    let repositories =
        SurrealRepositories::open_isolated(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE).await?;
    let mut config = phoenix_config::Config::default();
    config.auth.enabled = true;
    config.auth.secure_cookies = false;
    config.auth.allow_registration = true;
    config.server.cors_origins = vec![ORIGIN.into()];
    let models = phoenix_models::build_router(&config, None, None)?;
    let tools = phoenix_tools::ToolRegistry::new(&[], true, &[])?;
    let app = crate::router_with_extras(
        repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE),
        config,
        models,
        tools,
        Vec::new(),
        crate::Extras {
            identity_repository: Some(repositories.identity.clone()),
            ownership_repository: Some(repositories.ownership.clone()),
            health_repository: Some(repositories.health.clone()),
            ..Default::default()
        },
    );
    assert_eq!(
        request(
            &app,
            "POST",
            "/api/v1/auth/initialize",
            Some(json!({"email":"workflow-owner@fixture.test","password":PASSWORD})),
            None
        )
        .await
        .status(),
        StatusCode::OK
    );
    let (owner_cookie, _) = login(&app, "workflow-owner@fixture.test").await;
    assert_eq!(
        request(
            &app,
            "POST",
            "/api/v1/auth/register",
            Some(json!({"email":"workflow-viewer@fixture.test","password":PASSWORD})),
            None
        )
        .await
        .status(),
        StatusCode::OK
    );
    let (viewer_cookie, _) = login(&app, "workflow-viewer@fixture.test").await;

    let workflow_response = request(
        &app,
        "POST",
        "/api/workflows",
        Some(json!({"name":"owner workflow","graph":{"nodes":{},"edges":[]}})),
        Some(&owner_cookie),
    )
    .await;
    assert_eq!(workflow_response.status(), StatusCode::CREATED);
    let workflow = json(workflow_response).await;
    let workflow_id = workflow["id"].as_str();
    assert!(workflow_id.is_some(), "created workflow must have an id");
    let Some(workflow_id) = workflow_id else {
        return;
    };

    let trigger_response = request(
        &app,
        "POST",
        "/api/workflows/triggers",
        Some(json!({
            "workflow_id":workflow_id,
            "kind":"manual",
            "pattern":"owner-only",
        })),
        Some(&owner_cookie),
    )
    .await;
    assert_eq!(trigger_response.status(), StatusCode::CREATED);
    let trigger = json(trigger_response).await;
    let trigger_id = trigger["id"].as_str();
    assert!(trigger_id.is_some(), "created trigger must have an id");
    let Some(trigger_id) = trigger_id else {
        return;
    };

    assert_eq!(
        request(
            &app,
            "GET",
            &format!("/api/workflows/{workflow_id}"),
            None,
            Some(&viewer_cookie),
        )
        .await
        .status(),
        StatusCode::NOT_FOUND,
        "another account cannot read the workflow"
    );
    assert_eq!(
        request(
            &app,
            "GET",
            &format!("/api/workflows/triggers/{trigger_id}"),
            None,
            Some(&viewer_cookie),
        )
        .await
        .status(),
        StatusCode::NOT_FOUND,
        "another account cannot read the trigger"
    );
    for (method, suffix) in [
        ("DELETE", ""),
        ("POST", "/arm"),
        ("POST", "/disarm"),
        ("POST", "/fire"),
    ] {
        assert_eq!(
            request(
                &app,
                method,
                &format!("/api/workflows/triggers/{trigger_id}{suffix}"),
                None,
                Some(&viewer_cookie),
            )
            .await
            .status(),
            StatusCode::FORBIDDEN,
            "another account cannot mutate or execute the trigger"
        );
    }
    assert_eq!(
        request(
            &app,
            "POST",
            "/api/workflows/dynamic/execute",
            Some(json!({"graph":{"nodes":{},"edges":[]}})),
            Some(&viewer_cookie),
        )
        .await
        .status(),
        StatusCode::FORBIDDEN,
        "a viewer cannot create a dynamic workflow"
    );
    assert_eq!(
        request(
            &app,
            "GET",
            "/api/workflows/quarantine",
            None,
            Some(&viewer_cookie),
        )
        .await
        .status(),
        StatusCode::FORBIDDEN,
        "quarantine records are restricted to administrators"
    );
    assert_eq!(
        request(
            &app,
            "GET",
            &format!("/api/workflows/triggers/{trigger_id}"),
            None,
            Some(&owner_cookie),
        )
        .await
        .status(),
        StatusCode::OK,
        "the owner retains access after denied requests"
    );
    Ok(())
}

#[tokio::test]
async fn transcript_results_keep_call_identity_and_use_only_owner_scoped_matching_execution_receipts(
) {
    let repositories =
        SurrealRepositories::open_isolated(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE)
            .await
            .unwrap();
    let mut config = phoenix_config::Config::default();
    config.auth.enabled = true;
    config.auth.secure_cookies = false;
    config.auth.allow_registration = true;
    config.server.cors_origins = vec![ORIGIN.into()];
    let models = phoenix_models::build_router(&config, None, None).unwrap();
    let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).unwrap();
    let app = crate::router_with_extras(
        repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE),
        config,
        models,
        tools,
        Vec::new(),
        crate::Extras {
            identity_repository: Some(repositories.identity.clone()),
            ownership_repository: Some(repositories.ownership.clone()),
            run_repository: Some(repositories.runs.clone()),
            conversation_repository: Some(repositories.conversations.clone()),
            tool_ledger_repository: Some(repositories.tool_ledger.clone()),
            health_repository: Some(repositories.health.clone()),
            ..Default::default()
        },
    );
    assert_eq!(
        request(
            &app,
            "POST",
            "/api/v1/auth/initialize",
            Some(json!({"email":"receipt-owner@fixture.test","password":PASSWORD})),
            None
        )
        .await
        .status(),
        StatusCode::OK
    );
    let (cookie, owner) = login(&app, "receipt-owner@fixture.test").await;
    let scoped = repositories.scoped_to(&owner);
    let thread = ThreadId::new();
    scoped
        .conversations
        .create_thread(thread, Some("receipt fixture"), None)
        .await
        .unwrap();
    let run = RunId::new();
    scoped
        .runs
        .create_run_with_parent(run, thread, "fixture", None)
        .await
        .unwrap();
    let other_run = RunId::new();
    scoped
        .runs
        .create_run_with_parent(other_run, thread, "other fixture", None)
        .await
        .unwrap();
    let outcomes = [
        (
            "completed-call",
            Some(ToolInvocationStatus::Completed),
            "completed",
        ),
        ("denied-call", Some(ToolInvocationStatus::Denied), "denied"),
        (
            "uncertain-call",
            Some(ToolInvocationStatus::Indeterminate),
            "indeterminate",
        ),
        ("missing-call", None, "unknown"),
    ];
    for (call, status, _) in outcomes {
        let arguments = json!({"path":format!("{call}.txt")});
        if let Some(status) = status {
            scoped
                .tool_ledger
                .begin_tool_invocation(
                    run,
                    call,
                    "fs_write",
                    &phoenix_storage_surrealdb::tool_ledger::args_digest(&arguments),
                    false,
                )
                .await
                .unwrap();
            scoped
                .tool_ledger
                .finish_tool_invocation(run, call, status)
                .await
                .unwrap();
        } else {
            scoped
                .tool_ledger
                .begin_tool_invocation(
                    other_run,
                    call,
                    "fs_write",
                    &phoenix_storage_surrealdb::tool_ledger::args_digest(&arguments),
                    false,
                )
                .await
                .unwrap();
            scoped
                .tool_ledger
                .finish_tool_invocation(other_run, call, ToolInvocationStatus::Completed)
                .await
                .unwrap();
        }
        scoped
            .conversations
            .insert_message(&MessageRow {
                id: MessageId::new().to_string(),
                thread_id: thread.to_string(),
                role: "tool".into(),
                parts: json!([{"type":"text","text":format!("measured output for {call}")}])
                    .to_string(),
                tool_calls: None,
                tool_call_id: Some(call.into()),
                name: Some("fs_write".into()),
                created_at: chrono::Utc::now().to_rfc3339(),
                run_id: Some(run.to_string()),
            })
            .await
            .unwrap();
    }
    for path in [
        format!("/api/threads/{thread}/messages"),
        format!("/api/threads/{thread}/messages/page?limit=50"),
        format!("/api/threads/{thread}/runs/{run}/messages"),
    ] {
        let response = request(&app, "GET", &path, None, Some(&cookie)).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        let body = json(response).await;
        let rows = body["data"].as_array().unwrap();
        assert_eq!(rows.len(), outcomes.len());
        for (call, receipt, status) in outcomes {
            let row = rows.iter().find(|row| row["tool_call_id"] == call).unwrap();
            assert_eq!(row["name"], "fs_write");
            assert_eq!(row["status"], status);
            assert_eq!(
                row["parts"][0]["text"],
                format!("measured output for {call}")
            );
            if receipt.is_some() {
                assert_eq!(row["tool_receipt"]["source"], "tool_invocation_ledger");
                assert_eq!(row["tool_receipt"]["run_id"], run.to_string());
            } else {
                assert!(row.get("tool_receipt").is_none());
            }
        }
    }
    assert_eq!(
        request(
            &app,
            "POST",
            "/api/v1/auth/register",
            Some(json!({"email":"receipt-viewer@fixture.test","password":PASSWORD})),
            None
        )
        .await
        .status(),
        StatusCode::OK
    );
    let (foreign_cookie, _) = login(&app, "receipt-viewer@fixture.test").await;
    assert_eq!(
        request(
            &app,
            "GET",
            &format!("/api/threads/{thread}/messages/page"),
            None,
            Some(&foreign_cookie)
        )
        .await
        .status(),
        StatusCode::FORBIDDEN
    );
}
