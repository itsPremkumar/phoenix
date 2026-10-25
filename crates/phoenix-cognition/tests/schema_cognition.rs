//! The schema-level integration tests for the cognition superstructure.
//!
//! These pin the risky SurrealDB features the cognition tables rely on: the custom
//! functions, the HNSW index over an optional embedding, and the typed fact relation.
//! Everything else is exercised by the module tests and the broader `cognition.rs`
//! integration suite.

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
