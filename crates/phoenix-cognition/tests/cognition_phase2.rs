//! The phase-2 integration suite: the skill library, the hierarchy, agent
//! models, causal chains, the calibration ledger, portability, the memory
//! tools, and the memory OS — each against the real in-memory engine.

use phoenix_cognition::graph;
use phoenix_cognition::repo::CognitionRepo;
use phoenix_cognition::types::*;
use phoenix_cognition::{hierarchy, portable, skills, tomind, tools};
use phoenix_storage_surrealdb::engine::SurrealEngine;

async fn repo() -> CognitionRepo {
    let engine = SurrealEngine::open_in_memory().await.expect("the engine opens");
    CognitionRepo::new(engine)
}

fn owner() -> OwnerScope {
    OwnerScope {
        owner_id: "test-owner".into(),
        scope: "workspace".into(),
    }
}

#[tokio::test]
async fn the_skill_library_lives_by_its_ledger() {
    let repo = repo().await;
    let owner = owner();
    let skill = skills::learn(
        &repo,
        &owner,
        "Restart the store",
        "How to restart the SurrealKV store without losing sessions",
        serde_json::json!([
            {"step": "drain writers"},
            {"step": "stop engine"},
            {"step": "start engine"},
            {"step": "verify marker"}
        ]),
        vec!["store down".to_string(), "restart".to_string()],
        Some("episode-1".to_string()),
    )
    .await
    .expect("the skill learns");
    assert_eq!(skill.status, SkillStatus::Candidate);

    // Two successes are not enough; the third promotes.
    for expected in [
        SkillStatus::Candidate,
        SkillStatus::Candidate,
        SkillStatus::Active,
    ] {
        let status = skills::record_outcome(&repo, &owner, &skill.record_id, true, 3, 2)
            .await
            .expect("the outcome records");
        assert_eq!(status, expected);
    }

    // A failure streak retires an active skill at retire_failures + 1.
    for expected in [SkillStatus::Active, SkillStatus::Active, SkillStatus::Retired] {
        let status = skills::record_outcome(&repo, &owner, &skill.record_id, false, 3, 2)
            .await
            .expect("the failure records");
        assert_eq!(status, expected);
    }

    let found = skills::lookup(&repo, &owner, "restart store", false, 5)
        .await
        .expect("the lookup runs");
    assert!(found.is_empty(), "retired skills are not offered");
}

#[tokio::test]
async fn the_hierarchy_rolls_up_and_renders_by_resolution() {
    let repo = repo().await;
    let owner = owner();
    let sources: Vec<(String, String)> = (1..=4)
        .map(|i| {
            (
                format!("episode-{i}"),
                format!("Episode {i} notes about the storage migration."),
            )
        })
        .collect();
    let node = hierarchy::rollup_window(&repo, &owner, &sources, None, None, None)
        .await
        .expect("the rollup runs");
    assert_eq!(node.level, 1);
    assert_eq!(node.source_ids.len(), 4);

    for sources in [
        vec![("episode-5".to_string(), "Episode five notes.".to_string())],
        vec![("episode-6".to_string(), "Episode six notes.".to_string())],
    ] {
        let _ = hierarchy::rollup_window(&repo, &owner, &sources, None, None, None)
            .await
            .expect("the rollups run");
    }
    let l1s = repo.list_hierarchy(&owner, 1, 10).await.expect("L1 lists");
    assert_eq!(l1s.len(), 3);
    let distilled = hierarchy::distill(&repo, &owner, None)
        .await
        .expect("the distillation runs");
    assert!(distilled.is_some(), "three L1 nodes are enough for an L3");
    let text = hierarchy::render(&l1s, 4096);
    assert!(text.contains("[L1]"), "nodes render with their level");
}

#[tokio::test]
async fn agent_models_track_trust_through_the_ledger() {
    let repo = repo().await;
    let owner = owner();
    use tomind::Interaction;
    // Three successes and one failure: trust rises above its 0.5 start.
    for ok in [true, true, true, false] {
        tomind::record(
            &repo,
            &owner,
            "bot-db",
            "bot-main",
            &Interaction {
                ok,
                skill_tag: Some("SurrealDB"),
                note: Some("routine"),
            },
        )
        .await
        .expect("the interaction records");
    }
    let model = tomind::model_of(&repo, &owner, "bot-db", "bot-main")
        .await
        .expect("the model reads");
    assert!(model.trust > 0.5, "three wins and one loss beat the start");
    assert_eq!(model.collaboration_count, 4);
    assert!(model.skill_tags.contains(&"surrealdb".to_string()));
    let ledger = model.reliability_events.as_array().expect("a ledger");
    assert_eq!(ledger.len(), 4, "every interaction lands in the ledger");
    let table = tomind::routing_table(&repo, &owner, "bot-main", 10)
        .await
        .expect("the routing table reads");
    assert_eq!(table.len(), 1);
}

#[tokio::test]
async fn causal_chains_walk_the_graph() {
    let repo = repo().await;
    let owner = owner();
    for (from, to) in [
        ("Deployment", "Outage"),
        ("Outage", "Rollback"),
        ("Unrelated", "Island"),
    ] {
        repo.relate_fact(
            &owner,
            &FactInput {
                from_name: from.into(),
                to_name: to.into(),
                kind: FactKind::Causes,
                fact_text: format!("{from} causes {to}"),
                confidence: 0.9,
                t_valid: None,
                source_refs: vec![],
            },
        )
        .await
        .expect("the causal fact relates");
    }
    let deployment = repo
        .get_entity_by_name(&owner, "deployment")
        .await
        .expect("the lookup runs")
        .expect("deployment exists");
    let chains = phoenix_cognition::causality::chains_forward(&repo, &owner, &deployment.record_id, 8)
        .await
        .expect("the walk runs");
    assert!(
        !chains.is_empty(),
        "the chain Deployment -> Outage -> Rollback exists"
    );
    assert!(
        chains.iter().any(|chain| chain.render().contains("Rollback")),
        "the walk reaches the second hop"
    );
    assert!(
        chains.iter().all(|chain| !chain.render().contains("Island")),
        "the walk never crosses into the disconnected island"
    );
    let rendered = phoenix_cognition::causality::render(&chains, 8);
    assert!(rendered.contains("--causes-->"));
}

#[tokio::test]
async fn the_calibration_ledger_settles_predictions() {
    let repo = repo().await;
    let owner = owner();
    let first = repo
        .record_calibration(&owner, "recall", Some("the store uses SurrealKV".into()), 0.9)
        .await
        .expect("the prediction records");
    let second = repo
        .record_calibration(&owner, "recall", Some("the user prefers vim".into()), 0.2)
        .await
        .expect("the prediction records");
    repo.resolve_calibration(&owner, &first.record_id, true)
        .await
        .expect("the confident prediction was right");
    repo.resolve_calibration(&owner, &second.record_id, false)
        .await
        .expect("the timid prediction was also right");
    let (count, mean_brier) = repo
        .calibration_stats(&owner, "recall")
        .await
        .expect("the stats aggregate");
    assert_eq!(count, 2);
    // 0.9 was right (Brier 0.01); 0.2 was wrong (Brier 0.64) — mean 0.325.
    assert!((mean_brier - 0.325).abs() < 1e-9, "got {mean_brier}");
}

#[tokio::test]
async fn memory_bundles_export_and_import() {
    let repo = repo().await;
    let owner = owner();
    repo.relate_fact(
        &owner,
        &FactInput {
            from_name: "Alice".into(),
            to_name: "Phoenix".into(),
            kind: FactKind::WorksOn,
            fact_text: "Alice works on Phoenix".into(),
            confidence: 0.8,
            t_valid: None,
            source_refs: vec![],
        },
    )
    .await
    .expect("the fact relates");
    skills::learn(
        &repo,
        &owner,
        "Restart the store",
        "how to restart",
        serde_json::json!([]),
        vec![],
        None,
    )
    .await
    .expect("the skill learns");
    let bundle = portable::export(&repo, &owner)
        .await
        .expect("the export runs");
    // Importing into a fresh scope fills it; importing again skips everything.
    let fresh = OwnerScope {
        owner_id: owner.owner_id.clone(),
        scope: "restored".into(),
    };
    let first = portable::import(&repo, &fresh, &bundle)
        .await
        .expect("the import runs");
    assert!(first.imported > 0, "the fresh scope accepts records");
    let again = portable::import(&repo, &fresh, &bundle)
        .await
        .expect("the re-import runs");
    assert_eq!(again.imported, 0, "the merge skips what exists");
    assert!(again.skipped > 0);
}

#[tokio::test]
async fn memory_tools_dispatch_end_to_end() {
    let engine = SurrealEngine::open_in_memory().await.expect("the engine opens");
    let service = phoenix_cognition::service::CognitionService::new(
        engine,
        phoenix_config::CognitionConfig::default(),
        owner(),
        "tool-agent",
    );
    let owner = owner();
    use tools::{dispatch, MemoryTool, MemoryToolCall};

    // The board verbs round-trip.
    let written = dispatch(
        &service,
        &owner,
        &MemoryToolCall {
            tool: MemoryTool::BoardWrite,
            args: serde_json::json!({
                "swarm_id": "sw-1", "topic": "answers", "key": "engine",
                "content": "surrealkv", "kind": "answer"
            }),
        },
    )
    .await
    .expect("the board write runs");
    assert!(written.contains("revision 1"));
    let read = dispatch(
        &service,
        &owner,
        &MemoryToolCall {
            tool: MemoryTool::BoardRead,
            args: serde_json::json!({"swarm_id": "sw-1"}),
        },
    )
    .await
    .expect("the board read runs");
    assert!(read.contains("surrealkv"));

    // Skill lookup over an empty library says so, not crashes.
    let lookup = dispatch(
        &service,
        &owner,
        &MemoryToolCall {
            tool: MemoryTool::SkillLookup,
            args: serde_json::json!({"query": "restart"}),
        },
    )
    .await
    .expect("the lookup runs");
    assert_eq!(lookup, "no skills matched");

    // Missing required arguments read like tool errors.
    let missing = dispatch(
        &service,
        &owner,
        &MemoryToolCall {
            tool: MemoryTool::UnknownRemember,
            args: serde_json::json!({}),
        },
    )
    .await;
    assert!(missing.is_err(), "a required argument is not optional");

    // The search verb runs on an empty store and says so.
    let search = dispatch(
        &service,
        &owner,
        &MemoryToolCall {
            tool: MemoryTool::MemorySearch,
            args: serde_json::json!({"query": "anything", "limit": 3}),
        },
    )
    .await
    .expect("the search runs");
    assert!(!search.is_empty());
}

#[tokio::test]
async fn the_memory_os_ticks_and_reports_residency() {
    let engine = SurrealEngine::open_in_memory().await.expect("the engine opens");
    let mut config = phoenix_config::CognitionConfig::default();
    config.working_budget_bytes = 4096;
    let service = phoenix_cognition::service::CognitionService::new(
        engine,
        config.clone(),
        owner(),
        "os-agent",
    );
    let repo = service.repo().clone();
    let owner = owner();
    let os = phoenix_cognition::os::MemoryOs::from_config(&config);
    // Sense something loud, then tick: the attended entry promotes into the
    // working set and spills into the hierarchy.
    service
        .sense("the migration caused the outage", "tool_output", "shell")
        .await;
    let residency = os
        .tick(
            &service,
            &repo,
            &owner,
            &["migration".to_string(), "outage".to_string()],
        )
        .await
        .expect("the tick runs");
    assert_eq!(residency.promoted, 1, "the attended entry promotes");
    assert_eq!(residency.sensory_waiting, 0, "the ring is empty after promotion");
    assert_eq!(residency.spilled, 1, "the promoted entry lands in the hierarchy");
    let nodes = repo
        .list_hierarchy(&owner, 1, 10)
        .await
        .expect("the hierarchy lists");
    assert!(
        nodes
            .iter()
            .any(|node| node.content.contains("spilled from sensory")),
        "the spill is a demotion into the hierarchy, not a loss"
    );
}

#[tokio::test]
async fn the_graph_extraction_still_feeds_the_pipeline() {
    let repo = repo().await;
    let owner = owner();
    let records = graph::ingest_text(
        &repo,
        &owner,
        "Alice works on Phoenix. The migration caused the outage.",
        Some("episode-1".into()),
        None,
    )
    .await
    .expect("the ingestion runs");
    assert!(!records.is_empty(), "phase 1 behavior is unchanged");
}
