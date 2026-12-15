use chrono::{Duration, Utc};
use phoenix_storage_surrealdb::{
    ProactiveCandidateDecision, ProactiveCandidateInput, ProactiveCandidateRepository,
};
use phoenix_storage_surrealdb::{SurrealEngine, SurrealProactiveCandidateRepository};

fn candidate_input(owner_id: &str) -> ProactiveCandidateInput {
    ProactiveCandidateInput {
        owner_id: owner_id.into(),
        dedup_key: "test:follow-up".into(),
        source: "test".into(),
        source_event_id: Some("event-1".into()),
        title: "Review the pending follow-up".into(),
        summary: "A durable candidate used to verify the proactive SurrealDB schema.".into(),
        evidence: serde_json::json!([{"kind":"test","reference":"event-1"}]),
        confidence: 0.9,
        urgency: 0.7,
        impact: 0.6,
        risk: 0.1,
        goal_id: None,
        expires_at: Some((Utc::now() + Duration::hours(24)).to_rfc3339()),
    }
}

#[tokio::test]
async fn proactive_candidate_schema_persists_owner_scoped_records_and_events() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("schema applies");
    let repository = SurrealProactiveCandidateRepository::new(engine);
    assert_eq!(
        repository
            .process_pending_signals(10)
            .await
            .expect("empty proactive worker pass succeeds"),
        0
    );
    let created = repository
        .upsert(&candidate_input("owner-a"))
        .await
        .expect("candidate persists")
        .candidate
        .expect("candidate was created");

    assert_eq!(created.owner_id, "owner-a");
    assert_eq!(
        repository
            .get("owner-b", &created.id)
            .await
            .expect("owner-scoped read succeeds"),
        None
    );
    assert_eq!(
        repository
            .events("owner-a", &created.id, 20)
            .await
            .expect("candidate event schema persists audit history")
            .len(),
        1
    );
    repository
        .decide(
            "owner-a",
            &created.id,
            ProactiveCandidateDecision::Dismiss,
            Some("not relevant"),
            None,
        )
        .await
        .expect("candidate decision persists");
    assert_eq!(
        repository
            .events("owner-a", &created.id, 20)
            .await
            .expect("decision event is retained")
            .len(),
        2
    );
}
