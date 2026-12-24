use phoenix_storage_surrealdb::{McpTaskRepository, McpTaskRow, NotificationRepository};
use phoenix_storage_surrealdb::{
    SurrealCoreStore, SurrealEngine, SurrealMcpTaskRepository, SurrealNotificationRepository,
};

fn task() -> McpTaskRow {
    let created = chrono::Utc::now() - chrono::Duration::seconds(2);
    let created_at = timestamp(created);
    McpTaskRow {
        id: "mcp-task-notification-test".into(),
        owner_id: "owner-a".into(),
        thread_id: "thread-a".into(),
        run_id: Some("run-a".into()),
        tool_call_id: Some("call-a".into()),
        server_id: "research".into(),
        driver_name: "research".into(),
        remote_task_id: "remote-a".into(),
        task_name: "start_research".into(),
        status: "working".into(),
        poll_tool: "get_task".into(),
        cancel_tool: Some("cancel_task".into()),
        result_json: None,
        result_preview: None,
        result_truncated: false,
        result_artifact_json: None,
        input_required_json: None,
        driver_data_json: "{}".into(),
        error: None,
        cancel_requested: false,
        last_polled_at: None,
        last_poll_error: None,
        poll_attempt_count: 0,
        consecutive_poll_error_count: 0,
        next_poll_at: Some(created_at.clone()),
        cancel_attempt_count: 0,
        last_cancel_error: None,
        next_cancel_at: None,
        notification_status: "none".into(),
        notification_error: None,
        notification_attempt_count: 0,
        notification_run_id: None,
        notification_next_at: None,
        notification_lease_owner: None,
        notification_lease_expires_at: None,
        notification_dispatch_attempt: 0,
        notification_capacity_wait_count: 0,
        lease_owner: None,
        lease_expires_at: None,
        completed_at: None,
        created_at: created_at.clone(),
        updated_at: created_at,
    }
}

fn timestamp(value: chrono::DateTime<chrono::Utc>) -> String {
    value.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

#[tokio::test]
async fn terminal_task_transition_creates_one_owner_scoped_inbox_notice_atomically() {
    let engine = SurrealEngine::open_isolated().await.unwrap();
    let tasks = SurrealMcpTaskRepository::new(engine.clone(), "owner-a");
    let owner_notifications =
        SurrealNotificationRepository::new(SurrealCoreStore::new(engine.clone()), "owner-a");
    let other_notifications = owner_notifications.scoped_to("owner-b");
    tasks.insert(&task()).await.unwrap();

    let now = chrono::Utc::now();
    let claimed = tasks
        .claim_due_tasks(
            &timestamp(now),
            "worker-a",
            &timestamp(now + chrono::Duration::seconds(30)),
            10,
        )
        .await
        .unwrap();
    assert_eq!(claimed.len(), 1);

    assert!(tasks
        .apply_snapshot(phoenix_storage_surrealdb::SnapshotApplyRequest {
            task_id: "mcp-task-notification-test",
            lease_owner: "worker-a",
            status: "completed",
            result_json: Some("{\"ok\":true}"),
            result_preview: None,
            result_truncated: false,
            result_artifact_json: None,
            input_required_json: None,
            error: None,
            next_poll_at: None,
            polled_at: &timestamp(chrono::Utc::now()),
        })
        .await
        .unwrap());

    let task_row = tasks
        .get("thread-a", "mcp-task-notification-test")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(task_row.notification_status, "pending");
    assert_eq!(task_row.notification_attempt_count, 0);
    assert!(task_row.notification_next_at.is_some());
    let notices = owner_notifications
        .list_notifications(None, 10)
        .await
        .unwrap();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].kind, "mcp_task");
    assert!(notices[0].subject.contains("mcp-task-notification-test"));
    assert!(other_notifications
        .list_notifications(None, 10)
        .await
        .unwrap()
        .is_empty());

    let now = chrono::Utc::now();
    let claimed = tasks
        .claim_notification_work(
            &timestamp(now),
            "notification-worker-a",
            &timestamp(now + chrono::Duration::seconds(30)),
            10,
        )
        .await
        .unwrap();
    assert_eq!(claimed.len(), 1);
    assert_eq!(claimed[0].notification_status, "pending");
    assert!(tasks
        .mark_notification_dispatched(
            "mcp-task-notification-test",
            "notification-worker-a",
            "run-notification-a",
            &timestamp(now + chrono::Duration::seconds(5)),
            &timestamp(chrono::Utc::now()),
        )
        .await
        .unwrap());
    let dispatched = tasks
        .get("thread-a", "mcp-task-notification-test")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(dispatched.notification_status, "dispatched");
    assert_eq!(
        dispatched.notification_run_id.as_deref(),
        Some("run-notification-a")
    );
    assert_eq!(dispatched.notification_attempt_count, 1);

    let now = chrono::Utc::now();
    let claimed = tasks
        .claim_notification_work(
            &timestamp(now + chrono::Duration::seconds(6)),
            "notification-worker-b",
            &timestamp(now + chrono::Duration::seconds(36)),
            10,
        )
        .await
        .unwrap();
    assert_eq!(claimed.len(), 1);
    assert!(tasks
        .defer_notification_run(
            "mcp-task-notification-test",
            "notification-worker-b",
            &timestamp(now + chrono::Duration::seconds(11)),
            &timestamp(now + chrono::Duration::seconds(6)),
        )
        .await
        .unwrap());
    let deferred = tasks
        .get("thread-a", "mcp-task-notification-test")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(deferred.notification_status, "dispatched");
    assert_eq!(
        deferred.notification_run_id.as_deref(),
        Some("run-notification-a")
    );
    assert_eq!(deferred.notification_attempt_count, 1);

    // The lease was cleared by the successful commit, so replay cannot create a duplicate.
    assert!(!tasks
        .apply_snapshot(phoenix_storage_surrealdb::SnapshotApplyRequest {
            task_id: "mcp-task-notification-test",
            lease_owner: "worker-a",
            status: "completed",
            result_json: Some("{\"ok\":true}"),
            result_preview: None,
            result_truncated: false,
            result_artifact_json: None,
            input_required_json: None,
            error: None,
            next_poll_at: None,
            polled_at: &timestamp(chrono::Utc::now()),
        })
        .await
        .unwrap());
    assert_eq!(
        owner_notifications
            .list_notifications(None, 10)
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn terminal_cancellation_also_creates_one_owner_scoped_inbox_notice() {
    let engine = SurrealEngine::open_isolated().await.unwrap();
    let tasks = SurrealMcpTaskRepository::new(engine.clone(), "owner-a");
    let notifications =
        SurrealNotificationRepository::new(SurrealCoreStore::new(engine), "owner-a");
    tasks.insert(&task()).await.unwrap();
    assert!(tasks
        .request_cancel("thread-a", "mcp-task-notification-test")
        .await
        .unwrap());

    let now = chrono::Utc::now();
    let lease_expires = now + chrono::Duration::seconds(30);
    let claims = tasks
        .claim_cancel_requests(
            &timestamp(now),
            "worker-cancel",
            &timestamp(lease_expires),
            10,
        )
        .await
        .unwrap();
    assert_eq!(claims.len(), 1);

    assert!(tasks
        .apply_cancel_snapshot(
            "mcp-task-notification-test",
            "worker-cancel",
            "cancelled",
            None,
            None,
            &timestamp(chrono::Utc::now()),
        )
        .await
        .unwrap());
    let notices = notifications.list_notifications(None, 10).await.unwrap();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].kind, "mcp_task");
    assert!(notices[0].title.contains("cancelled"));
    let task_row = tasks
        .get("thread-a", "mcp-task-notification-test")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(task_row.notification_status, "pending");
}

#[tokio::test]
async fn already_terminal_insert_creates_the_inbox_notice_transactionally() {
    let engine = SurrealEngine::open_isolated().await.unwrap();
    let tasks = SurrealMcpTaskRepository::new(engine.clone(), "owner-a");
    let notifications =
        SurrealNotificationRepository::new(SurrealCoreStore::new(engine), "owner-a");
    let mut terminal = task();
    terminal.status = "completed".into();
    terminal.result_json = Some("{\"ok\":true}".into());
    terminal.completed_at = Some(timestamp(chrono::Utc::now()));
    terminal.notification_status = "pending".into();
    terminal.notification_next_at = terminal.completed_at.clone();

    tasks.insert(&terminal).await.unwrap();
    let persisted = tasks
        .get("thread-a", "mcp-task-notification-test")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(persisted.notification_status, "pending");
    assert_eq!(
        notifications
            .list_notifications(None, 10)
            .await
            .unwrap()
            .len(),
        1
    );
    let now = chrono::Utc::now();
    let claims = tasks
        .claim_notification_work(
            &timestamp(now),
            "capacity-worker-a",
            &timestamp(now + chrono::Duration::seconds(30)),
            1,
        )
        .await
        .unwrap();
    assert_eq!(claims.len(), 1);
    assert!(tasks
        .defer_notification_capacity(
            "mcp-task-notification-test",
            "capacity-worker-a",
            &timestamp(now + chrono::Duration::seconds(10)),
            "gateway_run_capacity_exhausted",
            &timestamp(now),
        )
        .await
        .unwrap());
    let deferred = tasks
        .get("thread-a", "mcp-task-notification-test")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(deferred.notification_attempt_count, 0);
    assert_eq!(deferred.notification_capacity_wait_count, 1);
    assert_eq!(deferred.notification_status, "pending");
}
