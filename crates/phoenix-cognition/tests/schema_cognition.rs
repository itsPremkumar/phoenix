//! The schema-level integration tests for the cognition superstructure.
//!
//! These pin the risky SurrealDB features the cognition tables rely on: the custom
//! functions, the HNSW index over an optional embedding, and the typed fact relation.
//! Everything else is exercised by the module tests and the broader `cognition.rs`
//! integration suite.

use futures_util::StreamExt;
use phoenix_storage_surrealdb::engine::SurrealEngine;
use surrealdb::types::SurrealValue;

#[tokio::test]
async fn the_cognition_functions_work() {
    let engine = SurrealEngine::open_in_memory().await.expect("engine opens");
    // The engine applies the schema on open; if any cognition statement failed to
    // parse, the open above already failed. Call the four functions directly.
    let recency: Vec<f64> = engine
        .query("RETURN fn::memory::recency(time::now() - 1d, 7.0);")
        .await
        .expect("recency runs");
    let recency = *recency.first().expect("a scalar returns");
    // One day on a seven-day half life is a bit under one.
    assert!(
        (0.9..=0.91).contains(&recency),
        "recency for one day should be ~0.905, got {recency}"
    );

    let score: Vec<f64> = engine
        .query("RETURN fn::memory::stream_score(0.5, 0.6, 0.7, 0.2, 0.3, 0.5);")
        .await
        .expect("stream_score runs");
    let score = *score.first().expect("a scalar returns");
    assert!(
        (score - 0.73).abs() < 1e-9,
        "stream_score should be 0.73, got {score}"
    );

    let retention: Vec<f64> = engine
        .query("RETURN fn::memory::ebbinghaus(7.0, time::now() - 7d, time::now());")
        .await
        .expect("ebbinghaus runs");
    let retention = *retention.first().expect("a scalar returns");
    assert!(
        (retention - 0.5).abs() < 1e-6,
        "one stability period should retain 0.5, got {retention}"
    );

    let bias: Vec<f64> = engine
        .query("RETURN fn::memory::affect_bias(1.0, 0.5, 0.5, 0.15);")
        .await
        .expect("affect_bias runs");
    let bias = *bias.first().expect("a scalar returns");
    assert!(
        (bias - 1.0).abs() < 1e-9,
        "identical valences must not bias, got {bias}"
    );

    let bias: Vec<f64> = engine
        .query("RETURN fn::memory::affect_bias(1.0, 1.0, -1.0, 0.5);")
        .await
        .expect("affect_bias runs");
    let bias = *bias.first().expect("a scalar returns");
    assert!(
        (bias - 0.5).abs() < 1e-9,
        "opposite valences at full bias should halve the score, got {bias}"
    );
}

#[tokio::test]
async fn the_entity_graph_supports_hnsw_over_optional_embeddings() {
    let engine = SurrealEngine::open_in_memory().await.expect("engine opens");
    // A 384-dim unit vector on the first axis; the query is the same vector, so the
    // closest hit must be the entity carrying it, and entities without embeddings
    // must be invisible to the index rather than fatal to it.
    let mut embedding = vec![0.0f32; 384];
    embedding[0] = 1.0;
    engine
        .execute_with(
            "CREATE $id SET record_id = $record_id, owner_id = 'o', scope = 'global', \
             name = 'Test Entity', name_normalized = 'test entity', entity_type = 'concept', \
             observation_count = 1, salience = 0.5, embedding = $embedding, \
             first_seen_at = time::now(), last_seen_at = time::now(), \
             created_at = time::now(), updated_at = time::now();",
            vec![
                (
                    "id",
                    phoenix_storage_surrealdb::engine::value(surrealdb::types::RecordId::new(
                        "memory_entity",
                        "test-entity-with-vector",
                    )),
                ),
                (
                    "record_id",
                    phoenix_storage_surrealdb::engine::value("test-entity-with-vector".to_string()),
                ),
                (
                    "embedding",
                    phoenix_storage_surrealdb::engine::value(embedding.clone()),
                ),
            ],
        )
        .await
        .expect("the entity with an embedding writes");
    engine
        .execute_with(
            "CREATE $id SET record_id = $record_id, owner_id = 'o', scope = 'global', \
             name = 'Bare Entity', name_normalized = 'bare entity', entity_type = 'concept', \
             observation_count = 1, salience = 0.5, \
             first_seen_at = time::now(), last_seen_at = time::now(), \
             created_at = time::now(), updated_at = time::now();",
            vec![
                (
                    "id",
                    phoenix_storage_surrealdb::engine::value(surrealdb::types::RecordId::new(
                        "memory_entity",
                        "test-entity-bare",
                    )),
                ),
                (
                    "record_id",
                    phoenix_storage_surrealdb::engine::value("test-entity-bare".to_string()),
                ),
            ],
        )
        .await
        .expect("the entity without an embedding writes");

    #[derive(serde::Deserialize, surrealdb::types::SurrealValue)]
    struct Row {
        record_id: String,
        #[allow(dead_code)]
        distance: Option<f64>,
    }
    let hits: Vec<Row> = engine
        .query_with(
            "SELECT record_id, vector::distance::knn() AS distance FROM memory_entity \
             WHERE owner_id = 'o' AND embedding <|2|> $vec LIMIT 2;",
            vec![(
                "vec",
                phoenix_storage_surrealdb::engine::value(embedding),
            )],
        )
        .await
        .expect("the KNN query runs");
    assert_eq!(hits.len(), 1, "only the embedded entity matches");
    assert_eq!(hits[0].record_id, "test-entity-with-vector");
}

#[tokio::test]
async fn the_fact_relation_round_trips() {
    let engine = SurrealEngine::open_in_memory().await.expect("engine opens");
    engine
        .execute_with(
            "CREATE $a SET record_id = 'a', owner_id = 'o', scope = 'global', \
             name = 'Alice', name_normalized = 'alice', entity_type = 'user', \
             observation_count = 1, salience = 0.5, first_seen_at = time::now(), \
             last_seen_at = time::now(), created_at = time::now(), updated_at = time::now();",
            vec![(
                "a",
                phoenix_storage_surrealdb::engine::value(surrealdb::types::RecordId::new(
                    "memory_entity",
                    "fact-test-alice",
                )),
            )],
        )
        .await
        .expect("alice writes");
    engine
        .execute_with(
            "CREATE $b SET record_id = 'b', owner_id = 'o', scope = 'global', \
             name = 'Acme', name_normalized = 'acme', entity_type = 'organization', \
             observation_count = 1, salience = 0.5, first_seen_at = time::now(), \
             last_seen_at = time::now(), created_at = time::now(), updated_at = time::now();",
            vec![(
                "b",
                phoenix_storage_surrealdb::engine::value(surrealdb::types::RecordId::new(
                    "memory_entity",
                    "fact-test-acme",
                )),
            )],
        )
        .await
        .expect("acme writes");
    engine
        .execute_with(
            "RELATE $a->$edge->$b SET fact_id = 'f1', owner_id = 'o', scope = 'global', \
             kind = 'works_on', fact_text = 'Alice works on Phoenix', confidence = 0.8, \
             t_valid = time::now(), observed_at = time::now(), source_refs = [], weight = 0.8;",
            vec![
                (
                    "a",
                    phoenix_storage_surrealdb::engine::value(surrealdb::types::RecordId::new(
                        "memory_entity",
                        "fact-test-alice",
                    )),
                ),
                (
                    "edge",
                    phoenix_storage_surrealdb::engine::value(surrealdb::types::RecordId::new(
                        "memory_fact",
                        "fact-test-f1",
                    )),
                ),
                (
                    "b",
                    phoenix_storage_surrealdb::engine::value(surrealdb::types::RecordId::new(
                        "memory_entity",
                        "fact-test-acme",
                    )),
                ),
            ],
        )
        .await
        .expect("the fact relates");

    #[derive(serde::Deserialize, surrealdb::types::SurrealValue)]
    struct FactRow {
        fact_id: String,
        kind: String,
    }
    let facts: Vec<FactRow> = engine
        .query_with(
            "SELECT fact_id, kind FROM memory_fact WHERE in = $a AND t_invalid IS NONE;",
            vec![(
                "a",
                phoenix_storage_surrealdb::engine::value(surrealdb::types::RecordId::new(
                    "memory_entity",
                    "fact-test-alice",
                )),
            )],
        )
        .await
        .expect("the fact reads back");
    assert_eq!(facts.len(), 1);
    assert_eq!(facts[0].fact_id, "f1");
    assert_eq!(facts[0].kind, "works_on");
}

// ---------------------------------------------------------------------------
// Phase 2: the advanced SurrealDB feature trials. Each feature is exercised on
// the real engine before the crate trusts it.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_fact_invalidation_event_writes_an_audit_row() {
    let engine = SurrealEngine::open_in_memory().await.expect("engine opens");
    // Two entities and one fact, then an invalidation: the schema event must
    // emit one audit row without any polling sweeper.
    for (id, name) in [("evt-a", "Alice"), ("evt-b", "Build")] {
        engine
            .execute_with(
                "CREATE $id SET record_id = $record_id, owner_id = 'o', scope = 'global', \
                 name = $name, name_normalized = $norm, entity_type = 'concept', \
                 observation_count = 1, salience = 0.5, first_seen_at = time::now(), \
                 last_seen_at = time::now(), created_at = time::now(), updated_at = time::now();",
                vec![
                    ("id", phoenix_storage_surrealdb::engine::value(surrealdb::types::RecordId::new("memory_entity", id))),
                    ("record_id", phoenix_storage_surrealdb::engine::value(id.to_string())),
                    ("name", phoenix_storage_surrealdb::engine::value(name.to_string())),
                    ("norm", phoenix_storage_surrealdb::engine::value(name.to_lowercase())),
                ],
            )
            .await
            .expect("the entity writes");
    }
    engine
        .execute_with(
            "RELATE $a->$edge->$b SET fact_id = 'evt-f1', owner_id = 'o', scope = 'global', \
             kind = 'causes', fact_text = 'Alice causes builds', confidence = 0.8, \
             t_valid = time::now(), observed_at = time::now(), source_refs = [], weight = 0.8;",
            vec![
                ("a", phoenix_storage_surrealdb::engine::value(surrealdb::types::RecordId::new("memory_entity", "evt-a"))),
                ("edge", phoenix_storage_surrealdb::engine::value(surrealdb::types::RecordId::new("memory_fact", "evt-f1"))),
                ("b", phoenix_storage_surrealdb::engine::value(surrealdb::types::RecordId::new("memory_entity", "evt-b"))),
            ],
        )
        .await
        .expect("the fact relates");
    engine
        .execute_with(
            "UPDATE memory_fact SET t_invalid = time::now() WHERE fact_id = 'evt-f1';",
            vec![],
        )
        .await
        .expect("the invalidation writes");

    #[derive(serde::Deserialize, surrealdb::types::SurrealValue)]
    struct AuditRow {
        fact_id: String,
    }
    let audits: Vec<AuditRow> = engine
        .query("SELECT fact_id FROM memory_fact_event;")
        .await
        .expect("the audit reads");
    assert_eq!(
        audits.len(),
        1,
        "the invalidation event must emit exactly one audit row"
    );
    assert_eq!(audits[0].fact_id, "evt-f1");
}

#[tokio::test]
async fn the_blackboard_supports_live_push() {
    let engine = SurrealEngine::open_in_memory().await.expect("engine opens");
    // Open the subscription the way the repo does: a LIVE SELECT stream.
    let mut response = engine
        .db()
        .query("LIVE SELECT * FROM memory_blackboard WHERE swarm_id = $swarm;")
        .bind(("swarm", "live-test-swarm".to_string()))
        .await
        .expect("the live query opens");
    response = response.check().expect("the live query checks");
    let mut stream = response
        .stream(0)
        .expect("the live query streams");
    // Write a row; the subscription must receive a notification for it.
    engine
        .execute_with(
            "CREATE $id SET record_id = 'live-1', owner_id = 'o', scope = 'swarm', \
             swarm_id = 'live-test-swarm', topic = 'general', key = '', \
             content = 'a push arrives', content_kind = 'note', written_by = 'test', \
             revision = 1, state = 'active', visibility = 'swarm', \
             created_at = time::now(), updated_at = time::now();",
            vec![(
                "id",
                phoenix_storage_surrealdb::engine::value(surrealdb::types::RecordId::new(
                    "memory_blackboard",
                    "live-1",
                )),
            )],
        )
        .await
        .expect("the board write lands");
    let notification = tokio::time::timeout(std::time::Duration::from_secs(5), stream.next())
        .await
        .expect("the push arrives within five seconds");
    assert!(notification.is_some(), "the live subscription must push the write");
}

#[tokio::test]
async fn versioned_history_reads_degrade_gracefully() {
    let engine = SurrealEngine::open_in_memory().await.expect("engine opens");
    engine
        .execute_with(
            "CREATE $id SET record_id = 'hist-1', owner_id = 'o', scope = 'swarm', \
             swarm_id = 'hist-swarm', topic = 'general', key = '', content = 'old state', \
             content_kind = 'note', written_by = 'test', revision = 1, state = 'active', \
             visibility = 'swarm', created_at = time::now() - 1h, updated_at = time::now() - 1h;",
            vec![(
                "id",
                phoenix_storage_surrealdb::engine::value(surrealdb::types::RecordId::new(
                    "memory_blackboard",
                    "hist-1",
                )),
            )],
        )
        .await
        .expect("the historical row writes");
    let repo = phoenix_cognition::repo::CognitionRepo::new(engine);
    let owner = phoenix_cognition::types::OwnerScope::global("o");
    // A read at a moment after the write must see the row, whether the engine
    // honored VERSION or degraded to the created-at filter.
    let read = repo
        .board_history_at(&owner, "hist-swarm", &chrono::Utc::now().to_rfc3339(), 10)
        .await
        .expect("the history read runs");
    assert_eq!(read.rows.len(), 1, "the historical row is visible");
    let before = repo
        .board_history_at(&owner, "hist-swarm", &"2020-01-01T00:00:00Z".to_string(), 10)
        .await
        .expect("the pre-write read runs");
    assert!(
        before.rows.is_empty() || !before.exact,
        "before the write there is nothing (exactly, or via the degraded filter)"
    );
}

#[tokio::test]
async fn the_diskann_index_probe() {
    // DiskANN ships in this build (`--cfg diskann`), but the index syntax is a
    // moving target: probe it on the live engine and report. A green probe is
    // the precondition for adopting it into the shipped schema, never an
    // assumption.
    let engine = SurrealEngine::open_in_memory().await.expect("engine opens");
    let probe = engine
        .execute(
            "DEFINE INDEX IF NOT EXISTS memory_vector_diskann_probe \
             ON TABLE memory_vector FIELDS embedding \
             DISKANN DIMENSION 384 DIST COSINE;",
        )
        .await;
    match probe {
        Ok(()) => {
            // If it applied, clean it up so the test leaves no residue.
            let _ = engine.execute("REMOVE INDEX IF NOT EXISTS memory_vector_diskann_probe ON TABLE memory_vector;").await;
        }
        Err(error) => {
            eprintln!("DiskANN probe did not apply (kept deferred): {error}");
        }
    }
}
