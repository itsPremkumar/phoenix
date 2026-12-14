use chrono::{Duration, Utc};
use phoenix_storage::{
    AutomationClaim, AutomationClaimRequest, AutomationRepository, AutomationRow,
    AutomationRunCompletion, AutomationRunRow,
};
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
        .expect("open the isolated external SurrealDB test store");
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
    let next = (Utc::now() + Duration::minutes(5)).to_rfc3339();
    let request = AutomationClaimRequest {
        job_id: "job-1",
        now: &claim_now,
        next_run_at: Some(&next),
        trigger: "scheduled",
        lease_seconds: 60,
        due_only: true,
    };
    let (first_claim, second_claim) = tokio::join!(
        repository.claim_automation_occurrence(request),
        repository.claim_automation_occurrence(request),
    );
    let first_claim = first_claim.expect("first worker claims the due occurrence");
    let second_claim = second_claim.expect("the concurrent worker observes the reservation");
    let reserved = [first_claim, second_claim]
        .into_iter()
        .flatten()
        .find_map(|claim| match claim {
            AutomationClaim::Reserved(reserved) => Some(reserved),
            AutomationClaim::Consumed { .. } | AutomationClaim::InFlight(_) => None,
        })
        .expect("exactly one worker reserves the occurrence");

    let receipt = repository
        .get_automation_receipt("job-1", &due)
        .await
        .expect("read the reservation receipt")
        .expect("the receipt exists");
    assert_eq!(receipt.id, reserved.receipt_id);
    assert_eq!(receipt.status, "started");

    let replay = repository
        .claim_automation_occurrence(AutomationClaimRequest {
            due_only: false,
            ..request
        })
        .await
        .expect("a replay is refused, not executed twice");
    assert!(
        matches!(replay, Some(AutomationClaim::InFlight(_)) | None),
        "the live reservation is never claimed twice: {replay:?}"
    );

    let manual = AutomationRunRow {
        id: "run-1".to_string(),
        job_id: "job-1".to_string(),
        status: "ok".to_string(),
        trigger: "manual".to_string(),
        started_at: Utc::now().to_rfc3339(),
        finished_at: None,
        duration_ms: None,
        output: None,
        error: None,
        silent: false,
    };
    repository
        .insert_automation_run(&manual)
        .await
        .expect("create run history");
    let mut manual = manual;
    manual.finished_at = Some(Utc::now().to_rfc3339());
    manual.duration_ms = Some(17);
    manual.output = Some("complete".to_string());
    assert!(repository
        .update_automation_run(&manual)
        .await
        .expect("update run outcome"));
    let runs = repository
        .list_automation_runs_recent(10)
        .await
        .expect("read recent runs");
    let recorded = runs
        .iter()
        .find(|run| run.id == "run-1")
        .expect("the manual run is recorded");
    assert_eq!(recorded.output.as_deref(), Some("complete"));
    assert_eq!(recorded.duration_ms, Some(17));

    let completion = AutomationRunCompletion {
        run_id: reserved.run.id.clone(),
        receipt_id: reserved.receipt_id.clone(),
        fence: reserved.run.started_at.clone(),
        status: "ok".to_string(),
        finished_at: Utc::now().to_rfc3339(),
        duration_ms: 5,
        output: Some("done".to_string()),
        error: None,
        silent: false,
    };
    assert!(repository
        .complete_automation_occurrence(&completion)
        .await
        .expect("complete the reserved occurrence"));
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
