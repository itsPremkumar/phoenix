//! The SurrealDB backend, against a real engine.
//!
//! These tests run against an in-memory SurrealDB datastore. Nothing is mocked: the
//! schema is applied, the records are written, the HNSW index and the full-text
//! index are queried, and the graph is walked.

use phoenix_storage_surrealdb::{MemoryRecord, RecallQuery, SurrealEngine, SurrealMemoryStore};

/// A record, with only the fields the tests care about filled in.
fn record(
    record_id: &str,
    memory_type: &str,
    content: &str,
    summary: Option<&str>,
) -> MemoryRecord {
    let mut affect = surrealdb::types::Object::new();
    affect.insert("valence", 0.0f64);
    affect.insert("arousal", 0.0f64);
    affect.insert("label", "neutral");
    let mut provenance = surrealdb::types::Object::new();
    provenance.insert("kind", "test");
    provenance.insert("ref", "thread-1");
    MemoryRecord {
        id: surrealdb::types::RecordId::new("memory_item", record_id),
        record_id: record_id.to_string(),
        memory_type: memory_type.to_string(),
        kind: "semantic".to_string(),
        scope: "workspace".to_string(),
        owner_id: "owner-1".to_string(),
        workspace: Some("default".to_string()),
        agent_id: None,
        key: None,
        content: content.to_string(),
        summary: summary.map(|value| value.to_string()),
        tags: vec!["test".to_string()],
        source_kind: Some("test".to_string()),
        source_ref: Some("thread-1".to_string()),
        confidence: 0.9,
        salience: 0.8,
        importance: 0.7,
        uncertainty: 0.1,
        affect: surrealdb::types::Value::from(affect),
        state: "active".to_string(),
        provenance: vec![surrealdb::types::Value::from(provenance)],
        valid_from: None,
        valid_to: None,
        observed_at: None,
        accessed_at: None,
        access_count: 0,
        success_count: 0,
        failure_count: 0,
        last_reinforced_at: None,
        created_at: "2026-10-22T00:00:00Z".to_string(),
        updated_at: "2026-10-22T00:00:00Z".to_string(),
        expires_at: None,
        content_hash: None,
        superseded_by: None,
        metadata: None,
    }
}

/// A vector of the given length, with the first element set.
fn vector(length: usize) -> Vec<f32> {
    let mut values = vec![0.0f32; length];
    values[0] = 1.0;
    values
}

#[tokio::test]
async fn the_schema_applies_and_the_engine_answers() {
    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("the engine opens");
    engine.health_check().await.expect("the engine is healthy");
    let marker = engine.read_marker().await.expect("the marker reads");
    assert_eq!(marker.as_deref(), Some("surrealdb"));
}

#[tokio::test]
async fn a_record_round_trips() {
    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("the engine opens");
    let store = SurrealMemoryStore::new(engine);

    let written = record(
        "mem-1",
        "semantic",
        "the phoenix runtime is written in rust",
        Some("architecture"),
    );
    store.write(&written).await.expect("the record is written");

    let read = store.get("mem-1").await.expect("the record reads");
    let read = read.expect("the record is there");
    assert_eq!(read.record_id, "mem-1");
    assert_eq!(read.memory_type, "semantic");
    assert_eq!(read.content, "the phoenix runtime is written in rust");
    assert_eq!(read.confidence, 0.9);
}

#[tokio::test]
async fn a_record_is_listed_by_scope() {
    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("the engine opens");
    let store = SurrealMemoryStore::new(engine);

    store
        .write(&record("mem-1", "semantic", "first", None))
        .await
        .expect("the first record is written");
    store
        .write(&record("mem-2", "episodic", "second", None))
        .await
        .expect("the second record is written");

    let listed = store
        .list("owner-1", "workspace", 10)
        .await
        .expect("the records list");
    assert_eq!(listed.len(), 2);

    let overview = store
        .overview("owner-1", "workspace")
        .await
        .expect("the overview reads");
    assert_eq!(overview.get("semantic"), Some(&1));
    assert_eq!(overview.get("episodic"), Some(&1));
}

#[tokio::test]
async fn a_lexical_recall_finds_the_record() {
    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("the engine opens");
    let store = SurrealMemoryStore::new(engine);

    store
        .write(&record(
            "mem-1",
            "semantic",
            "the phoenix agent runtime is written in rust and uses surrealdb",
            Some("architecture note"),
        ))
        .await
        .expect("the record is written");
    store
        .write(&record(
            "mem-2",
            "episodic",
            "sqlite is an embedded relational database",
            None,
        ))
        .await
        .expect("the second record is written");

    let result = store
        .recall(&RecallQuery::lexical(
            "phoenix rust",
            "owner-1",
            "workspace",
            10,
        ))
        .await
        .expect("the recall runs");

    assert!(
        result.hits.iter().any(|hit| hit.record_id == "mem-1"),
        "the lexical half found the record: {:?}",
        result.hits
    );
    assert_eq!(result.trace.strategy, "lexical");
    assert!(
        !result.trace.hits.is_empty(),
        "the trace records what it returned"
    );
}

#[tokio::test]
async fn a_hybrid_recall_fuses_both_halves() {
    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("the engine opens");
    let store = SurrealMemoryStore::new(engine);

    store
        .write(&record(
            "mem-1",
            "semantic",
            "the phoenix agent runtime",
            Some("architecture"),
        ))
        .await
        .expect("the record is written");
    store
        .write(&record(
            "mem-2",
            "episodic",
            "an unrelated note about weather",
            None,
        ))
        .await
        .expect("the second record is written");

    // The vector is stored in the derived table, exactly as the design says.
    store
        .set_embedding(
            "mem-1",
            "owner-1",
            "workspace",
            &vector(384),
            Some("test-model"),
            None,
        )
        .await
        .expect("the embedding is stored");

    let result = store
        .recall(&RecallQuery::hybrid(
            "phoenix",
            "owner-1",
            "workspace",
            vector(384),
            10,
        ))
        .await
        .expect("the recall runs");

    assert_eq!(result.trace.strategy, "hybrid");
    assert!(
        result.hits.iter().any(|hit| hit.record_id == "mem-1"),
        "the fused recall found the record: {:?}",
        result.hits
    );
    // The fused score must be present on every hit, and the hits must be ordered.
    for hit in &result.hits {
        assert!(hit.rrf_score.is_finite(), "the fused score is a number");
    }
    let scores: Vec<f64> = result.hits.iter().map(|hit| hit.rrf_score).collect();
    let mut sorted = scores.clone();
    sorted.sort_by(|a, b| b.partial_cmp(a).unwrap());
    assert_eq!(scores, sorted, "the hits are ordered best first");
}

#[tokio::test]
async fn the_knowledge_graph_is_walkable() {
    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("the engine opens");
    let store = SurrealMemoryStore::new(engine);

    store
        .write(&record("mem-1", "semantic", "the parent fact", None))
        .await
        .expect("the parent is written");
    store
        .write(&record("mem-2", "semantic", "the derived fact", None))
        .await
        .expect("the child is written");

    store
        .link("mem-1", "mem-2", "derived_from", 0.8)
        .await
        .expect("the edge is created");

    let edges = store.links("mem-1").await.expect("the edges read");
    assert_eq!(edges.len(), 1, "one edge leaves the parent");
    assert_eq!(edges[0].kind, "derived_from");
    assert_eq!(edges[0].weight, 0.8);

    let related = store.related("mem-1", 10).await.expect("the walk runs");
    assert_eq!(related.len(), 1, "the walk reaches the child");
    assert_eq!(related[0].record_id, "mem-2");
}

#[tokio::test]
async fn a_superseded_record_is_marked_and_keeps_its_history() {
    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("the engine opens");
    let store = SurrealMemoryStore::new(engine);

    store
        .write(&record("mem-1", "semantic", "the old belief", None))
        .await
        .expect("the old record is written");
    store
        .write(&record("mem-2", "semantic", "the new belief", None))
        .await
        .expect("the new record is written");

    store
        .supersede("mem-1", "mem-2")
        .await
        .expect("the record is superseded");

    let old = store
        .get("mem-1")
        .await
        .expect("the record reads")
        .expect("it is there");
    assert_eq!(old.state, "superseded");
    assert_eq!(old.superseded_by.as_deref(), Some("mem-2"));
    assert_eq!(old.content, "the old belief", "the history survives");
}

#[tokio::test]
async fn a_retrieval_trace_is_persisted() {
    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("the engine opens");
    let store = SurrealMemoryStore::new(engine);

    store
        .write(&record("mem-1", "semantic", "the phoenix runtime", None))
        .await
        .expect("the record is written");

    store
        .recall(&RecallQuery::lexical("phoenix", "owner-1", "workspace", 5))
        .await
        .expect("the recall runs");

    let traces = store
        .traces("owner-1", "workspace", 10)
        .await
        .expect("the traces read");
    assert!(!traces.is_empty(), "the recall left a trace");
    let trace = &traces[0];
    assert_eq!(trace.query, "phoenix");
    assert_eq!(trace.strategy, "lexical");
    assert!(
        trace.duration_us > 0.0,
        "the trace records how long it took"
    );
}

#[tokio::test]
async fn one_owner_never_sees_another_owners_records() {
    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("the engine opens");
    let store = SurrealMemoryStore::new(engine);

    let mut mine = record(
        "mem-1",
        "semantic",
        "my private note about the phoenix",
        None,
    );
    mine.owner_id = "owner-1".to_string();
    store.write(&mine).await.expect("the record is written");

    let mut theirs = record(
        "mem-2",
        "semantic",
        "their private note about the phoenix",
        None,
    );
    theirs.owner_id = "owner-2".to_string();
    store.write(&theirs).await.expect("the record is written");

    let result = store
        .recall(&RecallQuery::lexical("phoenix", "owner-1", "workspace", 10))
        .await
        .expect("the recall runs");

    assert!(
        result.hits.iter().all(|hit| hit.record_id == "mem-1"),
        "the recall only returned the owner's own records: {:?}",
        result.hits
    );
}
