use chrono::{Duration, Utc};
use phoenix_storage_surrealdb::{AutomationRepository, AutomationRow, AutomationRunRow};
use phoenix_storage_surrealdb::{SurrealAutomationRepository, SurrealEngine};

fn job(id: &str, next_run_at: Option<String>) -> AutomationRow {
    let now = Utc::now().to_rfc3339();
    AutomationRow {
        id: id.to_string(),
        name: "nightly".to_string(),
        schedule_json: r#"{"kind":"every","seconds":60}"#.to_string(),
        payload_json: r#"{"prompt":"summarize"}"#.to_string(),
        session_target: "isolated".to_string(),
        thread_id: None,
        enabled: true,
        keep_after_run: false,
        tools: "memory_search".to_string(),
        model: None,
        delivery: "none".to_string(),
        delivery_url: None,
        owner_id: Some("owner-1".to_string()),
        state_json: "{}".to_string(),
        pacing_json: None,
        spec_json: None,
        next_run_at,
        last_run_at: None,
        last_status: None,
        consecutive_errors: 0,
        created_at: now.clone(),
        updated_at: now,
    }
}

#[tokio::test]
async fn scheduler_records_claim_once_and_keep_idempotent_receipts() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("open local SurrealDB engine");
    let repository = SurrealAutomationRepository::new(engine, "owner-1");
    let due = (Utc::now() - Duration::seconds(5)).to_rfc3339();
    repository
        .insert_automation(&job("job-1", Some(due.clone())))
        .await
        .expect("insert automation");

    let listed = repository
        .list_automations(Some("owner-1"), false, 20)
        .await
        .expect("list jobs for owner");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, "job-1");

    let claim_now = Utc::now().to_rfc3339();
    let (first_claim, second_claim) = tokio::join!(
        repository.claim_due_automations(&claim_now, 32),
        repository.claim_due_automations(&claim_now, 32),
    );
    let first_claim = first_claim.expect("first worker claims due jobs");
    let second_claim = second_claim.expect("concurrent worker retries after a write conflict");
    assert_eq!(first_claim.len() + second_claim.len(), 1);
    let claimed = if first_claim.is_empty() {
        second_claim
    } else {
        first_claim
    };
    assert_eq!(claimed.len(), 1);
    assert_eq!(claimed[0].id, "job-1");
    assert_eq!(
        claimed[0]
            .next_run_at
            .as_deref()
            .and_then(|time| chrono::DateTime::parse_from_rfc3339(time).ok()),
        chrono::DateTime::parse_from_rfc3339(&due).ok()
    );
    assert!(repository
        .get_automation("job-1")
        .await
        .expect("read the claimed job")
        .expect("job remains stored")
        .next_run_at
        .is_none());
    assert!(repository
        .claim_due_automations(&Utc::now().to_rfc3339(), 32)
        .await
        .expect("the same due job cannot be claimed twice")
        .is_empty());

    let first = repository
        .take_automation_receipt("job-1", &due)
        .await
        .expect("take receipt");
    let second = repository
        .take_automation_receipt("job-1", &due)
        .await
        .expect("take the existing receipt idempotently");
    assert_eq!(first.id, second.id);
    assert_eq!(second.status, "started");

    repository
        .insert_automation_run(&AutomationRunRow {
            id: "run-1".to_string(),
            job_id: "job-1".to_string(),
            status: "ok".to_string(),
            trigger: "scheduled".to_string(),
            started_at: Utc::now().to_rfc3339(),
            finished_at: None,
            duration_ms: None,
            output: None,
            error: None,
            silent: false,
        })
        .await
        .expect("create run history");
    let mut run = repository
        .list_automation_runs("job-1", 10)
        .await
        .expect("read run history")
        .pop()
        .expect("run is present");
    run.finished_at = Some(Utc::now().to_rfc3339());
    run.duration_ms = Some(17);
    run.output = Some("complete".to_string());
    assert!(repository
        .update_automation_run(&run)
        .await
        .expect("update run outcome"));
    let runs = repository
        .list_automation_runs_recent(10)
        .await
        .expect("read recent runs");
    assert_eq!(runs[0].output.as_deref(), Some("complete"));
    assert_eq!(runs[0].duration_ms, Some(17));

    assert!(repository
        .complete_automation_receipt(&first.id)
        .await
        .expect("complete receipt"));
    let completed = repository
        .get_automation_receipt("job-1", &due)
        .await
        .expect("read completed receipt")
        .expect("receipt exists");
    assert_eq!(completed.status, "completed");

    assert!(repository
        .delete_automation("job-1")
        .await
        .expect("delete job"));
    assert!(repository
        .list_automation_runs_recent(10)
        .await
        .expect("run history cascades with the job")
        .is_empty());
    assert!(repository
        .get_automation_receipt("job-1", &due)
        .await
        .expect("receipt cascades with the job")
        .is_none());
}
