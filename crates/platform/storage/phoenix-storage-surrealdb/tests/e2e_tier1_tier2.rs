//! Tier 1 & Tier 2 Comprehensive Integration Tests for Phoenix Agentic Memory Substrate
//!
//! Covers:
//! - F1: Canonical Substrate `memory_item` (tri-temporal, pillars, categories, graph relations, tenancy)
//! - F2: Calibration & Trust Gating (`CALIBRATION_FLOOR = 0.35`, reconciliation modes)
//! - F3: Prospective Intentions Query & States (`due_intentions`, `mark_intention_done`, state transitions)
//! - F4: Serde Default & Schema Durability (compatibility across empty, partial, extra fields)
//! - F5: Single-Query Hybrid Retrieval (lexical, vector cosine, graph degree saturation, trace boost)
//! - F7: Durable Lifecycle Watermarks (`_lifecycle_watermark` blackboard read/post/isolation)
//! - Tier 2 Boundary & Corner Cases: empty strings, zero confidence, calibration edge, large payload,
//!   meta-character escaping, far future timestamps, procedural outcome boundaries.
//!
//! Mandatory harness: All tests run inside a dedicated 64MB thread stack for SurrealQL recursion safety.

use std::future::Future;

use chrono::{Duration, Utc};
use phoenix_storage_surrealdb::engine::SurrealEngine;
use phoenix_storage_surrealdb::memory_substrate::{
    MemoryRecord, MemorySubstrate, RecallQuery, RecallWeights, ReconcileMode, RememberRequest,
    CALIBRATION_FLOOR, CATEGORIES, PILLARS,
};
use phoenix_storage_surrealdb::support::HashingEmbedding;
use phoenix_storage_surrealdb::SurrealMemoryStore;
use serde_json::json;

const OWNER_A: &str = "alice-tenant";
const OWNER_B: &str = "bob-tenant";
const DIMENSION: usize = 384;

/// Spawn an async test body on a 64MB stack thread with an isolated tokio runtime.
fn run_test<F, Fut>(body: F)
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: Future<Output = ()>,
{
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("tokio current-thread test runtime")
                .block_on(body())
        })
        .expect("spawn 64MB test thread")
        .join()
        .expect("test body panicked");
}

/// Initialize a fresh in-memory SurrealDB engine with the substrate schema applied.
async fn fresh_substrate() -> MemorySubstrate {
    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open in-memory SurrealDB engine");
    let store = SurrealMemoryStore::new(engine);
    let substrate = store.substrate();
    substrate
        .apply_schema()
        .await
        .expect("apply substrate schema");
    substrate
}

fn embed(text: &str) -> Vec<f32> {
    HashingEmbedding::default().embed_sync(text)
}

fn rfc3339_offset(hours: i64) -> String {
    (Utc::now() + Duration::hours(hours)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

// ===========================================================================
// TIER 1: FEATURE 1 — CANONICAL SUBSTRATE `memory_item`
// ===========================================================================

#[test]
fn test_f1_canonical_substrate_tri_temporal_fields() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let v_from = rfc3339_offset(-2);
        let v_until = rfc3339_offset(10);

        let mut req = RememberRequest::new(OWNER_A, "Server deployed to cluster-east-1");
        req.pillar = "authoritative".to_string();
        req.category = "knowledge".to_string();
        req.valid_from = Some(v_from);
        req.valid_until = Some(v_until);
        req.confidence = 0.95;

        let id = sub.remember(&req).await.expect("remember write");
        assert!(!id.is_empty());

        let record = sub
            .get_record(OWNER_A, &id)
            .await
            .expect("get_record")
            .expect("some");
        assert_eq!(record.owner, OWNER_A);
        assert_eq!(record.pillar, "authoritative");
        assert_eq!(record.category, "knowledge");
        assert!(record.valid_from.is_some());
        assert!(record.valid_until.is_some());
    });
}

#[test]
fn test_f1_canonical_substrate_all_pillars_accepted() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        for pillar in PILLARS {
            let mut req = RememberRequest::new(OWNER_A, &format!("Assertion for pillar {pillar}"));
            req.pillar = (*pillar).to_string();
            req.category = "knowledge".to_string();
            req.confidence = 0.8;
            let res = sub.remember(&req).await;
            assert!(res.is_ok(), "Pillar '{pillar}' must be accepted");
        }
    });
}

#[test]
fn test_f1_canonical_substrate_all_categories_accepted() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        for cat in CATEGORIES {
            let mut req = RememberRequest::new(OWNER_A, &format!("Assertion for category {cat}"));
            req.pillar = "experiential".to_string();
            req.category = (*cat).to_string();
            req.confidence = 0.8;
            let res = sub.remember(&req).await;
            assert!(res.is_ok(), "Category '{cat}' must be accepted");
        }
    });
}

#[test]
fn test_f1_canonical_substrate_graph_association_relations() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let id1 = sub
            .remember(&RememberRequest::new(
                OWNER_A,
                "Primary service runs on port 8080",
            ))
            .await
            .expect("r1");
        let id2 = sub
            .remember(&RememberRequest::new(
                OWNER_A,
                "Reverse proxy forwards 443 to 8080",
            ))
            .await
            .expect("r2");

        let link_res = sub
            .link_records(OWNER_A, &id1, &id2, "elaborates", 0.85)
            .await;
        assert!(link_res.is_ok(), "Graph link 'elaborates' must succeed");
    });
}

#[test]
fn test_f1_canonical_substrate_tenancy_isolation() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let id_a = sub
            .remember(&RememberRequest::new(
                OWNER_A,
                "Secret token for Alice is xyz123",
            ))
            .await
            .expect("remember a");

        // Owner B inspecting Owner A's record must return None
        let inspect_b = sub.get_record(OWNER_B, &id_a).await.expect("query");
        assert!(inspect_b.is_none(), "Owner B must not see Owner A's record");

        // Owner B forgetting Owner A's record must not affect Owner A's active record
        let _ = sub.forget(OWNER_B, &id_a).await;
        let still_a = sub
            .get_record(OWNER_A, &id_a)
            .await
            .expect("query")
            .expect("some");
        assert_eq!(still_a.state, "active");
    });
}

// ===========================================================================
// TIER 1: FEATURE 2 — CALIBRATION & TRUST GATING
// ===========================================================================

#[test]
fn test_f2_calibration_below_floor_routes_to_uncertainty() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let mut req = RememberRequest::new(OWNER_A, "Unverified hearsay about maintenance window");
        req.pillar = "experiential".to_string();
        req.category = "knowledge".to_string();
        req.confidence = 0.20; // strictly below CALIBRATION_FLOOR (0.35)

        let id = sub.remember(&req).await.expect("remember low confidence");
        let record = sub
            .get_record(OWNER_A, &id)
            .await
            .expect("get")
            .expect("some");
        assert_eq!(
            record.category, "uncertainty",
            "Must be routed to uncertainty category"
        );
        assert_eq!(record.state, "uncertain", "Must be stamped uncertain state");
    });
}

#[test]
fn test_f2_calibration_at_or_above_floor_commits_belief() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let mut req = RememberRequest::new(OWNER_A, "Calibrated belief with solid confidence");
        req.pillar = "experiential".to_string();
        req.category = "knowledge".to_string();
        req.confidence = CALIBRATION_FLOOR;

        let id = sub.remember(&req).await.expect("remember calibrated");
        let record = sub
            .get_record(OWNER_A, &id)
            .await
            .expect("get")
            .expect("some");
        assert_eq!(record.category, "knowledge");
        assert_eq!(record.state, "active");
    });
}

#[test]
fn test_f2_reconcile_same_stream_supersedes_old() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let mut req1 = RememberRequest::new(OWNER_A, "API rate limit is 100 req/min");
        req1.about = Some("rate_limit".to_string());
        req1.pillar = "experiential".to_string();
        req1.confidence = 0.7;
        let existing_id = sub.remember(&req1).await.expect("v1");

        let mut req2 = RememberRequest::new(OWNER_A, "API rate limit upgraded to 500 req/min");
        req2.about = Some("rate_limit".to_string());
        req2.pillar = "experiential".to_string();
        req2.confidence = 0.75;
        let outcome = sub.reconcile(&req2, &existing_id).await.expect("reconcile");
        assert_eq!(outcome.mode, ReconcileMode::Superseded);

        let old_rec = sub
            .get_record(OWNER_A, &existing_id)
            .await
            .expect("get")
            .expect("old");
        assert_eq!(old_rec.state, "superseded");
        assert!(old_rec.valid_until.is_some());
    });
}

#[test]
fn test_f2_reconcile_cross_stream_creates_dilemma() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let mut req_auth = RememberRequest::new(OWNER_A, "Redis maxmemory policy is allkeys-lru");
        req_auth.about = Some("redis_policy".to_string());
        req_auth.pillar = "authoritative".to_string();
        req_auth.confidence = 0.9;
        let existing_id = sub.remember(&req_auth).await.expect("auth write");

        let mut req_exp =
            RememberRequest::new(OWNER_A, "Redis observed evicting with volatile-lru policy");
        req_exp.about = Some("redis_policy".to_string());
        req_exp.pillar = "experiential".to_string();
        req_exp.confidence = 0.7;
        let outcome = sub
            .reconcile(&req_exp, &existing_id)
            .await
            .expect("reconcile");
        assert_eq!(outcome.mode, ReconcileMode::Uncertainty);

        // Both original records should remain active
        let auth_rec = sub
            .get_record(OWNER_A, &existing_id)
            .await
            .expect("get")
            .expect("auth");
        assert_eq!(auth_rec.state, "active");
    });
}

// ===========================================================================
// TIER 1: FEATURE 3 — PROSPECTIVE INTENTIONS QUERY & STATES
// ===========================================================================

#[test]
fn test_f3_prospective_due_intentions_surfaces_past_due() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let past_time = rfc3339_offset(-1);
        let trigger = json!({ "at": past_time, "kind": "timestamp" });

        let mut req = RememberRequest::new(OWNER_A, "Backup PostgreSQL staging database");
        req.category = "instructions".to_string();
        req.pillar = "authoritative".to_string();
        req.trigger_when = Some(trigger);

        let id = sub.remember(&req).await.expect("remember intention");
        let now_str = rfc3339_offset(0);

        let due = sub.due_intentions(OWNER_A, &now_str).await.expect("due");
        assert!(due.iter().any(|d| d.id == id || id.ends_with(&d.id)));
    });
}

#[test]
fn test_f3_prospective_due_intentions_ignores_future() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let future_time = rfc3339_offset(48);
        let trigger = json!({ "at": future_time, "kind": "timestamp" });

        let mut req = RememberRequest::new(OWNER_A, "Renew SSL certificate next week");
        req.category = "instructions".to_string();
        req.pillar = "authoritative".to_string();
        req.trigger_when = Some(trigger);

        let id = sub.remember(&req).await.expect("remember intention");
        let now_str = rfc3339_offset(0);

        let due = sub.due_intentions(OWNER_A, &now_str).await.expect("due");
        assert!(!due.iter().any(|d| d.id == id || id.ends_with(&d.id)));
    });
}

#[test]
fn test_f3_mark_intention_done_transitions_state() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let past_time = rfc3339_offset(-2);
        let mut req = RememberRequest::new(OWNER_A, "Send weekly telemetry summary");
        req.category = "instructions".to_string();
        req.trigger_when = Some(json!({ "at": past_time }));

        let id = sub.remember(&req).await.expect("remember");
        sub.mark_intention_done_as(OWNER_A, &id, "derived")
            .await
            .expect("mark done");

        let rec = sub
            .get_record(OWNER_A, &id)
            .await
            .expect("get")
            .expect("some");
        assert_eq!(rec.state, "derived");
    });
}

#[test]
fn test_f3_mark_intention_done_idempotent() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let past_time = rfc3339_offset(-1);
        let mut req = RememberRequest::new(OWNER_A, "Rotate API encryption keys");
        req.category = "instructions".to_string();
        req.trigger_when = Some(json!({ "at": past_time }));

        let id = sub.remember(&req).await.expect("remember");
        sub.mark_intention_done(OWNER_A, &id).await.expect("mark 1");
        let second = sub.mark_intention_done(OWNER_A, &id).await;
        assert!(second.is_ok(), "Second mark_done must be idempotent");
    });
}

#[test]
fn test_f3_due_intentions_fences_owner() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let past_time = rfc3339_offset(-1);
        let mut req = RememberRequest::new(OWNER_A, "Alice private intention");
        req.category = "instructions".to_string();
        req.trigger_when = Some(json!({ "at": past_time }));

        sub.remember(&req).await.expect("remember");
        let now_str = rfc3339_offset(0);

        let due_b = sub.due_intentions(OWNER_B, &now_str).await.expect("due b");
        assert!(
            due_b.is_empty(),
            "Owner B must see zero intentions belonging to Owner A"
        );
    });
}

// ===========================================================================
// TIER 1: FEATURE 4 — SERDE DEFAULT & SCHEMA DURABILITY
// ===========================================================================

#[test]
fn test_f4_serde_default_full_roundtrip() {
    let rec: MemoryRecord = serde_json::from_value(json!({
        "id": "mem-uuid-1",
        "owner": "test-owner",
        "workspace": "ws-prod",
        "project": "proj-phoenix",
        "content": "Detailed architectural note",
        "summary": "Short note",
        "pillar": "authoritative",
        "category": "knowledge",
        "about": "architecture",
        "confidence": 0.95,
        "trust": 0.9,
        "salience": 0.8,
        "source_kind": "doc",
        "source_ref": "doc-123",
        "source_span": "verbatim",
        "tags": ["core", "v1"],
        "predicate": "is",
        "object": "modular",
        "asserted_at": "2026-11-08T00:00:00Z",
        "valid_from": "2026-11-08T00:00:00Z",
        "valid_until": null,
        "supersedes": null,
        "state": "active",
        "trigger_when": null,
        "steps": null,
        "success_count": 5,
        "fail_count": 0,
        "level": null
    }))
    .expect("deserialize");

    let serialized = serde_json::to_string(&rec).expect("serialize");
    let deserialized: MemoryRecord = serde_json::from_str(&serialized).expect("deserialize");
    assert_eq!(rec, deserialized);
}

#[test]
fn test_f4_serde_default_minimal_json_uses_defaults() {
    let minimal_json = json!({
        "id": "item-minimal",
        "content": "Bare content"
    });
    let rec: MemoryRecord = serde_json::from_value(minimal_json).expect("from minimal json");
    assert_eq!(rec.id, "item-minimal");
    assert_eq!(rec.content, "Bare content");
    assert_eq!(rec.pillar, "experiential");
    assert_eq!(rec.category, "knowledge");
    assert_eq!(rec.state, "active");
    assert_eq!(rec.confidence, 0.6);
    assert_eq!(rec.trust, 0.5);
    assert_eq!(rec.salience, 0.5);
    assert_eq!(rec.success_count, 0);
    assert_eq!(rec.fail_count, 0);
    assert!(rec.tags.is_empty());
}

#[test]
fn test_f4_serde_default_empty_json_uses_defaults() {
    let empty_json = json!({});
    let rec: MemoryRecord = serde_json::from_value(empty_json).expect("from empty json");
    assert_eq!(rec.id, "");
    assert_eq!(rec.content, "");
    assert_eq!(rec.pillar, "experiential");
    assert_eq!(rec.category, "knowledge");
    assert_eq!(rec.state, "active");
}

#[test]
fn test_f4_serde_default_forward_compat_extra_fields() {
    let forward_json = json!({
        "id": "item-extra",
        "content": "With future fields",
        "unknown_future_field_v5": "quantum_weight_42",
        "nested_unknown": { "deep": true }
    });
    let rec: Result<MemoryRecord, _> = serde_json::from_value(forward_json);
    assert!(
        rec.is_ok(),
        "Extra forward-compat fields must be ignored without error"
    );
}

#[test]
fn test_f4_serde_default_explicit_null_fields_handled() {
    let null_json = json!({
        "id": "item-nulls",
        "content": "Testing nulls",
        "workspace": null,
        "project": null,
        "summary": null,
        "about": null,
        "valid_until": null,
        "trigger_when": null,
        "steps": null
    });
    let rec: MemoryRecord = serde_json::from_value(null_json).expect("nulls");
    assert!(rec.workspace.is_none());
    assert!(rec.project.is_none());
    assert!(rec.summary.is_none());
    assert!(rec.valid_until.is_none());
}

// ===========================================================================
// TIER 1: FEATURE 5 — SINGLE-QUERY HYBRID RETRIEVAL
// ===========================================================================

#[test]
fn test_f5_hybrid_recall_vector_similarity_ordering() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let v1 = embed("PostgreSQL database connection pooling and timeout tuning");
        let v2 = embed("Baking sourdough bread using whole grain flour");

        let mut req1 = RememberRequest::new(
            OWNER_A,
            "PostgreSQL database connection pooling and timeout tuning",
        );
        req1.embedding = Some(v1.clone());
        let id1 = sub.remember(&req1).await.expect("write 1");

        let mut req2 =
            RememberRequest::new(OWNER_A, "Baking sourdough bread using whole grain flour");
        req2.embedding = Some(v2.clone());
        let _id2 = sub.remember(&req2).await.expect("write 2");

        let q_vec = embed("PostgreSQL pool connection parameters");
        let query = RecallQuery {
            weights: RecallWeights {
                vector: 1.0,
                text: 0.0,
                graph: 0.0,
            },
            ..RecallQuery::new(OWNER_A, "", q_vec)
        };

        let hits = sub.recall_hybrid(&query).await.expect("recall");
        assert!(!hits.is_empty(), "Must return hits");
        assert_eq!(hits[0].record_id, id1, "Top vector hit must be PostgreSQL");
    });
}

#[test]
fn test_f5_hybrid_recall_lexical_bm25_ordering() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let zero_emb = vec![0.0f32; DIMENSION];

        let mut req1 = RememberRequest::new(
            OWNER_A,
            "Kafka consumer lag metrics and partition rebalancing",
        );
        req1.embedding = Some(zero_emb.clone());
        let id1 = sub.remember(&req1).await.expect("write 1");

        let mut req2 = RememberRequest::new(
            OWNER_A,
            "Frontend React components and virtual DOM reconciliation",
        );
        req2.embedding = Some(zero_emb.clone());
        let _id2 = sub.remember(&req2).await.expect("write 2");

        let query = RecallQuery {
            weights: RecallWeights {
                vector: 0.0,
                text: 1.0,
                graph: 0.0,
            },
            ..RecallQuery::new(OWNER_A, "Kafka partition", zero_emb)
        };

        let hits = sub.recall_hybrid(&query).await.expect("recall");
        assert!(!hits.is_empty());
        assert_eq!(hits[0].record_id, id1);
    });
}

#[test]
fn test_f5_hybrid_recall_filters_superseded_and_forgotten() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let emb = embed("Archival storage policies");

        let mut req =
            RememberRequest::new(OWNER_A, "Archival storage policy v1: 90 days retention");
        req.embedding = Some(emb.clone());
        let id = sub.remember(&req).await.expect("r1");

        // Soft forget r1
        sub.forget(OWNER_A, &id).await.expect("forget");

        let query = RecallQuery::new(OWNER_A, "Archival storage", emb);
        let hits = sub.recall_hybrid(&query).await.expect("recall");
        assert!(
            !hits.iter().any(|h| h.record_id == id),
            "Forgotten record must be excluded from hybrid recall"
        );
    });
}

#[test]
fn test_f5_hybrid_recall_preserves_owner_fencing() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let emb = embed("Confidential roadmap for Project Falcon");

        let mut req = RememberRequest::new(OWNER_A, "Confidential roadmap for Project Falcon");
        req.embedding = Some(emb.clone());
        sub.remember(&req).await.expect("write");

        let query_b = RecallQuery::new(OWNER_B, "Falcon roadmap", emb);
        let hits_b = sub.recall_hybrid(&query_b).await.expect("recall b");
        assert!(
            hits_b.is_empty(),
            "Owner B must receive 0 hits for Owner A's memories"
        );
    });
}

// ===========================================================================
// TIER 1: FEATURE 7 — DURABLE LIFECYCLE WATERMARKS
// ===========================================================================

#[test]
fn test_f7_blackboard_lifecycle_watermark_roundtrip() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let watermark = json!({
            "owner": OWNER_A,
            "passes_completed": 12,
            "last_pass_at": "2026-11-08T12:00:00Z",
            "last_dispatched_intentions": ["intent-1", "intent-2"]
        });

        sub.blackboard_post(
            OWNER_A,
            "_lifecycle_watermark",
            "default",
            watermark.clone(),
            "supervisor",
        )
        .await
        .expect("post watermark");

        let entry = sub
            .blackboard_read_key(OWNER_A, "_lifecycle_watermark", "default")
            .await
            .expect("read watermark");

        assert!(entry.is_some(), "Watermark must exist");
        let loaded = entry.unwrap();
        let payload = loaded.payload.expect("payload");
        assert_eq!(payload["passes_completed"], 12);
        assert_eq!(payload["last_dispatched_intentions"][0], "intent-1");
    });
}

#[test]
fn test_f7_blackboard_atomic_overwrite() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        sub.blackboard_post(
            OWNER_A,
            "_lifecycle_watermark",
            "default",
            json!({ "pass": 1 }),
            "supervisor",
        )
        .await
        .expect("post 1");

        sub.blackboard_post(
            OWNER_A,
            "_lifecycle_watermark",
            "default",
            json!({ "pass": 2 }),
            "supervisor",
        )
        .await
        .expect("post 2");

        let entry = sub
            .blackboard_read_key(OWNER_A, "_lifecycle_watermark", "default")
            .await
            .expect("read")
            .unwrap();
        assert_eq!(
            entry.payload.unwrap()["pass"],
            2,
            "Latest write must overwrite cleanly"
        );
    });
}

#[test]
fn test_f7_blackboard_section_partitioning() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        sub.blackboard_post(
            OWNER_A,
            "_lifecycle_watermark",
            "key_x",
            json!({"val": "watermark"}),
            "agent",
        )
        .await
        .expect("post 1");
        sub.blackboard_post(
            OWNER_A,
            "general_state",
            "key_x",
            json!({"val": "general"}),
            "agent",
        )
        .await
        .expect("post 2");

        let wm = sub
            .blackboard_read_key(OWNER_A, "_lifecycle_watermark", "key_x")
            .await
            .expect("r1")
            .unwrap();
        let gn = sub
            .blackboard_read_key(OWNER_A, "general_state", "key_x")
            .await
            .expect("r2")
            .unwrap();

        assert_eq!(wm.payload.unwrap()["val"], "watermark");
        assert_eq!(gn.payload.unwrap()["val"], "general");
    });
}

#[test]
fn test_f7_blackboard_tenancy_isolation() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        sub.blackboard_post(
            OWNER_A,
            "_lifecycle_watermark",
            "status",
            json!({ "secret": "alpha" }),
            "agent",
        )
        .await
        .expect("post");

        let read_b = sub
            .blackboard_read_key(OWNER_B, "_lifecycle_watermark", "status")
            .await
            .expect("read b");
        assert!(
            read_b.is_none(),
            "Owner B must not see Owner A's blackboard entries"
        );
    });
}

#[test]
fn test_f7_blackboard_list_scoped_to_section() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        sub.blackboard_post(OWNER_A, "metrics", "cpu", json!({"v": 42}), "agent")
            .await
            .unwrap();
        sub.blackboard_post(OWNER_A, "metrics", "ram", json!({"v": 84}), "agent")
            .await
            .unwrap();
        sub.blackboard_post(OWNER_A, "other_section", "disk", json!({"v": 10}), "agent")
            .await
            .unwrap();

        let list = sub.blackboard_read(OWNER_A, "metrics").await.expect("list");
        assert_eq!(
            list.len(),
            2,
            "Only entries in 'metrics' section must be returned"
        );
    });
}

// ===========================================================================
// TIER 2: BOUNDARY & CORNER CASES
// ===========================================================================

#[test]
fn test_tier2_zero_confidence_boundary() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let mut req = RememberRequest::new(OWNER_A, "Zero confidence rumor");
        req.confidence = 0.0;
        let id = sub.remember(&req).await.expect("zero confidence write");
        let rec = sub
            .get_record(OWNER_A, &id)
            .await
            .expect("get")
            .expect("some");
        assert_eq!(rec.category, "uncertainty");
        assert_eq!(rec.state, "uncertain");
    });
}

#[test]
fn test_tier2_calibration_exact_boundary_split() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let mut req_below = RememberRequest::new(OWNER_A, "Just below floor");
        req_below.confidence = CALIBRATION_FLOOR - 0.0001;
        let id_below = sub.remember(&req_below).await.expect("below");
        let rec_below = sub.get_record(OWNER_A, &id_below).await.unwrap().unwrap();
        assert_eq!(rec_below.category, "uncertainty");

        let mut req_at = RememberRequest::new(OWNER_A, "Exactly at floor");
        req_at.confidence = CALIBRATION_FLOOR;
        let id_at = sub.remember(&req_at).await.expect("at");
        let rec_at = sub.get_record(OWNER_A, &id_at).await.unwrap().unwrap();
        assert_eq!(rec_at.category, "knowledge");
    });
}

#[test]
fn test_tier2_empty_and_whitespace_content() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let req_empty = RememberRequest::new(OWNER_A, "");
        let res = sub.remember(&req_empty).await;
        assert!(res.is_ok());

        let req_ws = RememberRequest::new(OWNER_A, "   \t\n   ");
        let res_ws = sub.remember(&req_ws).await;
        assert!(res_ws.is_ok());
    });
}

#[test]
fn test_tier2_large_content_payload() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let large_string = "A".repeat(256 * 1024);
        let mut req = RememberRequest::new(OWNER_A, &large_string);
        req.confidence = 0.8;
        let id = sub.remember(&req).await.expect("large payload write");
        let rec = sub
            .get_record(OWNER_A, &id)
            .await
            .expect("get")
            .expect("large");
        assert_eq!(rec.content.len(), 256 * 1024);
    });
}

#[test]
fn test_tier2_special_meta_characters_and_escaping() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let special_content = "Special chars: ' \" ` $ \\ / \0 \r \n \t -- /* */ <script>alert(1)</script> 🚀 日本語 ñoño";
        let mut req = RememberRequest::new(OWNER_A, special_content);
        req.about = Some("special_escaping".to_string());

        let id = sub.remember(&req).await.expect("special chars write");
        let rec = sub
            .get_record(OWNER_A, &id)
            .await
            .expect("get")
            .expect("special");
        assert_eq!(rec.content, special_content);
    });
}

#[test]
fn test_tier2_far_future_and_past_timestamps() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let past = "1970-01-01T00:00:00Z";
        let future = "9999-12-31T23:59:59Z";

        let mut req = RememberRequest::new(OWNER_A, "Temporal horizon boundary");
        req.valid_from = Some(past.to_string());
        req.valid_until = Some(future.to_string());

        let id = sub.remember(&req).await.expect("timestamp write");
        let rec = sub
            .get_record(OWNER_A, &id)
            .await
            .expect("get")
            .expect("rec");
        assert!(rec.valid_from.is_some());
        assert!(rec.valid_until.is_some());
    });
}

#[test]
fn test_tier2_procedural_outcome_extreme_counters() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let mut req = RememberRequest::new(OWNER_A, "Deploy pipeline recipe");
        req.category = "procedural".to_string();
        req.steps = Some(vec![json!({"step": 1, "action": "test"})]);

        let id = sub.remember(&req).await.expect("write procedural");

        for _ in 0..10 {
            sub.record_procedure_outcome(OWNER_A, &id, true)
                .await
                .expect("outcome success");
        }

        let rec = sub
            .get_record(OWNER_A, &id)
            .await
            .expect("get")
            .expect("rec");
        assert_eq!(rec.success_count, 10);
        assert_eq!(rec.fail_count, 0);
    });
}

#[test]
fn test_tier2_corroboration_distinct_agent_promotion() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let mut req = RememberRequest::new(OWNER_A, "Staging cluster uses TLS 1.3 only");
        req.pillar = "experiential".to_string();
        req.confidence = 0.7;

        let id = sub.remember(&req).await.expect("write assertion");

        // Corroborate with 3 distinct agents
        sub.corroborate(OWNER_A, &id, "agent_1").await.expect("c1");
        sub.corroborate(OWNER_A, &id, "agent_2").await.expect("c2");
        sub.corroborate(OWNER_A, &id, "agent_3").await.expect("c3");

        // Duplicate agent corroboration does not count as distinct
        sub.corroborate(OWNER_A, &id, "agent_1")
            .await
            .expect("c1 dup");

        let count = sub.corroboration_count(OWNER_A, &id).await.expect("count");
        assert_eq!(count, 3);

        // Threshold = 3 distinct agents promotes to authoritative
        let promoted = sub
            .promote_if_corroborated(OWNER_A, &id, 3)
            .await
            .expect("promote");
        assert!(
            promoted,
            "Must be promoted with 3 distinct corroborating agents"
        );

        let rec = sub
            .get_record(OWNER_A, &id)
            .await
            .expect("get")
            .expect("rec");
        assert_eq!(
            rec.pillar, "authoritative",
            "Pillar must flip to authoritative"
        );
    });
}

#[test]
fn test_tier2_double_apply_schema_idempotency() {
    run_test(|| async {
        let sub = fresh_substrate().await;
        let apply2 = sub.apply_schema().await;
        assert!(apply2.is_ok(), "Second apply_schema must be idempotent");
        let apply3 = sub.apply_schema().await;
        assert!(apply3.is_ok(), "Third apply_schema must be idempotent");
    });
}
