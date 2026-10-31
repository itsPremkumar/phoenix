// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cli\src\usage.rs
// original inline module name: tests

    use super::*;
    use phoenix_core::{RunId, ThreadId, Usage};
    use phoenix_storage::Store;

    #[tokio::test]
    async fn sink_persists_observations_and_folds_them_into_the_run() {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::new(&directory.path().join("usage.db")).unwrap();
        let thread = ThreadId::new();
        store.create_thread(thread, None, None).await.unwrap();
        let run = RunId::new();
        store.create_run(run, thread, "measure").await.unwrap();

        let sink = StoreUsageSink::new(store.clone());
        sink.record(ProviderUsage {
            provider: "openai".into(),
            model: "gpt-4o".into(),
            run_id: Some(run.to_string()),
            latency_ms: 42,
            ok: true,
            error_kind: None,
            usage: Usage {
                input_tokens: 1_000,
                output_tokens: 250,
                cached_input_tokens: Some(100),
                reasoning_tokens: None,
                reported_cost_usd: None,
                estimated_cost_usd: Some(0.0125),
            },
        })
        .await;
        // A failed call still records a step with no tokens or cost.
        sink.record(ProviderUsage {
            provider: "openai".into(),
            model: "gpt-4o".into(),
            run_id: Some(run.to_string()),
            latency_ms: 5,
            ok: false,
            error_kind: Some("unavailable".into()),
            usage: Usage::default(),
        })
        .await;

        let row = store.get_run(run).await.unwrap().unwrap();
        assert_eq!(row.tokens_in, 1_000);
        assert_eq!(row.tokens_out, 250);
        assert_eq!(row.cost_micros, 12_500);
        assert_eq!(row.steps, 2);

        let totals = store.usage_totals(Some(run.to_string())).await.unwrap();
        assert_eq!(totals.requests, 2);
        assert_eq!(totals.failures, 1);
        assert_eq!(totals.cost_micros, 12_500);

        let records = store
            .list_usage_records(Some(run.to_string()), 10)
            .await
            .unwrap();
        assert_eq!(records.len(), 2);
        assert!(records.iter().any(|record| record.cached == Some(100)));
