use phoenix_core::RunId;
use phoenix_storage_surrealdb::{BenchmarkResultRow, CredentialRequestRow, OperationsRepository};
use phoenix_storage_surrealdb::{SurrealEngine, SurrealOperationsRepository};

#[tokio::test]
async fn operator_records_and_rsi_calibration_use_the_surreal_repository() {
    let engine = SurrealEngine::open_isolated().await.unwrap();
    let repository = SurrealOperationsRepository::new(engine);

    let benchmark = BenchmarkResultRow {
        id: "benchmark-1".into(),
        suite: "retrieval".into(),
        score: 0.75,
        cases: r#"[{"passed":true}]"#.into(),
        passed: 1,
        failed: 0,
        created_at: "2026-10-24T00:00:00Z".into(),
    };
    repository
        .insert_benchmark_result(&benchmark)
        .await
        .unwrap();
    assert_eq!(
        repository
            .list_benchmark_results(Some("retrieval"), 10)
            .await
            .unwrap(),
        vec![benchmark]
    );
    assert!(repository
        .list_benchmark_results(Some("other"), 10)
        .await
        .unwrap()
        .is_empty());

    let request = CredentialRequestRow {
        id: "credential-request-1".into(),
        provider: "local-model".into(),
        name: "api_key".into(),
        reason: Some("configure provider".into()),
        state: "pending".into(),
        created_at: "2026-10-24T00:00:00Z".into(),
        resolved_at: None,
    };
    repository
        .insert_credential_request(&request)
        .await
        .unwrap();
    assert!(repository
        .resolve_credential_request(&request.id, "supplied")
        .await
        .unwrap());
    assert!(!repository
        .resolve_credential_request(&request.id, "cleared")
        .await
        .unwrap());
    let requests = repository.list_credential_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].state, "supplied");
    assert!(requests[0].resolved_at.is_some());

    let prediction = repository
        .record_rsi_prediction(0.8, Some(RunId::new()))
        .await
        .unwrap();
    assert!(repository
        .resolve_rsi_prediction(&prediction.id, true)
        .await
        .unwrap());
    assert!(!repository
        .resolve_rsi_prediction(&prediction.id, false)
        .await
        .unwrap());
    let predictions = repository.list_rsi_predictions(10).await.unwrap();
    assert_eq!(predictions.len(), 1);
    assert_eq!(predictions[0].outcome, Some(true));
}
