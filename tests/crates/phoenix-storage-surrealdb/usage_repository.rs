use phoenix_core::{RunId, RunState, ThreadId};
use phoenix_storage_surrealdb::{
    ConversationRepository, RunRepository, UsageRecord, UsageRepository,
};
use phoenix_storage_surrealdb::{
    SurrealConversationRepository, SurrealCoreStore, SurrealEngine, SurrealRunRepository,
    SurrealUsageRepository,
};

fn observation(id: &str, run_id: Option<&str>, input: i64, output: i64, ok: bool) -> UsageRecord {
    UsageRecord {
        id: id.into(),
        ts: chrono::Utc::now().to_rfc3339(),
        provider: "mock".into(),
        model: "mock-model".into(),
        run_id: run_id.map(str::to_string),
        input_tokens: input,
        output_tokens: output,
        cached: Some(10),
        reasoning: None,
        cost_micros: Some(12_500),
        cost_unknown: false,
        latency_ms: 42,
        ok,
        error_kind: (!ok).then(|| "unavailable".into()),
    }
}

#[tokio::test]
async fn usage_repository_folds_observations_into_surreal_runs_and_totals() {
    let engine = SurrealEngine::open_isolated().await.unwrap();
    let core = SurrealCoreStore::new(engine);
    let conversations = SurrealConversationRepository::new(core.clone(), "usage-owner");
    let runs = SurrealRunRepository::new(core.clone(), "usage-owner");
    let usage_repo = SurrealUsageRepository::new(core, "usage-owner");

    let thread_id = ThreadId::new();
    conversations
        .create_thread(thread_id, Some("usage"), None)
        .await
        .unwrap();
    let parent = RunId::new();
    runs.create_run_with_parent(parent, thread_id, "parent", None)
        .await
        .unwrap();
    runs.transition_state(parent, RunState::Ready, None)
        .await
        .unwrap();
    runs.transition_state(parent, RunState::Running, None)
        .await
        .unwrap();
    let child = RunId::new();
    runs.create_run_with_parent(child, thread_id, "child", Some(parent))
        .await
        .unwrap();
    runs.transition_state(child, RunState::Ready, None)
        .await
        .unwrap();
    runs.transition_state(child, RunState::Running, None)
        .await
        .unwrap();

    usage_repo
        .apply_provider_usage(
            &observation("usage-1", Some(&child.to_string()), 1_000, 250, true),
            1,
        )
        .await
        .unwrap();
    usage_repo
        .apply_provider_usage(
            &observation("usage-2", Some(&child.to_string()), 0, 0, false),
            1,
        )
        .await
        .unwrap();

    let child_run = runs.get_run(child).await.unwrap().unwrap();
    assert_eq!(child_run.tokens_in, 1_000);
    assert_eq!(child_run.tokens_out, 250);
    assert_eq!(child_run.cost_micros, 25_000);
    assert_eq!(child_run.steps, 2);
    // A child's provider usage is visible in its ancestor's budget projection.
    let parent_run = runs.get_run(parent).await.unwrap().unwrap();
    assert_eq!(parent_run.tokens_in, 1_000);
    assert_eq!(parent_run.steps, 2);

    let records = usage_repo
        .list_usage_records(Some(child.to_string()), 10)
        .await
        .unwrap();
    assert_eq!(records.len(), 2);
    assert!(records
        .iter()
        .any(|record| record.id == "usage-2" && !record.ok));
    assert!(records.iter().all(|record| record.cached == Some(10)));

    let totals = usage_repo
        .usage_totals(Some(child.to_string()))
        .await
        .unwrap();
    assert_eq!(totals.requests, 2);
    assert_eq!(totals.failures, 1);
    assert_eq!(totals.input_tokens, 1_000);
    assert_eq!(totals.output_tokens, 250);
    assert_eq!(totals.cached_input_tokens, 20);
    assert_eq!(totals.cost_micros, 25_000);

    let other = usage_repo.scoped_to("other-usage-owner");
    assert_eq!(
        other.usage_totals(None).await.unwrap(),
        phoenix_storage_surrealdb::UsageTotals::default()
    );
    assert!(other
        .list_usage_records(Some(child.to_string()), 10)
        .await
        .unwrap()
        .is_empty());
    assert!(other
        .apply_provider_usage(
            &observation("usage-3", Some(&child.to_string()), 1, 1, true),
            1
        )
        .await
        .is_err());
}
