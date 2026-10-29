//! The SurrealDB backend, against a real engine.
//!
//! These tests run against an in-memory SurrealDB datastore. Nothing is mocked: the
//! schema is applied, the records are written, the HNSW index and the full-text
//! index are queried, and the graph is walked.

use phoenix_memory::{HybridRetriever, MemoryService, MemoryWrite, RetrievalOptions};
use phoenix_storage::{MemoryRepository, StorageHealthRepository};
use phoenix_storage_surrealdb::{
    MemoryRecord, RecallQuery, RunRecord, SurrealCoreStore, SurrealEngine, SurrealMemoryStore,
};
use std::sync::Arc;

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
        created_at: surrealdb::types::Datetime::now(),
        updated_at: surrealdb::types::Datetime::now(),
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
    StorageHealthRepository::health_check(&engine)
        .await
        .expect("the selected database health repository is healthy");
    let marker = engine.read_marker().await.expect("the marker reads");
    assert_eq!(marker.as_deref(), Some("surrealdb"));
}

#[tokio::test]
async fn health_probe_rejects_a_reachable_unmarked_datastore() {
    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("the engine opens");
    engine
        .db()
        .query("DELETE meta:engine;")
        .await
        .expect("the marker is removed")
        .check()
        .expect("the marker deletion succeeds");

    assert!(engine.health_check().await.is_err());
    assert!(StorageHealthRepository::health_check(&engine)
        .await
        .is_err());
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
async fn duplicate_pruning_keeps_one_record_and_cleans_its_native_projections() {
    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open an in-memory SurrealDB engine");
    let store = SurrealMemoryStore::new(engine);
    let repository = store.scoped_to("owner-1");

    for id in ["duplicate-a", "duplicate-b"] {
        let mut row = phoenix_storage::MemoryRow::new(
            id,
            "semantic",
            "workspace",
            "the same canonical memory",
        );
        row.content_hash = Some("same-content-hash".into());
        repository
            .insert_memory_record(&row, &row.content)
            .await
            .expect("insert duplicate memory");
        repository
            .set_memory_record_embedding(
                id,
                &vector(phoenix_storage_surrealdb::schema::EMBEDDING_DIMENSION),
                "test-model",
            )
            .await
            .expect("store native vector projection");
    }
    let mut keeper =
        phoenix_storage::MemoryRow::new("keeper", "semantic", "workspace", "different memory");
    keeper.content_hash = Some("different-content-hash".into());
    repository
        .insert_memory_record(&keeper, &keeper.content)
        .await
        .expect("insert graph target");
    let foreign_repository = store.scoped_to("owner-2");
    let mut foreign = phoenix_storage::MemoryRow::new(
        "foreign-duplicate",
        "semantic",
        "workspace",
        "same content, separate owner",
    );
    foreign.content_hash = Some("same-content-hash".into());
    foreign_repository
        .insert_memory_record(&foreign, &foreign.content)
        .await
        .expect("insert another owner's matching hash");
    store
        .link("duplicate-a", "keeper", "supports", 0.8)
        .await
        .expect("link duplicate into native graph");

    assert_eq!(
        repository
            .prune_duplicate_memories()
            .await
            .expect("prune duplicate hash group"),
        1
    );
    assert!(repository
        .get_memory("duplicate-a")
        .await
        .unwrap()
        .is_none());
    assert!(repository
        .get_memory("duplicate-b")
        .await
        .unwrap()
        .is_some());
    assert!(foreign_repository
        .get_memory("foreign-duplicate")
        .await
        .unwrap()
        .is_some());
    assert!(store
        .links("duplicate-a")
        .await
        .expect("read graph after pruning")
        .is_empty());
    let vectors = repository
        .list_memory_vectors(Some("workspace"), &[], 20)
        .await
        .expect("read native vector projection");
    assert!(vectors
        .iter()
        .all(|candidate| candidate.row.id != "duplicate-a"));
}

#[tokio::test]
async fn failed_run_counts_use_owner_scoped_surreal_records() {
    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open an in-memory SurrealDB engine");
    let core = SurrealCoreStore::new(engine.clone());
    let now = surrealdb::types::Datetime::now();
    for (record_id, owner_id, failure_class) in [
        ("failed-a", "owner-1", Some("model".to_string())),
        ("failed-b", "owner-1", None),
        ("failed-c", "owner-2", Some("model".to_string())),
    ] {
        core.start_run(&RunRecord {
            id: surrealdb::types::RecordId::new("run", record_id),
            record_id: record_id.to_string(),
            owner_id: owner_id.to_string(),
            thread_id: None,
            goal_id: None,
            parent_run_id: None,
            agent_id: None,
            state: "failed".into(),
            input: None,
            output: None,
            error: None,
            failure_class,
            model: None,
            created_at: now.clone(),
            updated_at: None,
            superseded_by: None,
            started_at: now.clone(),
            ended_at: Some(now.clone()),
            finished_at: Some(now.clone()),
            steps: 0,
            tokens_in: 0,
            tokens_out: 0,
            cost_micros: 0,
            cancel_requested: false,
            checkpoint: None,
        })
        .await
        .expect("insert failed run projection");
    }

    let owner_one = SurrealMemoryStore::new(engine.clone()).scoped_to("owner-1");
    let mut counts = owner_one
        .failure_counts()
        .await
        .expect("query owner-scoped failed run counts");
    counts.sort_by(|left, right| left.0.cmp(&right.0));
    assert_eq!(
        counts,
        vec![("model".into(), 1), ("unclassified".into(), 1)]
    );

    let owner_two = SurrealMemoryStore::new(engine).scoped_to("owner-2");
    assert_eq!(
        owner_two.failure_counts().await.unwrap(),
        vec![("model".into(), 1)]
    );
}

#[tokio::test]
async fn phoenix_memory_rows_round_trip_with_owner_scoped_vectors() {
    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open an in-memory SurrealDB engine");
    let store = SurrealMemoryStore::new(engine);
    let mut row = phoenix_storage::MemoryRow::new(
        "phoenix-row-1",
        "semantic",
        "workspace",
        "Phoenix domain row stored in a native SurrealDB record",
    );
    row.workspace = Some("main".into());
    row.agent_id = Some("assistant".into());
    row.memory_key = Some("storage-choice".into());
    row.summary = Some("SurrealDB is the selected database".into());
    row.tags = "database,local".into();
    row.confidence = 0.9;
    row.salience = 0.8;
    row.importance = 0.7;
    row.uncertainty = 0.1;
    row.provenance = Some(r#"[{"source":"operator","trust":1.0}]"#.to_string());
    row.content_hash = Some("stable-hash".into());
    row.affect_valence = -0.25;
    row.affect_arousal = 0.4;
    let embedding: Vec<f32> = (0..phoenix_storage_surrealdb::schema::EMBEDDING_DIMENSION)
        .map(|index| index as f32 / 384.0)
        .collect();
    row.embedding_dim = Some(embedding.len() as i64);
    row.embedding_model = Some("local-test-model".into());
    row.embedding = Some(
        embedding
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect(),
    );

    store
        .write_phoenix_row("owner-1", &row)
        .await
        .expect("write the Phoenix row and its derived vector");
    let mut filter = phoenix_storage::MemoryRecordFilter::default();
    filter.scope = Some("workspace".into());
    filter.contains = Some("NATIVE surrealdb".into());
    let listed = store
        .list_phoenix_rows("owner-1", &filter, 10)
        .await
        .expect("list owner-scoped rows with a database text filter");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, row.id);
    filter.contains = Some("LOC".into());
    assert_eq!(
        store
            .list_phoenix_rows("owner-1", &filter, 10)
            .await
            .expect("tag filtering remains case-insensitive")
            .len(),
        1
    );
    assert!(store
        .list_phoenix_rows("owner-2", &filter, 10)
        .await
        .expect("other owner receives no rows")
        .is_empty());
    let (recalled, trace) = store
        .recall_phoenix_rows(
            "owner-1",
            "workspace",
            "native SurrealDB record",
            Some(embedding.clone()),
            5,
        )
        .await
        .expect("native BM25, KNN and RRF recall");
    assert_eq!(recalled.len(), 1);
    assert_eq!(recalled[0].0.id, row.id);
    assert_eq!(recalled[0].1.record_id, row.id);
    assert_eq!(trace.strategy, "hybrid");
    assert!(trace.candidates.contains(&row.id));
    assert!(store
        .get_phoenix_row("owner-2", &row.id)
        .await
        .expect("out-of-owner lookup succeeds as not found")
        .is_none());
    let loaded = store
        .get_phoenix_row("owner-1", &row.id)
        .await
        .expect("read row and its owner-scoped vector")
        .expect("row exists for its owner");

    assert_eq!(loaded.id, row.id);
    assert_eq!(loaded.kind, row.kind);
    assert_eq!(loaded.scope, row.scope);
    assert_eq!(loaded.content, row.content);
    assert_eq!(loaded.tags, row.tags);
    assert_eq!(loaded.provenance, row.provenance);
    assert_eq!(loaded.content_hash, row.content_hash);
    assert_eq!(loaded.embedding_dim, row.embedding_dim);
    assert_eq!(loaded.embedding_model, row.embedding_model);
    assert_eq!(loaded.embedding, row.embedding);
    assert_eq!(loaded.affect_valence, row.affect_valence);
    assert_eq!(loaded.affect_arousal, row.affect_arousal);

    let mut malformed = row.clone();
    malformed.id = "phoenix-row-malformed".into();
    malformed.embedding_dim = Some(383);
    assert!(store
        .write_phoenix_row("owner-1", &malformed)
        .await
        .is_err());
    assert!(store
        .get_phoenix_row("owner-1", &malformed.id)
        .await
        .expect("invalid vector must not create a canonical row")
        .is_none());
}

#[tokio::test]
async fn phoenix_memory_service_uses_owner_scoped_surreal_native_recall() {
    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open an in-memory SurrealDB engine");
    let store = SurrealMemoryStore::new(engine);
    let repository = store.scoped_to("agent-owner");
    let preference = phoenix_storage::MemoryPreferenceRow {
        id: "preference-1".into(),
        scope: "workspace".into(),
        subject: "agent".into(),
        key: "detail_level".into(),
        value: "concise".into(),
        category: "communication".into(),
        sensitivity: "normal".into(),
        consent: "granted".into(),
        confidence: 0.9,
        source_kind: Some("test".into()),
        source_ref: Some("fixture".into()),
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: chrono::Utc::now().to_rfc3339(),
        expires_at: None,
    };
    repository
        .upsert_memory_preference(&preference)
        .await
        .expect("store a typed preference in SurrealDB");
    assert_eq!(
        repository
            .list_memory_preferences("workspace", Some("agent"))
            .await
            .expect("list owner-scoped preferences")[0]
            .value,
        "concise"
    );
    let now = chrono::Utc::now().to_rfc3339();
    repository
        .insert_memory_summary(&phoenix_storage::MemorySummaryRow {
            id: "summary-1".into(),
            scope: "workspace".into(),
            thread_id: Some("thread-1".into()),
            kind: "conversation".into(),
            content: "The agent prefers concise answers.".into(),
            covers_from: None,
            covers_to: None,
            message_count: 3,
            source_ids: "[\"message-1\"]".into(),
            created_at: now,
        })
        .await
        .expect("store a typed conversation summary in SurrealDB");
    assert_eq!(
        repository
            .list_memory_summaries("workspace", Some("thread-1"), 10)
            .await
            .expect("list owner-scoped summaries")[0]
            .source_ids,
        "[\"message-1\"]"
    );

    let service = MemoryService::with_repository(repository.clone())
        .with_embedder(Arc::new(phoenix_memory::HashingEmbedder::default()));

    let written = service
        .write(
            MemoryWrite::new(
                phoenix_memory::MemoryType::Note,
                "SurrealDB local storage uses a native full text index and graph relations",
            )
            .in_scope("workspace"),
        )
        .await
        .expect("write a Phoenix memory through the SurrealDB repository");
    assert_eq!(
        service
            .get(&written.id)
            .await
            .expect("read memory")
            .unwrap()
            .content,
        written.content
    );
    let staged = service
        .stage_proposal(
            "note".into(),
            "workspace".into(),
            "Review this before saving it as durable memory".into(),
            Some("proposal fixture".into()),
            vec!["review".into()],
            0.7,
            0.6,
            "Needs operator confirmation".into(),
        )
        .await
        .expect("stage a native SurrealDB memory proposal");
    assert_eq!(
        service
            .pending_proposals()
            .await
            .expect("list proposals")
            .len(),
        1
    );
    assert!(store
        .scoped_to("other-owner")
        .get_pending_memory_proposal(&staged.id)
        .await
        .expect("proposal is owner scoped")
        .is_none());
    assert!(service
        .reject_proposal(&staged.id)
        .await
        .expect("reject proposal"));
    assert!(service
        .pending_proposals()
        .await
        .expect("proposal removed")
        .is_empty());

    let supporting = service
        .write(
            MemoryWrite::new(
                phoenix_memory::MemoryType::Note,
                "Native SurrealDB graph links connect supporting memory evidence",
            )
            .in_scope("workspace"),
        )
        .await
        .expect("write a supporting record");
    service
        .link(
            &written.id,
            &supporting.id,
            phoenix_memory::RelationKind::Supports,
            0.9,
        )
        .await
        .expect("create a native graph relation through the repository");
    assert_eq!(
        service
            .links(&written.id)
            .await
            .expect("read owner-scoped graph relations")[0]
            .to_id,
        supporting.id
    );
    let health = repository
        .memory_health("workspace")
        .await
        .expect("read native memory health counters");
    assert!(health.live >= 2);
    assert!(health.embedded >= 2);
    assert_eq!(health.missing_from_index, 0);
    assert!(!repository
        .memory_age_profile("workspace")
        .await
        .expect("read native memory age profile")
        .is_empty());
    assert!(
        repository
            .list_memory_vectors(Some("workspace"), &[], 10)
            .await
            .expect("list native HNSW candidates for maintenance")
            .len()
            >= 2
    );
    let mut expired_write = MemoryWrite::new(
        phoenix_memory::MemoryType::Note,
        "this temporary memory should be removed after its expiry",
    )
    .in_scope("workspace");
    expired_write.expires_at =
        Some((chrono::Utc::now() - chrono::Duration::seconds(5)).to_rfc3339());
    let expired = service
        .write(expired_write)
        .await
        .expect("write an already expired record");
    assert_eq!(
        repository
            .prune_expired_memories()
            .await
            .expect("prune expired records with SurrealDB's native indexes"),
        1
    );
    assert!(service
        .get(&expired.id)
        .await
        .expect("read after prune")
        .is_none());

    let retriever = HybridRetriever::new(service);
    let hits = retriever
        .retrieve(
            "native full text index",
            Some("workspace"),
            &RetrievalOptions::default(),
        )
        .await
        .expect("retrieve through SurrealDB native BM25/RRF");
    assert_eq!(
        hits.first().map(|hit| hit.item.id.as_str()),
        Some(written.id.as_str())
    );
    assert!(hits[0].lexical_rank.is_some());
    assert!(hits[0].vector_rank.is_some());
    let unscoped_hits = retriever
        .retrieve("native full text index", None, &RetrievalOptions::default())
        .await
        .expect("retrieve across the owner’s scopes with native SurrealDB search");
    assert_eq!(unscoped_hits[0].item.id, written.id);
    let weighted_options = RetrievalOptions {
        vector_weight: 2.0,
        ..RetrievalOptions::default()
    };
    assert!(retriever
        .retrieve(
            "native full text index",
            Some("workspace"),
            &weighted_options
        )
        .await
        .is_err());

    let policy_service = service.clone();
    policy_service
        .update_type_access_policies(
            std::collections::BTreeMap::new(),
            std::collections::BTreeMap::from([("note".into(), false)]),
        )
        .expect("apply validated per-type retrieval policy");
    let policy_hits = HybridRetriever::new(policy_service)
        .retrieve(
            "native full text index",
            Some("workspace"),
            &RetrievalOptions::default(),
        )
        .await
        .expect("run SurrealDB recall with a per-type policy");
    assert!(policy_hits.is_empty());
    assert!(service
        .list_all("workspace", 20)
        .await
        .expect("list through SurrealDB with a per-type policy")
        .is_empty());

    let capture_disabled = MemoryService::with_repository(repository.clone())
        .with_type_access_policies(
            std::collections::BTreeMap::from([("episodic".into(), false)]),
            std::collections::BTreeMap::new(),
        );
    assert!(capture_disabled
        .write(MemoryWrite::new(
            phoenix_memory::MemoryType::Episodic,
            "capture must honor policy in SurrealDB-backed services",
        ))
        .await
        .is_err());

    let other_owner = MemoryService::with_repository(store.scoped_to("other-owner"));
    assert!(other_owner
        .get(&written.id)
        .await
        .expect("owner-scoped read")
        .is_none());
}

#[tokio::test]
async fn epistemic_memory_uses_owner_scoped_native_surreal_tables() {
    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open SurrealDB");
    let store = SurrealMemoryStore::new(engine);
    let repository = store.scoped_to("epistemic-owner");
    let now = chrono::Utc::now().to_rfc3339();
    let belief = phoenix_storage::BeliefRow {
        id: "belief-1".into(),
        scope: "workspace".into(),
        agent_id: Some("agent-1".into()),
        proposition: "local memory uses native graph search".into(),
        subject: Some("memory".into()),
        confidence: 0.7,
        status: "held".into(),
        evidence: vec!["source-1".into()],
        contra_evidence: vec![],
        reason: None,
        created_at: now.clone(),
        updated_at: now.clone(),
        revised_at: None,
    };
    repository
        .insert_belief(&belief)
        .await
        .expect("insert belief");
    let stored_belief = repository
        .get_belief("belief-1")
        .await
        .expect("get belief")
        .unwrap();
    assert_eq!(stored_belief.id, belief.id);
    assert_eq!(stored_belief.proposition, belief.proposition);
    assert_eq!(stored_belief.evidence, belief.evidence);
    assert!(repository
        .revise_belief(
            "belief-1",
            0.8,
            "contested",
            &["source-1".into(), "source-2".into()],
            &["counter-1".into()],
            Some("new evidence")
        )
        .await
        .expect("revise belief"));
    let beliefs = repository
        .list_beliefs("workspace", Some("memory"), 10)
        .await
        .expect("list beliefs");
    assert_eq!(beliefs[0].confidence, 0.8);
    assert_eq!(beliefs[0].status, "contested");

    let experience = phoenix_storage::ExperienceRow {
        id: "experience-1".into(),
        scope: "workspace".into(),
        situation: "task fails".into(),
        action: "inspect the trace".into(),
        outcome: "root cause found".into(),
        evidence: vec![],
        success_count: 0,
        failure_count: 0,
        min_evidence: 2,
        enabled: true,
        created_at: now.clone(),
        updated_at: now,
        last_used_at: None,
    };
    repository
        .insert_experience(&experience)
        .await
        .expect("insert experience");
    assert!(repository
        .record_experience_outcome("experience-1", false, Some("run-1"))
        .await
        .expect("record outcome"));
    let experiences = repository
        .list_experiences("workspace", 10)
        .await
        .expect("list experiences");
    assert_eq!(experiences[0].failure_count, 1);
    assert_eq!(experiences[0].evidence, vec!["run-1"]);
    assert_eq!(
        repository
            .retire_weak_experiences("workspace")
            .await
            .expect("retire weak experiences"),
        1
    );
    assert!(!repository.list_experiences("workspace", 10).await.unwrap()[0].enabled);

    let other_owner = store.scoped_to("other-owner");
    assert!(other_owner
        .get_belief("belief-1")
        .await
        .expect("owner isolated belief")
        .is_none());
    assert!(other_owner
        .list_experiences("workspace", 10)
        .await
        .expect("owner isolated experiences")
        .is_empty());
}

#[tokio::test]
async fn cognitive_memory_tiers_use_owner_scoped_surreal_tables() {
    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open SurrealDB");
    let store = SurrealMemoryStore::new(engine);
    let repository = store.scoped_to("cognitive-owner");
    let now = chrono::Utc::now().to_rfc3339();

    repository
        .insert_episodic(&phoenix_storage::EpisodicRow {
            id: "episode-1".into(),
            scope: "workspace".into(),
            trace: "{}".into(),
            content: "A build failed before the lockfile was refreshed".into(),
            outcome: Some("retry succeeded".into()),
            strength: 0.8,
            sources: "[\"run-1\"]".into(),
            created_at: now.clone(),
            expires_at: None,
        })
        .await
        .expect("insert episodic memory");
    assert_eq!(
        repository
            .list_episodic("workspace", 10)
            .await
            .expect("list episodes")[0]
            .id,
        "episode-1"
    );

    repository
        .insert_semantic(&phoenix_storage::SemanticRow {
            id: "fact-1".into(),
            scope: "workspace".into(),
            subject: "SurrealDB".into(),
            predicate: Some("provides".into()),
            object: Some("native graph relations".into()),
            content: "SurrealDB provides native graph relations".into(),
            state: "asserted".into(),
            confidence: 0.9,
            sources: "[\"doc-1\"]".into(),
            created_at: now.clone(),
            updated_at: None,
            superseded_by: None,
        })
        .await
        .expect("insert semantic memory");
    assert!(repository
        .update_semantic("fact-1", "contested", Some(0.4))
        .await
        .expect("revise semantic memory"));
    let facts = repository
        .list_semantic("workspace", 10)
        .await
        .expect("list semantic memories");
    assert_eq!(facts[0].state, "contested");
    assert_eq!(facts[0].confidence, 0.4);

    repository
        .insert_semantic(&phoenix_storage::SemanticRow {
            id: "fact-2".into(),
            scope: "workspace".into(),
            subject: "SurrealDB".into(),
            predicate: Some("provides".into()),
            object: Some("transactions".into()),
            content: "SurrealDB provides transactions".into(),
            state: "asserted".into(),
            confidence: 0.8,
            sources: "[]".into(),
            created_at: now.clone(),
            updated_at: None,
            superseded_by: None,
        })
        .await
        .expect("insert second semantic memory");
    repository
        .update_semantic_states(
            "workspace",
            &[
                ("fact-1".into(), "contested".into(), "superseded".into(), Some("fact-2".into())),
                ("fact-2".into(), "asserted".into(), "asserted".into(), None),
            ],
            &[phoenix_storage::SemanticConflictRow {
                id: "semantic-conflict-evidence-1".into(),
                scope: "workspace".into(),
                subject: "SurrealDB".into(),
                predicate: "provides".into(),
                record_a: "fact-1".into(),
                record_b: "fact-2".into(),
                detail: "supersession selected fact-2".into(),
                outcome: "superseded".into(),
                created_at: now.clone(),
            }],
        )
        .await
        .expect("atomically reconcile semantic memory states");
    let facts = repository
        .list_semantic("workspace", 10)
        .await
        .expect("read reconciled semantic memories");
    assert!(facts.iter().any(|fact| fact.id == "fact-1" && fact.state == "superseded"));
    assert!(facts.iter().any(|fact| fact.id == "fact-1" && fact.superseded_by.as_deref() == Some("fact-2")));
    assert!(facts.iter().any(|fact| fact.id == "fact-2" && fact.state == "asserted"));
    let evidence = repository.list_semantic_conflicts("workspace", 10).await.expect("list semantic conflict evidence");
    assert_eq!(evidence.len(), 1);
    assert_eq!(evidence[0].record_b, "fact-2");
    let other_owner = store.scoped_to("other-cognitive-owner");
    assert!(other_owner.list_semantic_conflicts("workspace", 10).await.expect("other owner evidence view").is_empty());
    assert!(repository
        .update_semantic_states(
            "workspace",
            &[
                ("fact-2".into(), "asserted".into(), "contested".into(), None),
                ("fact-1".into(), "asserted".into(), "refuted".into(), None),
            ],
            &[],
        )
        .await
        .is_err());
    let unchanged = repository
        .list_semantic("workspace", 10)
        .await
        .expect("read state after rejected stale reconciliation");
    assert!(unchanged.iter().any(|fact| fact.id == "fact-1" && fact.state == "superseded"));
    assert!(unchanged.iter().any(|fact| fact.id == "fact-2" && fact.state == "asserted"));

    repository
        .insert_procedural(&phoenix_storage::ProceduralRow {
            id: "procedure-1".into(),
            scope: "workspace".into(),
            skill_id: "cargo-fix".into(),
            title: "Refresh a dependency lockfile".into(),
            steps: "[]".into(),
            success_count: 2,
            failure_count: 0,
            created_at: now.clone(),
            updated_at: None,
        })
        .await
        .expect("insert procedural memory");
    assert_eq!(
        repository
            .list_procedural("workspace")
            .await
            .expect("list procedures")[0]
            .skill_id,
        "cargo-fix"
    );

    repository
        .set_working(
            "working-1",
            "workspace",
            "task-1",
            "current_step",
            "run cargo check",
            None,
        )
        .await
        .expect("set working memory");
    repository
        .set_working(
            "working-2",
            "workspace",
            "task-2",
            "current_step",
            "keep this unrelated task state",
            None,
        )
        .await
        .expect("set second working-memory entry");
    assert_eq!(
        repository
            .list_working("workspace")
            .await
            .expect("list working memory")[0]
            .value,
        "run cargo check"
    );
    assert!(repository
        .delete_working("workspace", "working-1")
        .await
        .expect("delete one working-memory entry"));
    assert_eq!(
        repository
            .list_working("workspace")
            .await
            .expect("list remaining working memory")[0]
            .task_id,
        "task-2"
    );

    repository
        .insert_prospective(&phoenix_storage::ProspectiveRow {
            id: "intention-1".into(),
            scope: "workspace".into(),
            intent: "review the changed schema".into(),
            state: "pending".into(),
            trigger: "after tests".into(),
            due_at: None,
            created_at: now,
            completed_at: None,
        })
        .await
        .expect("insert prospective memory");
    assert_eq!(
        repository
            .list_prospective("workspace")
            .await
            .expect("list intentions")
            .len(),
        1
    );
    assert!(repository
        .resolve_prospective("intention-1", "completed")
        .await
        .expect("resolve intention"));
    assert!(!repository
        .resolve_prospective("intention-1", "completed")
        .await
        .expect("one-shot resolution"));
    assert_eq!(
        repository
            .clear_working("workspace")
            .await
            .expect("clear working memory"),
        1
    );

    let other = store.scoped_to("another-owner");
    assert!(other
        .list_episodic("workspace", 10)
        .await
        .expect("isolated episodes")
        .is_empty());
    assert!(other
        .list_semantic("workspace", 10)
        .await
        .expect("isolated facts")
        .is_empty());
    assert!(other
        .list_procedural("workspace")
        .await
        .expect("isolated procedures")
        .is_empty());
    assert!(other
        .list_working("workspace")
        .await
        .expect("isolated working memory")
        .is_empty());
    assert!(other
        .list_prospective("workspace")
        .await
        .expect("isolated intentions")
        .is_empty());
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
async fn a_keyed_write_supersedes_the_record_it_replaces() {
    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("the engine opens");
    let store = SurrealMemoryStore::new(engine);

    let mut old = record("mem-old", "semantic", "the user lives in London", None);
    old.key = Some("user.home".to_string());
    store.write(&old).await.expect("the old record is written");

    let mut new = record("mem-new", "semantic", "the user lives in Lisbon", None);
    new.key = Some("user.home".to_string());
    store.write(&new).await.expect("the replacement is written");

    // Nothing called `supersede`: the trigger on `memory_item` is what enforces the
    // rule, inside the same commit as the write that breaks it.
    let replaced = store
        .get("mem-old")
        .await
        .expect("the old record reads")
        .expect("it is still there");
    assert_eq!(
        replaced.state, "superseded",
        "the trigger superseded the old record"
    );
    assert_eq!(replaced.superseded_by.as_deref(), Some("mem-new"));
    assert_eq!(
        replaced.content, "the user lives in London",
        "the history survives"
    );

    let live = store
        .get("mem-new")
        .await
        .expect("the new record reads")
        .expect("it is there");
    assert_eq!(live.state, "active", "the replacement stays live");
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

#[tokio::test]
async fn consolidation_review_state_round_trips_and_settles_once() {
    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("the engine opens");
    let store = SurrealMemoryStore::new(engine);
    let proposal = phoenix_storage::ConsolidationProposalRow {
        id: "proposal-1".into(),
        scope: "workspace".into(),
        plan: r#"{"operations":[{"kind":"supersede","record_id":"memory-1"}]}"#.into(),
        status: "pending".into(),
        note: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        applied_at: None,
    };

    store
        .insert_consolidation_proposal("owner-1", &proposal)
        .await
        .expect("the proposal is stored");
    assert!(store
        .insert_consolidation_proposal("owner-2", &proposal)
        .await
        .is_err());
    let stored = store
        .get_consolidation_proposal("owner-1", &proposal.id)
        .await
        .expect("the proposal reads")
        .expect("the proposal exists");
    assert_eq!(stored.id, proposal.id);
    assert_eq!(stored.scope, proposal.scope);
    assert_eq!(stored.plan, proposal.plan);
    assert_eq!(stored.status, proposal.status);
    assert!(!stored.created_at.is_empty());
    assert!(store
        .get_consolidation_proposal("owner-2", &proposal.id)
        .await
        .expect("other owners can query safely")
        .is_none());
    assert_eq!(
        store
            .list_consolidation_proposals("owner-1", "workspace", Some("pending"), 10)
            .await
            .expect("pending proposals list")
            .len(),
        1
    );
    assert!(store
        .list_consolidation_proposals("owner-2", "workspace", Some("pending"), 10)
        .await
        .expect("other owners receive no proposals")
        .is_empty());
    assert!(!store
        .resolve_consolidation_proposal("owner-2", &proposal.id, "applied", None)
        .await
        .expect("another owner cannot resolve the proposal"));
    assert!(store
        .resolve_consolidation_proposal("owner-1", &proposal.id, "applied", Some("reviewed"))
        .await
        .expect("the plan settles"));
    let settled = store
        .get_consolidation_proposal("owner-1", &proposal.id)
        .await
        .expect("the settled proposal reads")
        .expect("the proposal remains auditable");
    assert_eq!(settled.status, "applied");
    assert_eq!(settled.note.as_deref(), Some("reviewed"));
    assert!(settled.applied_at.is_some());
    assert!(!store
        .resolve_consolidation_proposal("owner-1", &proposal.id, "rejected", None)
        .await
        .expect("a repeated settlement is a no-op"));
}

#[tokio::test]
async fn conflict_review_keeps_both_sources_and_resolution() {
    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("the engine opens");
    let store = SurrealMemoryStore::new(engine);
    let conflict = phoenix_storage::MemoryConflictRow {
        id: "conflict-1".into(),
        scope: "workspace".into(),
        subject: "preferred_language".into(),
        predicate: Some("prefers".into()),
        record_a: "memory-a".into(),
        record_b: "memory-b".into(),
        detail: "two sources disagree".into(),
        status: "open".into(),
        resolution: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        resolved_at: None,
    };
    store
        .insert_memory_conflict("owner-1", &conflict)
        .await
        .expect("the conflict is stored");
    assert!(store
        .insert_memory_conflict("owner-2", &conflict)
        .await
        .is_err());
    let listed = store
        .list_memory_conflicts("owner-1", "workspace", Some("open"), 10)
        .await
        .expect("open conflicts list");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].record_a, "memory-a");
    assert_eq!(listed[0].record_b, "memory-b");
    assert!(store
        .list_memory_conflicts("owner-2", "workspace", Some("open"), 10)
        .await
        .expect("other owners receive no conflicts")
        .is_empty());
    assert!(!store
        .resolve_memory_conflict("owner-2", &conflict.id, "resolved", "unauthorized")
        .await
        .expect("another owner cannot resolve the conflict"));
    assert!(store
        .resolve_memory_conflict("owner-1", &conflict.id, "resolved", "kept memory-a")
        .await
        .expect("the conflict resolves"));
    let resolved = store
        .list_memory_conflicts("owner-1", "workspace", Some("resolved"), 10)
        .await
        .expect("resolved conflicts list");
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].resolution.as_deref(), Some("kept memory-a"));
    assert!(resolved[0].resolved_at.is_some());
    assert!(!store
        .resolve_memory_conflict("owner-1", &conflict.id, "resolved", "duplicate")
        .await
        .expect("a repeated resolution is a no-op"));
}
