//! Comprehensive Integration Test Suite for Phoenix Superagent Plugin.

use std::sync::Arc;
use phoenix_plugin_sdk::PhoenixTool;
use phoenix_storage_surrealdb::SurrealEngine;
use serde_json::json;

use phoenix_superagent::{
    domain::{
        model::{Attention, TicketDomain},
        policy::{AcceptMode, AdmissionStrength, Policy},
        stage::{compute_ticket_stage, ReportStatus, TicketStage},
    },
    engine::{
        coordinator::SuperagentCoordinator,
        dispatch::SlotManager,
        eval::EvalEngine,
        worktree::WorktreeManager,
    },
    outbox::{ChannelSender, OutboxDeliveryWorker, OutboxQueue},
    prompts::{DiffStatus, PromptAssembler, PromptDiffEngine, PromptRole},
    storage::SuperagentRepository,
    tools::{SuperagentRouteTool, SuperagentWorkerAttentionTool, SuperagentWorkerReportTool},
    SuperagentConfig, SuperagentPlugin,
};

#[test]
fn test_eight_tier_stage_priority_resolution() {
    // 1. Delivery failure wins over everything
    assert_eq!(
        compute_ticket_stage(true, true, Some(ReportStatus::Ready), true),
        TicketStage::DeliveryFailed
    );

    // 2. Attention wins over reports
    assert_eq!(
        compute_ticket_stage(false, true, Some(ReportStatus::Ready), true),
        TicketStage::AwaitingAnswer
    );

    // 3. Ready report gives AwaitingReview
    assert_eq!(
        compute_ticket_stage(false, false, Some(ReportStatus::Ready), true),
        TicketStage::AwaitingReview
    );

    // 4. Blocked gives Blocked
    assert_eq!(
        compute_ticket_stage(false, false, Some(ReportStatus::Blocked), true),
        TicketStage::Blocked
    );

    // 5. Failed gives Failed
    assert_eq!(
        compute_ticket_stage(false, false, Some(ReportStatus::Failed), true),
        TicketStage::Failed
    );

    // 6. Inactive assignment gives Queued
    assert_eq!(
        compute_ticket_stage(false, false, None, false),
        TicketStage::Queued
    );

    // 7. Waiting report gives Idle
    assert_eq!(
        compute_ticket_stage(false, false, Some(ReportStatus::Waiting), true),
        TicketStage::Idle
    );

    // 8. Default active execution gives Working
    assert_eq!(
        compute_ticket_stage(false, false, Some(ReportStatus::Working), true),
        TicketStage::Working
    );
}

#[test]
fn test_admission_policy_gate() {
    let mut policy = Policy::default();
    policy.allowed_members.insert("github".into(), ["alice".to_string()].into());
    policy.bot_whitelist.insert("github".into(), ["dependabot[bot]".to_string()].into());

    // Alice mentioning agent -> Explicit
    assert_eq!(
        policy.evaluate_gate("github", "alice", false, phoenix_superagent::domain::policy::AddressingMode::DirectMention),
        AdmissionStrength::Explicit
    );

    // Bob (unlisted) mentioning agent -> Inferred (under Observe mode)
    assert_eq!(
        policy.evaluate_gate("github", "bob", false, phoenix_superagent::domain::policy::AddressingMode::DirectMention),
        AdmissionStrength::Inferred
    );

    // Bob unaddressed -> NotAdmitted
    assert_eq!(
        policy.evaluate_gate("github", "bob", false, phoenix_superagent::domain::policy::AddressingMode::Unaddressed),
        AdmissionStrength::NotAdmitted
    );

    // Dependabot -> Inferred
    assert_eq!(
        policy.evaluate_gate("github", "dependabot[bot]", true, phoenix_superagent::domain::policy::AddressingMode::DirectMention),
        AdmissionStrength::Inferred
    );
}

#[tokio::test]
async fn test_slot_manager_concurrency_and_human_reserve() {
    // 2 worker slots, 1 reserved human slot
    let slots = SlotManager::new(2, 1);

    // Allocate 2 worker slots
    assert!(slots.try_acquire_slot("t1", false).await);
    assert!(slots.try_acquire_slot("t2", false).await);

    // 3rd worker slot rejected
    assert!(!slots.try_acquire_slot("t3", false).await);

    // Human wake can use the dedicated reserved slot!
    assert!(slots.try_acquire_slot("t3", true).await);

    // 2nd human wake rejected (reserved pool capacity = 1)
    assert!(!slots.try_acquire_slot("t4", true).await);

    // Release t1
    slots.release_slot("t1").await;

    // Now t4 can acquire standard worker slot
    assert!(slots.try_acquire_slot("t4", false).await);
}

#[tokio::test]
async fn test_surrealdb_repository_lifecycle() {
    let engine = Arc::new(SurrealEngine::open_in_memory().await.expect("in-memory surreal open failed"));
    let repo = SuperagentRepository::new(engine);

    // 1. Initialize schema
    repo.initialize_schema().await.expect("schema init failed");

    // 2. Thread creation and deduplication
    let thread = repo.get_or_create_thread("github", "issue:101", Some("Fix flaky test".into())).await.expect("thread create");
    assert_eq!(thread.external_id, "issue:101");

    // 3. Ticket creation
    let ticket = phoenix_superagent::domain::model::Ticket {
        id: "ticket-123".into(),
        short_slug: "fix-flaky".into(),
        title: "Fix Flaky Test".into(),
        domain_kind: TicketDomain::Coding,
        stage: TicketStage::Queued,
        mandate: phoenix_superagent::domain::policy::Mandate {
            policy_version: "1.0.0".into(),
            strength: AdmissionStrength::Explicit,
            authorized_scope: "issue:101".into(),
            matched_rule_ids: vec!["ci-fix".into()],
            requester_id: "alice".into(),
            source_id: "github".into(),
        },
        origin_trigger_id: "trig-1".into(),
        work_directory: "/tmp/work/fix-flaky".into(),
        channels: vec![thread.id.clone()],
        active_attention: None,
        latest_report: None,
        ended_at: None,
        end_reason: None,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };
    repo.create_ticket(&ticket).await.expect("create ticket failed");

    let loaded = repo.get_ticket("ticket-123").await.expect("get ticket").expect("ticket not found");
    assert_eq!(loaded.short_slug, "fix-flaky");
    assert_eq!(loaded.stage, TicketStage::Queued);

    // 4. Subscriptions
    repo.add_subscription("ticket-123", &thread.id, false).await.expect("subscribe failed");
    let subs = repo.get_subscribed_tickets_for_thread(&thread.id).await.expect("get subs");
    assert_eq!(subs, vec!["ticket-123".to_string()]);
}

#[tokio::test]
async fn test_end_to_end_coordinator_processing() {
    let engine = Arc::new(SurrealEngine::open_in_memory().await.expect("in-memory surreal"));
    let repo = SuperagentRepository::new(engine);
    repo.initialize_schema().await.expect("schema");

    let temp_work = tempfile::tempdir().expect("tempdir");
    let temp_repo = tempfile::tempdir().expect("tempdir");

    // Initialize git repo for worktree
    let _ = std::process::Command::new("git")
        .current_dir(temp_repo.path())
        .args(["init"])
        .output();

    let eval = Arc::new(EvalEngine::default());
    let coordinator = Arc::new(SuperagentCoordinator::new(
        repo.clone(),
        temp_work.path(),
        temp_repo.path(),
        eval,
    ));

    // Save active policy with Alice allowed
    let mut policy = Policy::default();
    policy.allowed_members.insert("github".into(), ["alice".to_string()].into());
    policy.accept_mode = AcceptMode::Auto;
    repo.save_policy(&policy).await.expect("save policy");

    // Process event from Alice (Explicit request)
    let ticket_id = coordinator.process_event(
        "github",
        "issue:500",
        "evt:1",
        "alice",
        "Alice Smith",
        false,
        true, // addresses agent
        json!({ "comment": "Please fix this bug" }),
        Some("Bug 500".into()),
    ).await.expect("process event");

    assert!(ticket_id.is_some(), "expected ticket to be created for explicit request");
    let tid = ticket_id.unwrap();

    // Verify ticket in storage
    let ticket = repo.get_ticket(&tid).await.expect("get ticket").expect("must exist");
    assert_eq!(ticket.stage, TicketStage::Working);

    // Test Worker Report Tool
    let report_tool = SuperagentWorkerReportTool::new(coordinator.clone());
    let report_args = json!({
        "ticket_id": tid,
        "assignment_id": "assign-1",
        "status": "ready",
        "summary": "Fix completed and tested",
        "pull_request_url": "https://github.com/org/repo/pull/42"
    });
    let out = report_tool.execute(&report_args).await;
    assert!(!out.is_error, "report tool should succeed: {}", out.content);

    // Stage should now be AwaitingReview
    let updated = repo.get_ticket(&tid).await.expect("get").expect("exists");
    assert_eq!(updated.stage, TicketStage::AwaitingReview);
}

#[tokio::test]
async fn test_outbox_exponential_backoff() {
    let engine = Arc::new(SurrealEngine::open_in_memory().await.expect("in-memory surreal"));
    let repo = SuperagentRepository::new(engine);
    repo.initialize_schema().await.expect("schema");

    let outbox = OutboxQueue::new(repo.clone());
    let item_id = outbox.enqueue(
        Some("ticket-1".into()),
        "github",
        "issue:42",
        json!({ "body": "Hello from agent" }),
    ).await.expect("enqueue");

    // Sender that always fails
    struct FailingSender;
    #[async_trait::async_trait]
    impl ChannelSender for FailingSender {
        async fn send_message(&self, _: &str, _: &str, _: &serde_json::Value) -> Result<serde_json::Value, String> {
            Err("network timeout 504".into())
        }
    }

    let worker = OutboxDeliveryWorker::new(repo.clone(), Arc::new(FailingSender));
    let processed = worker.process_due_entries(10).await;
    assert_eq!(processed, 1);

    // Check item updated with attempt = 1 and error
    let items = repo.fetch_due_outbox(10).await.expect("fetch");
    // Should be 0 now because next_attempt_at is moved to future!
    assert_eq!(items.len(), 0);
}

#[test]
fn test_prompt_assembler_and_diff_engine() {
    let assembler = PromptAssembler::new();
    let prompt = assembler.assemble(PromptRole::Router, &std::collections::HashMap::new(), None);
    assert!(prompt.contains("Attention Conservation"));

    // Diff engine
    let current = "Custom team instructions";
    let default = "Builtin team instructions";
    let base = "Old builtin instructions";

    let diff = PromptDiffEngine::compute_diff("team/comm", current, default, Some(base));
    assert_eq!(diff.status, DiffStatus::DefaultUpdated);
}
