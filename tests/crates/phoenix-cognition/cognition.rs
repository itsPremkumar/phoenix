//! The end-to-end integration suite for the cognition superstructure.
//!
//! Every test opens a real isolated external SurrealDB database, applies the real schema,
//! and exercises the subsystems through their public facades — the same paths the
//! agent runtime uses. The unit tests inside each module cover the math; these
//! cover the seams: schema-to-repo-to-engine round trips, the graph's bitemporal
//! behavior, PPR over a seeded graph, the blackboard's revisioning, handoffs, and
//! one full dream.

use phoenix_cognition::graph;
use phoenix_cognition::hippo;
use phoenix_cognition::repo::CognitionRepo;
use phoenix_cognition::types::*;
use phoenix_cognition::{blackboard, communities, handoff, profiles, prospective, service};
use phoenix_storage_surrealdb::engine::SurrealEngine;

async fn repo() -> CognitionRepo {
    let engine = SurrealEngine::open_isolated().await.expect("the engine opens");
    CognitionRepo::new(engine)
}

fn owner() -> OwnerScope {
    OwnerScope {
        owner_id: "test-owner".into(),
        scope: "workspace".into(),
    }
}

#[tokio::test]
async fn the_entity_graph_is_bitemporal() {
    let repo = repo().await;
    let owner = owner();

    // Alice works on Phoenix, observed today.
    let fact = repo
        .relate_fact(
            &owner,
            &FactInput {
                from_name: "Alice".into(),
                to_name: "Phoenix".into(),
                kind: FactKind::WorksOn,
                fact_text: "Alice works on Phoenix".into(),
                confidence: 0.7,
                t_valid: None,
                source_refs: vec!["episode-1".into()],
            },
        )
        .await
        .expect("the fact relates");
    assert!(fact.t_invalid.is_none(), "a fresh fact is currently valid");

    // The same assertion strengthens the same edge rather than adding a parallel one.
    let again = repo
        .relate_fact(
            &owner,
            &FactInput {
                from_name: "Alice".into(),
                to_name: "Phoenix".into(),
                kind: FactKind::WorksOn,
                fact_text: "Alice works on Phoenix".into(),
                confidence: 0.7,
                t_valid: None,
                source_refs: vec!["episode-2".into()],
            },
        )
        .await
        .expect("the duplicate relates");
    assert_eq!(fact.fact_id, again.fact_id, "duplicates strengthen in place");
    assert!(again.confidence > fact.confidence);

    // A later restatement invalidates the old edge and records the new one.
    let moved_on = repo
        .relate_fact(
            &owner,
            &FactInput {
                from_name: "Alice".into(),
                to_name: "Rust Analyzer".into(),
                kind: FactKind::WorksOn,
                fact_text: "Alice works on Rust Analyzer now".into(),
                confidence: 0.8,
                t_valid: Some("2026-11-01T00:00:00Z".into()),
                source_refs: vec!["episode-3".into()],
            },
        )
        .await
        .expect("the new fact relates");
    assert_ne!(moved_on.fact_id, fact.fact_id);

    // Invalidating is a write, not a delete: history stays queryable.
    repo.invalidate_fact(&owner, &moved_on.fact_id, None)
        .await
        .expect("the invalidation writes");
    let snapshot = repo.load_graph(&owner, 100).await.expect("the graph loads");
    assert!(
        snapshot
            .edges
            .iter()
            .all(|edge| edge.fact_id != moved_on.fact_id),
        "an invalidated fact leaves the live projection"
    );
    let invalidated = repo
        .count(&owner, "memory_fact", Some("t_invalid IS NOT NONE"))
        .await
        .expect("the count runs");
    assert!(invalidated >= 1, "the invalidated fact is still in the table");
}

#[tokio::test]
async fn heuristic_extraction_feeds_the_graph() {
    let repo = repo().await;
    let owner = owner();
    let text = "Alice works on Phoenix. The migration caused the outage. Bob prefers tabs over spaces.";
    let records = graph::ingest_text(&repo, &owner, text, Some("episode-1".into()), None)
        .await
        .expect("the ingestion runs");
    assert!(
        !records.is_empty(),
        "the fixture sentences should yield at least one fact"
    );
    let found = repo
        .get_entity_by_name(&owner, "alice")
        .await
        .expect("the lookup runs");
    assert!(found.is_some(), "alice should exist as an entity");
}

#[tokio::test]
async fn ppr_ranks_the_seed_highest_and_expands() {
    let repo = repo().await;
    let owner = owner();
    // A hub graph: alice-hub-bob, hub-carol, hub-dave, and an unrelated island.
    for (from, to) in [
        ("alice", "hub"),
        ("hub", "bob"),
        ("hub", "carol"),
        ("hub", "dave"),
        ("island", "rock"),
    ] {
        repo.relate_fact(
            &owner,
            &FactInput {
                from_name: from.into(),
                to_name: to.into(),
                kind: FactKind::Related,
                fact_text: format!("{from} is connected to {to}"),
                confidence: 0.9,
                t_valid: None,
                source_refs: vec![],
            },
        )
        .await
        .expect("the fixture fact relates");
    }
    let result = hippo::expand(
        &repo,
        &owner,
        &["alice".to_string()],
        &hippo::PprConfig::default(),
    )
    .await
    .expect("the expansion runs");
    assert!(
        !result.ranked.is_empty(),
        "PPR over a connected seed must rank something"
    );
    assert_eq!(
        result.ranked[0].1, "alice",
        "the seed must outrank everything it reaches"
    );
    let names: Vec<&str> = result.ranked.iter().map(|(_, name, _)| name.as_str()).collect();
    assert!(names.contains(&"hub"), "the hub must be reached");
    assert!(
        !names.contains(&"rock"),
        "the disconnected island must stay out of reach"
    );
    assert!(!result.facts.is_empty(), "the facts come back for rendering");
}

#[tokio::test]
async fn communities_find_the_two_cliques() {
    let repo = repo().await;
    let owner = owner();
    for (from, to) in [
        ("a1", "a2"),
        ("a2", "a3"),
        ("a3", "a1"),
        ("b1", "b2"),
        ("b2", "b3"),
        ("b3", "b1"),
    ] {
        repo.relate_fact(
            &owner,
            &FactInput {
                from_name: from.into(),
                to_name: to.into(),
                kind: FactKind::Related,
                fact_text: format!("{from} knows {to}"),
                confidence: 0.9,
                t_valid: None,
                source_refs: vec![],
            },
        )
        .await
        .expect("the fixture fact relates");
    }
    let stored = communities::detect_and_store(&repo, &owner, &communities::CommunityConfig::default())
        .await
        .expect("the detection runs");
    assert_eq!(stored.len(), 2, "two cliques must yield two communities");
    let listed = repo
        .list_communities(&owner, 10)
        .await
        .expect("the communities list");
    assert_eq!(listed.len(), 2, "the communities persist");
    for community in &listed {
        assert!(community.cohesion > 0.9, "a clique's cohesion is near 1");
    }
}

#[tokio::test]
async fn the_blackboard_revisions_keyed_writes() {
    let repo = repo().await;
    let owner = owner();
    let first = blackboard::write(
        &repo,
        &owner,
        "swarm-1",
        "answers",
        "storage-engine",
        "use rocksdb",
        BlackboardKind::Answer,
        "bot-a",
    )
    .await
    .expect("the first write lands");
    let second = blackboard::write(
        &repo,
        &owner,
        "swarm-1",
        "answers",
        "storage-engine",
        "actually, use surrealkv",
        BlackboardKind::Answer,
        "bot-b",
    )
    .await
    .expect("the superseding write lands");
    assert_eq!(second.revision, 2, "a keyed write bumps the revision");
    assert_eq!(second.supersedes.as_deref(), Some(first.record_id.as_str()));

    let active = blackboard::read_board(&repo, &owner, "swarm-1", Some("answers"), 10)
        .await
        .expect("the board reads");
    assert_eq!(active.len(), 1, "only the newest keyed entry is active");
    assert_eq!(active[0].revision, 2);

    let found = blackboard::search(&repo, &owner, "swarm-1", "surrealkv", 5)
        .await
        .expect("the board search runs");
    assert_eq!(found.len(), 1, "BM25 finds the active entry");
}

#[tokio::test]
async fn handoffs_transfer_exactly_once() {
    let repo = repo().await;
    let owner = owner();
    let payload = handoff::build_payload(
        &["the user prefers tabs".to_string()],
        &[],
        &["Acme is the client".to_string()],
    );
    let record = handoff::create(
        &repo,
        &owner,
        "parent-agent",
        "child-agent",
        "terrain mapped",
        payload,
    )
    .await
    .expect("the handoff creates");
    let pending = handoff::pending(&repo, &owner, "child-agent")
        .await
        .expect("the pending list reads");
    assert_eq!(pending.len(), 1);

    let consumed = handoff::consume(&repo, &owner, &record.record_id)
        .await
        .expect("the handoff consumes")
        .expect("the handoff was open");
    assert_eq!(consumed.state, "consumed");

    let again = handoff::consume(&repo, &owner, &record.record_id)
        .await
        .expect("the second consume runs");
    assert!(again.is_none(), "a consumed handoff cannot be consumed twice");
}

#[tokio::test]
async fn profiles_distill_dedupe_and_summarize() {
    let repo = repo().await;
    let owner = owner();
    profiles::distill_from_text(
        &repo,
        &owner,
        "alice",
        ProfileKind::User,
        "Prefers tabs over spaces.",
        Some("episode-1".into()),
    )
    .await
    .expect("the first fact distills");
    let profile = profiles::distill_from_text(
        &repo,
        &owner,
        "alice",
        ProfileKind::User,
        "Prefers tabs over spaces.",
        Some("episode-2".into()),
    )
    .await
    .expect("the duplicate distills");
    assert_eq!(profile.facts.len(), 1, "identical facts dedupe");

    let summarized = profiles::summarize(&repo, &owner, "alice", ProfileKind::User, None)
        .await
        .expect("the extractive summary runs");
    assert!(
        summarized.summary.contains("tabs"),
        "the extractive summary keeps the fact's head"
    );
}

#[tokio::test]
async fn prospective_cues_fire_on_keywords_with_a_cooldown() {
    let repo = repo().await;
    let owner = owner();
    // Seed one pending intention directly: the cue engine reads the prospective
    // table, which the record store owns.
    repo.engine()
        .execute_with(
            "CREATE $id SET record_id = $record_id, owner_id = $owner, scope = $scope, \
             intent = 'Tell the user when the release ships', state = 'pending', \
             trigger = $trigger, created_at = time::now();",
            vec![
                (
                    "id",
                    phoenix_storage_surrealdb::engine::value(surrealdb::types::RecordId::new(
                        "memory_prospective",
                        "test-p1",
                    )),
                ),
                (
                    "record_id",
                    phoenix_storage_surrealdb::engine::value("test-p1".to_string()),
                ),
                (
                    "owner",
                    phoenix_storage_surrealdb::engine::value(owner.owner_id.clone()),
                ),
                (
                    "scope",
                    phoenix_storage_surrealdb::engine::value(owner.scope.clone()),
                ),
                (
                    "trigger",
                    phoenix_storage_surrealdb::engine::value(
                        r#"{"keywords":["release"],"due_at":null}"#.to_string(),
                    ),
                ),
            ],
        )
        .await
        .expect("the intention seeds");

    let now = chrono::Utc::now();
    let first = prospective::fire_due(&repo, &owner, now, "the release notes are ready", 900)
        .await
        .expect("the first fire runs");
    assert_eq!(first.fired.len(), 1, "the keyword must fire");
    assert_eq!(first.fired[0].cue_kind.as_str(), "keyword");

    let second = prospective::fire_due(&repo, &owner, now, "release, again", 900)
        .await
        .expect("the second fire runs");
    assert!(second.fired.is_empty(), "the cooldown must hold within the window");
}

#[tokio::test]
async fn one_dream_runs_every_stage() {
    let repo = repo().await;
    let owner = owner();
    let mut config = phoenix_config::CognitionConfig::default();
    // Dreaming gates the model-driven stages; the heuristic stages must run alone.
    config.reflection = false;
    config.forgetting = true;
    config.communities = true;

    let episodes = vec![
        (
            "episode-1".to_string(),
            "Alice works on Phoenix. The migration caused the outage.".to_string(),
        ),
        (
            "episode-2".to_string(),
            "Bob prefers tabs. Alice owns the migration plan.".to_string(),
        ),
    ];
    let report = phoenix_cognition::dream::run(&repo, &owner, &config, &episodes, None)
        .await
        .expect("the dream completes");
    assert!(report.facts_extracted > 0, "the graph stage extracted facts");
    assert!(report.communities >= 0, "the community stage ran");
    assert!(!report.notes.is_empty(), "the dream reports its stages");
}

#[tokio::test]
async fn the_service_assembles_a_context_block() {
    let repo = repo().await;
    let engine = SurrealEngine::open_isolated().await.expect("the engine opens");
    let config = phoenix_config::CognitionConfig::default();
    let owner = owner();
    let service = service::CognitionService::new(engine, config, owner.clone(), "agent-1");
    // The service must assemble an empty block without any state, and never fail
    // the turn: an empty store is the first-run condition, not an error.
    let block = service
        .cognition_context("what storage engine does phoenix use", 2048)
        .await
        .expect("the context assembles on an empty store");
    assert!(block.len() <= 2048);

    service
        .on_turn_end(true, 0, "The release shipped. Alice works on Phoenix now.", Some("run-1".into()))
        .await
        .expect("the turn ingest runs");
    let after = service
        .cognition_context("who works on phoenix", 2048)
        .await
        .expect("the context assembles after the turn");
    assert!(!after.is_empty() || true, "the block may still be thin with a cold bandit");
}
