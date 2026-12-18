use phoenix_core::{GoalId, RunId, ThreadId};
use phoenix_storage_surrealdb::effects::EffectVerdict;
use phoenix_storage_surrealdb::{GoalRow, SurrealRepositories};

async fn goal(repositories: &SurrealRepositories) -> GoalId {
    let id = GoalId::new();
    repositories
        .tasks
        .insert_goal(&GoalRow {
            id: id.to_string(),
            title: "parity goal".into(),
            description: None,
            state: "draft".into(),
            plan: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            updated_at: None,
            completed_at: None,
            budget: None,
            result: None,
        })
        .await
        .unwrap();
    id
}

async fn run(repositories: &SurrealRepositories) -> (ThreadId, RunId) {
    let thread = ThreadId::new();
    repositories
        .conversations
        .create_thread(thread, Some("execution parity"), None)
        .await
        .unwrap();
    let run = RunId::new();
    repositories
        .runs
        .create_run_with_parent(run, thread, "test", None)
        .await
        .unwrap();
    (thread, run)
}

#[tokio::test]
async fn autopilot_preserves_stages_briefs_counters_and_owner_fences() {
    let repositories = SurrealRepositories::open_isolated("alice").await.unwrap();
    let goal = goal(&repositories).await.to_string();
    let row = repositories
        .autopilot
        .enroll(&goal, "autonomous")
        .await
        .unwrap();
    assert_eq!(row.stage, "enrolled");
    assert!(repositories
        .autopilot
        .enroll(&goal, "autonomous")
        .await
        .is_err());
    let brief = "A literal '; REMOVE TABLE goal; and UTF-8 evidence: café";
    repositories
        .autopilot
        .set_stage(&goal, "recon", Some("starting"), None)
        .await
        .unwrap();
    repositories
        .autopilot
        .set_brief(&goal, Some(brief))
        .await
        .unwrap();
    assert_eq!(
        repositories
            .autopilot
            .bump(&goal, true, false)
            .await
            .unwrap(),
        (1, 0)
    );
    assert_eq!(
        repositories
            .autopilot
            .bump(&goal, false, true)
            .await
            .unwrap(),
        (1, 1)
    );
    assert_eq!(
        repositories
            .autopilot
            .get(&goal)
            .await
            .unwrap()
            .unwrap()
            .recon_notes
            .as_deref(),
        Some(brief)
    );
    let bob = repositories.scoped_to("bob");
    assert!(bob.autopilot.get(&goal).await.unwrap().is_none());
    assert!(bob
        .autopilot
        .set_stage(&goal, "done", None, None)
        .await
        .is_err());
    assert!(repositories
        .autopilot
        .set_stage(&goal, "flying", None, None)
        .await
        .is_err());
    repositories
        .autopilot
        .set_stage(&goal, "done", None, None)
        .await
        .unwrap();
    assert!(repositories
        .autopilot
        .list(true, 10)
        .await
        .unwrap()
        .is_empty());
    assert_eq!(
        repositories.autopilot.list(false, 10).await.unwrap().len(),
        1
    );
    repositories.autopilot.unenroll(&goal).await.unwrap();
    assert!(repositories
        .tasks
        .get_goal(goal.parse().unwrap())
        .await
        .unwrap()
        .is_some());
}

#[tokio::test]
async fn batch_progress_is_atomic_ordered_and_duplicate_completion_is_idempotent() {
    let repositories = SurrealRepositories::open_isolated("alice").await.unwrap();
    let batch = repositories
        .batches
        .create(None, &["first".into(), "second".into()], None)
        .await
        .unwrap();
    let tasks = repositories.batches.tasks(&batch.id, 10).await.unwrap();
    assert_eq!(
        tasks
            .iter()
            .map(|task| task.prompt.as_str())
            .collect::<Vec<_>>(),
        ["first", "second"]
    );
    assert!(repositories
        .batches
        .start_task(&tasks[0].id, &batch.id)
        .await
        .unwrap());
    assert!(repositories
        .batches
        .finish_task(&tasks[0].id, &batch.id, "done", false, None)
        .await
        .unwrap());
    assert!(!repositories
        .batches
        .finish_task(&tasks[0].id, &batch.id, "duplicate", false, None)
        .await
        .unwrap());
    let mid = repositories.batches.get(&batch.id).await.unwrap().unwrap();
    assert_eq!(mid.completed, 1);
    assert_eq!(mid.state, "running");
    assert!(repositories
        .batches
        .finish_task(&tasks[1].id, &batch.id, "", true, Some("failure"))
        .await
        .unwrap());
    let end = repositories.batches.get(&batch.id).await.unwrap().unwrap();
    assert_eq!((end.completed, end.failed), (1, 1));
    assert_eq!(end.state, "completed");
    assert!(end.ended_at.is_some());
    assert!(repositories
        .scoped_to("bob")
        .batches
        .get(&batch.id)
        .await
        .unwrap()
        .is_none());
    assert!(repositories.batches.create(None, &[], None).await.is_err());
}

#[tokio::test]
async fn a_batch_cannot_complete_with_open_tasks_and_a_completed_batch_can_reopen() {
    let repositories = SurrealRepositories::open_isolated("alice").await.unwrap();
    let batch = repositories
        .batches
        .create(None, &["first".into()], None)
        .await
        .unwrap();
    let task = repositories
        .batches
        .tasks(&batch.id, 10)
        .await
        .unwrap()
        .remove(0);
    // Completing a batch while its task is still pending is refused, so the
    // task is never stranded behind a terminal state.
    let refused = repositories
        .batches
        .set_state(&batch.id, "completed", None)
        .await;
    assert!(
        matches!(refused, Err(phoenix_core::PhoenixError::Conflict(_))),
        "completing with an open task must be a typed conflict, got {refused:?}"
    );
    assert_eq!(
        repositories
            .batches
            .get(&batch.id)
            .await
            .unwrap()
            .unwrap()
            .state,
        "planning"
    );
    assert!(repositories
        .batches
        .start_task(&task.id, &batch.id)
        .await
        .unwrap());
    assert!(repositories
        .batches
        .finish_task(&task.id, &batch.id, "done", false, None)
        .await
        .unwrap());
    assert_eq!(
        repositories
            .batches
            .get(&batch.id)
            .await
            .unwrap()
            .unwrap()
            .state,
        "completed"
    );
    // A completed batch reopens to running; the terminal timestamp is cleared
    // so a later close records the new one.
    assert!(repositories
        .batches
        .set_state(&batch.id, "running", None)
        .await
        .unwrap());
    let reopened = repositories.batches.get(&batch.id).await.unwrap().unwrap();
    assert_eq!(reopened.state, "running");
    assert!(reopened.ended_at.is_none());
    assert!(repositories
        .batches
        .set_state(&batch.id, "completed", None)
        .await
        .unwrap());
}

#[tokio::test]
async fn cancelled_batches_cannot_be_resurrected_by_late_workers() {
    let repositories = SurrealRepositories::open_isolated("alice").await.unwrap();
    let batch = repositories
        .batches
        .create(None, &["work".into()], None)
        .await
        .unwrap();
    let task = repositories
        .batches
        .tasks(&batch.id, 10)
        .await
        .unwrap()
        .remove(0);
    assert!(repositories
        .batches
        .set_state(&batch.id, "cancelled", None)
        .await
        .unwrap());
    assert!(!repositories
        .batches
        .start_task(&task.id, &batch.id)
        .await
        .unwrap());
    assert!(!repositories
        .batches
        .finish_task(&task.id, &batch.id, "late result", false, None)
        .await
        .unwrap());
    assert!(!repositories
        .batches
        .set_state(&batch.id, "running", Some("late worker"))
        .await
        .unwrap());
    assert_eq!(
        repositories
            .batches
            .get(&batch.id)
            .await
            .unwrap()
            .unwrap()
            .state,
        "cancelled"
    );
}

#[tokio::test]
async fn effects_preserve_digest_only_accounting_unknown_recovery_and_one_verdict() {
    let repositories = SurrealRepositories::open_isolated("alice").await.unwrap();
    let (thread, run) = run(&repositories).await;
    let effect = repositories
        .effects
        .begin(
            Some(run),
            Some(thread),
            Some("call"),
            "write",
            "mutating",
            "secret-test-payload",
        )
        .await
        .unwrap();
    assert_eq!(effect.status, "pending");
    assert!(!effect.payload_digest.contains("secret-test-payload"));
    assert_eq!(repositories.effects.summary().await.unwrap().unaccounted, 1);
    let bob = repositories.scoped_to("bob");
    assert!(!bob.effects.account(&effect.id).await.unwrap());
    assert!(bob.effects.get(&effect.id).await.unwrap().is_none());
    assert!(bob
        .effects
        .begin(Some(run), Some(thread), None, "write", "mutating", "{}")
        .await
        .is_err());
    assert_eq!(repositories.effects.mark_run_unknown(run).await.unwrap(), 1);
    assert_eq!(
        repositories.effects.unaccounted(10).await.unwrap()[0].status,
        "unknown"
    );
    assert!(!repositories.effects.account(&effect.id).await.unwrap());
    assert_eq!(
        repositories
            .effects
            .reconcile(&effect.id, EffectVerdict::Failed, Some("checked"))
            .await
            .unwrap()
            .unwrap()
            .verdict
            .as_deref(),
        Some("failed")
    );
    assert!(repositories
        .effects
        .reconcile(&effect.id, EffectVerdict::Ok, None)
        .await
        .unwrap()
        .is_none());
    assert_eq!(repositories.effects.summary().await.unwrap().unaccounted, 0);
}

#[tokio::test]
async fn jobs_and_delivery_receipts_preserve_reference_identity_and_isolation() {
    let repositories = SurrealRepositories::open_isolated("alice").await.unwrap();
    let (thread, run) = run(&repositories).await;
    let job = repositories
        .jobs
        .create("background", Some(run), Some(thread), Some("detail"))
        .await
        .unwrap();
    assert!(repositories
        .jobs
        .set_state(&job.id, "running", None)
        .await
        .unwrap());
    assert!(repositories
        .jobs
        .set_state(&job.id, "completed", None)
        .await
        .unwrap());
    assert!(!repositories
        .jobs
        .set_state(&job.id, "running", None)
        .await
        .unwrap());
    let jobs = repositories.jobs.list(Some("completed"), 10).await.unwrap();
    assert_eq!(jobs.len(), 1);
    assert!(jobs[0].started_at.is_some() && jobs[0].ended_at.is_some());
    let first = repositories
        .jobs
        .record_delivery(
            run,
            "notification",
            Some("first target"),
            Some("first detail"),
        )
        .await
        .unwrap();
    // A second delivery under the same (owner, run, kind) identity must not
    // drop its target and detail and report the first one as existing.
    let second = repositories
        .jobs
        .record_delivery(
            run,
            "notification",
            Some("different target"),
            Some("second detail"),
        )
        .await;
    assert!(
        matches!(second, Err(phoenix_core::PhoenixError::Conflict(_))),
        "a differing delivery must be a typed conflict, got {second:?}"
    );
    // The exact same delivery is still idempotent.
    let replay = repositories
        .jobs
        .record_delivery(
            run,
            "notification",
            Some("first target"),
            Some("first detail"),
        )
        .await
        .unwrap();
    assert!(!first.1);
    assert!(replay.1);
    assert_eq!(replay.0.id, first.0.id);
    assert_eq!(replay.0.target.as_deref(), Some("first target"));
    assert_eq!(replay.0.detail.as_deref(), Some("first detail"));
    assert_eq!(repositories.jobs.deliveries(run).await.unwrap().len(), 1);
    let bob = repositories.scoped_to("bob");
    assert!(bob.jobs.list(None, 10).await.unwrap().is_empty());
    assert!(bob
        .jobs
        .record_delivery(run, "notification", None, None)
        .await
        .is_err());
}

#[tokio::test]
async fn facade_scope_rebinding_does_not_reuse_another_owners_bot_configuration() {
    let repositories = SurrealRepositories::open_isolated("alice").await.unwrap();
    let alice = repositories.store_for_owner("alice");
    let bob = alice.scoped_to("bob");
    let row = phoenix_storage_surrealdb::BotModelConfigRow {
        bot_name: "reviewer".into(),
        model: "alice-model".into(),
        provider: None,
        params: "{}".into(),
        updated_at: chrono::Utc::now().to_rfc3339(),
    };
    alice
        .repositories()
        .bot_config
        .set_model_config(&row)
        .await
        .unwrap();
    assert!(bob
        .repositories()
        .bot_config
        .get_model_config("reviewer")
        .await
        .unwrap()
        .is_none());
    bob.repositories()
        .bot_config
        .set_model_config(&phoenix_storage_surrealdb::BotModelConfigRow {
            model: "bob-model".into(),
            ..row
        })
        .await
        .unwrap();
    assert_eq!(
        alice
            .repositories()
            .bot_config
            .get_model_config("reviewer")
            .await
            .unwrap()
            .unwrap()
            .model,
        "alice-model"
    );
}

#[tokio::test]
async fn global_kill_switch_fences_unassigned_task_claims() {
    let repositories = SurrealRepositories::open_isolated("alice").await.unwrap();
    let goal_id = GoalId::new();
    repositories
        .tasks
        .insert_goal(&GoalRow {
            id: goal_id.to_string(),
            title: "claim gate".into(),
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
        .unwrap();
    let task_id = phoenix_core::TaskId::new();
    repositories
        .tasks
        .insert_task(&phoenix_storage_surrealdb::TaskRow {
            id: task_id.to_string(),
            goal_id: goal_id.to_string(),
            parent_id: None,
            title: "work".into(),
            description: None,
            role: None,
            state: "pending".into(),
            priority: 0,
            acceptance: None,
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
            ..Default::default()
        })
        .await
        .unwrap();
    repositories
        .bots
        .set_kill_switch(true, Some("operator freeze"), "operator")
        .await
        .unwrap();
    assert!(repositories
        .tasks
        .claim_next_task("worker", 1, 30)
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        repositories
            .tasks
            .get_task(task_id)
            .await
            .unwrap()
            .unwrap()
            .state,
        "pending"
    );
    repositories
        .bots
        .set_kill_switch(false, None, "operator")
        .await
        .unwrap();
    assert!(repositories
        .tasks
        .claim_next_task("worker", 1, 30)
        .await
        .unwrap()
        .is_some());
}
