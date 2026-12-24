use chrono::{Duration, Utc};
use phoenix_storage_surrealdb::{
    ProactiveCandidateDecision, ProactiveCandidateInput, ProactiveCandidateRepository,
};
use phoenix_storage_surrealdb::{SurrealEngine, SurrealProactiveCandidateRepository};

async fn test_repository() -> Result<(SurrealEngine, SurrealProactiveCandidateRepository), Box<dyn std::error::Error>> {
    let store = SurrealEngine::open_isolated().await?;
    let repository = SurrealProactiveCandidateRepository::new(store.clone());
    Ok((store, repository))
}

fn input(owner: &str, dedup_key: &str, project_id: Option<&str>) -> ProactiveCandidateInput {
    ProactiveCandidateInput {
        owner_id: owner.into(),
        project_id: project_id.map(str::to_owned),
        dedup_key: dedup_key.into(),
        source: "test".into(),
        source_event_id: Some(format!("event-{dedup_key}")),
        title: format!("Candidate {dedup_key}"),
        summary: "A durable candidate used to verify project scope and expiry.".into(),
        evidence: serde_json::json!([{"kind":"test"}]),
        confidence: 0.5,
        urgency: 0.5,
        impact: 0.5,
        risk: 0.5,
        goal_id: None,
        expires_at: Some((Utc::now() + Duration::hours(24)).to_rfc3339()),
    }
}

#[tokio::test]
async fn candidates_are_project_filtered_and_expire_by_signature() -> Result<(), Box<dyn std::error::Error>> {
    let (store, repo) = test_repository().await?;
    let owner = "owner-scope";
    repo.upsert(&input(owner, "sig-a", Some("proj-a")))
        .await
        ?;
    repo.upsert(&input(owner, "sig-b", Some("proj-b")))
        .await
        ?;
    repo.upsert(&input(owner, "sig-c", None)).await?;

    assert_eq!(repo.list(owner, None, None, 50).await?.len(), 3);
    let project_a = repo.list(owner, None, Some("proj-a"), 50).await?;
    let first_project_candidate = project_a
        .first()
        .ok_or_else(|| std::io::Error::other("project A candidate was not listed"))?;
    assert_eq!(project_a.len(), 1);
    assert_eq!(first_project_candidate.dedup_key, "sig-a");
    assert_eq!(first_project_candidate.project_id.as_deref(), Some("proj-a"));

    assert!(repo
        .expire_candidate(owner, "sig-a", "condition_resolved")
        .await
        ?);
    assert!(!repo
        .expire_candidate(owner, "sig-a", "condition_resolved")
        .await
        ?);
    let expired = repo
        .get(owner, &first_project_candidate.id)
        .await?
        .ok_or_else(|| std::io::Error::other("expired candidate was not found"))?;
    assert_eq!(expired.status, "expired");
    assert_eq!(expired.decision_reason.as_deref(), Some("condition_resolved"));

    // An accepted candidate is not silently expired.
    let accepted = repo
        .list(owner, None, Some("proj-b"), 50)
        .await
        ?
        .into_iter()
        .next()
        .ok_or_else(|| std::io::Error::other("project B candidate was not listed"))?;
    repo.decide(
        owner,
        &accepted.id,
        ProactiveCandidateDecision::Accept,
        None,
        None,
    )
    .await
    ?;
    assert!(!repo
        .expire_candidate(owner, "sig-b", "condition_resolved")
        .await?);

    // A snoozed candidate is still unactioned: it expires when its condition
    // resolves, and the expiry event records the status it came from.
    let snoozed = repo
        .list(owner, Some("proposed"), None, 50)
        .await
        ?
        .into_iter()
        .find(|candidate| candidate.dedup_key == "sig-c")
        .ok_or_else(|| std::io::Error::other("sig-c candidate was not listed"))?;
    let snoozed_until = (Utc::now() + Duration::hours(1)).to_rfc3339();
    repo.decide(
        owner,
        &snoozed.id,
        ProactiveCandidateDecision::Snooze,
        None,
        Some(&snoozed_until),
    )
    .await
    ?;
    assert!(repo
        .expire_candidate(owner, "sig-c", "condition_resolved")
        .await
        ?);
    let expired_snoozed = repo
        .get(owner, &snoozed.id)
        .await?
        .ok_or_else(|| std::io::Error::other("expired snoozed candidate was not found"))?;
    assert_eq!(expired_snoozed.status, "expired");
    assert_eq!(
        expired_snoozed.decision_reason.as_deref(),
        Some("condition_resolved")
    );
    let expiry_event = repo
        .events(owner, &snoozed.id, 20)
        .await
        ?
        .into_iter()
        .find(|event| event.event_type == "expired")
        .ok_or_else(|| std::io::Error::other("the expiry event was not audited"))?;
    assert_eq!(expiry_event.from_status.as_deref(), Some("snoozed"));
    assert_eq!(expiry_event.details["previous_status"], "snoozed");
    drop(store);
    Ok(())
}

#[tokio::test]
async fn undispatched_accepted_candidates_ignore_the_dispatched_backlog() -> Result<(), Box<dyn std::error::Error>> {
    let (store, repo) = test_repository().await?;
    let owner = "owner-dispatch-query";
    let mut busy_input = input(owner, "sig-busy", None);
    busy_input.confidence = 0.99;
    busy_input.urgency = 0.99;
    busy_input.impact = 0.99;
    busy_input.risk = 0.0;
    let mut waiting_input = input(owner, "sig-waiting", None);
    waiting_input.confidence = 0.1;
    waiting_input.urgency = 0.1;
    waiting_input.impact = 0.1;
    waiting_input.risk = 0.9;
    let busy = repo
        .upsert(&busy_input)
        .await
        ?
        .candidate
        .ok_or_else(|| std::io::Error::other("busy candidate was not created"))?;
    let waiting = repo
        .upsert(&waiting_input)
        .await
        ?
        .candidate
        .ok_or_else(|| std::io::Error::other("waiting candidate was not created"))?;
    repo.decide(
        owner,
        &busy.id,
        ProactiveCandidateDecision::Accept,
        None,
        None,
    )
    .await
    ?;
    repo.decide(
        owner,
        &waiting.id,
        ProactiveCandidateDecision::Accept,
        None,
        None,
    )
    .await
    ?;
    assert!(repo
        .record_dispatch(owner, &busy.id, "pcard_busy")
        .await
        ?
        .is_some());

    // A priority-ordered window of one only sees the already-dispatched row,
    // which is exactly the starvation the dedicated query must avoid.
    let window = repo
        .list(owner, Some("accepted"), None, 1)
        .await
        ?;
    assert_eq!(window.len(), 1);
    let first_window_candidate = window
        .first()
        .ok_or_else(|| std::io::Error::other("accepted window was empty"))?;
    assert_eq!(first_window_candidate.id, busy.id);

    let rows = repo.list_undispatched(owner, 1).await?;
    assert_eq!(rows.len(), 1);
    let first_undispatched = rows
        .first()
        .ok_or_else(|| std::io::Error::other("undispatched query returned no row"))?;
    assert_eq!(first_undispatched.id, waiting.id);
    assert!(first_undispatched.dispatched_card_id.is_none());
    drop(store);
    Ok(())
}

fn candidate_input(owner_id: &str) -> ProactiveCandidateInput {
    ProactiveCandidateInput {
        owner_id: owner_id.into(),
        project_id: None,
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
async fn proactive_candidate_schema_persists_owner_scoped_records_and_events() -> Result<(), Box<dyn std::error::Error>> {
    let engine = SurrealEngine::open_isolated().await?;
    let repository = SurrealProactiveCandidateRepository::new(engine);
    assert_eq!(
        repository
            .process_pending_signals(10)
            .await
            ?,
        0
    );
    let created = repository
        .upsert(&candidate_input("owner-a"))
        .await
        ?
        .candidate
        .ok_or_else(|| std::io::Error::other("candidate was not created"))?;

    assert_eq!(created.owner_id, "owner-a");
    assert_eq!(
        repository
            .get("owner-b", &created.id)
            .await
            ?,
        None
    );
    assert_eq!(
        repository
            .events("owner-a", &created.id, 20)
            .await
            ?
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
        ?;
    assert_eq!(
        repository
            .events("owner-a", &created.id, 20)
            .await
            ?
            .len(),
        2
    );
    Ok(())
}
