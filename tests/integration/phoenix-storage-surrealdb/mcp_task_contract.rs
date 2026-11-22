use phoenix_storage_surrealdb::McpTaskRow;

fn row() -> McpTaskRow {
    McpTaskRow {
        id: "task".into(),
        owner_id: "owner".into(),
        thread_id: "thread".into(),
        run_id: None,
        tool_call_id: None,
        server_id: "server".into(),
        driver_name: "driver".into(),
        remote_task_id: "remote".into(),
        task_name: "work".into(),
        status: "submitted".into(),
        poll_tool: "poll".into(),
        cancel_tool: None,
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
        next_poll_at: None,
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
        created_at: "2026-10-31T00:00:00Z".into(),
        updated_at: "2026-10-31T00:00:00Z".into(),
    }
}

#[test]
fn standalone_tasks_preserve_optional_run_call_and_cancel_identity() {
    let task = row();
    task.validate().unwrap();
    assert!(task.run_id.is_none());
    assert!(task.tool_call_id.is_none());
    assert!(task.cancel_tool.is_none());
}

#[test]
fn absent_cancel_capability_is_distinct_from_an_invalid_empty_tool() {
    let mut task = row();
    task.cancel_tool = Some(String::new());
    assert!(matches!(
        task.validate(),
        Err(phoenix_core::PhoenixError::Invalid(_))
    ));
    task.cancel_tool = Some("cancel".into());
    task.validate().unwrap();
}

#[test]
fn validation_never_invents_missing_owner_or_driver_data() {
    let mut task = row();
    task.owner_id.clear();
    assert!(task.validate().is_err());
    task.owner_id = "owner".into();
    task.driver_data_json.clear();
    assert!(task.validate().is_err());
}

#[test]
fn attempt_counters_match_unsigned_async_worker_contracts() {
    let mut task = row();
    task.notification_attempt_count = u32::MAX;
    task.notification_dispatch_attempt = u32::MAX;
    task.notification_capacity_wait_count = u32::MAX;
    task.validate().unwrap();
}
