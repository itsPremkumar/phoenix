//! Contract tests for the durable capability ledger.
//!
//! These assert the guarantees every parity capability relies on: owner isolation,
//! optimistic concurrency, monotonic per-record journal sequences, deletion scoping,
//! and that the reversible migration really removes and restores the schema.
//!
//! Run with: `cargo test -p phoenix-storage-surrealdb --test capability_ledger`

use phoenix_storage::capability_ledger::CapabilityLedger;
use phoenix_storage_surrealdb::{SurrealCapabilityLedger, SurrealEngine};
use serde_json::json;

const DOWN: &str = include_str!("../../../migrations/surreal/0072_capability_ledger.down.surql");
const UP: &str = include_str!("../../../migrations/surreal/0072_capability_ledger.up.surql");
const THREAD_QUERY_DOWN: &str = include_str!("../../../migrations/surreal/0076_capability_thread_query.down.surql");
const THREAD_QUERY_UP: &str = include_str!("../../../migrations/surreal/0076_capability_thread_query.up.surql");
const RECOVERY_INDEX_DOWN: &str = include_str!("../../../migrations/surreal/0077_capability_recovery_index.down.surql");
const RECOVERY_INDEX_UP: &str = include_str!("../../../migrations/surreal/0077_capability_recovery_index.up.surql");

async fn ledger(owner: &str) -> SurrealCapabilityLedger {
    let engine = SurrealEngine::open_in_memory().await.expect("in-memory engine");
    SurrealCapabilityLedger::new(engine, owner)
}

#[tokio::test]
async fn put_get_and_list_round_trip() {
    let ledger = ledger("owner-a").await;
    let created = ledger
        .put("completion_scope", "scope-1", "draft", json!({"title": "ship it"}), Some(0))
        .await
        .expect("create");
    assert_eq!(created.version, 1);
    assert_eq!(created.state, "draft");
    assert_eq!(created.body["title"], json!("ship it"));

    let fetched = ledger.get("completion_scope", "scope-1").await.expect("get").expect("present");
    assert_eq!(fetched.record_id, "scope-1");
    assert_eq!(fetched.owner_id, "owner-a");

    let listed = ledger.list("completion_scope", None, 10).await.expect("list");
    assert_eq!(listed.len(), 1);
}

#[tokio::test]
async fn thread_filtered_list_is_owner_scoped_and_filters_before_limit() {
    let owner_a = ledger("owner-a").await;
    let owner_b = owner_a.scoped_to("owner-b");
    owner_a
        .put("thread_subagent_batch", "batch-other", "queued", json!({"thread_id":"thread-b"}), Some(0))
        .await
        .expect("create other thread batch");
    owner_a
        .put("thread_subagent_batch", "batch-target", "queued", json!({"thread_id":"thread-a"}), Some(0))
        .await
        .expect("create target thread batch");
    owner_b
        .put("thread_subagent_batch", "batch-private", "queued", json!({"thread_id":"thread-a"}), Some(0))
        .await
        .expect("create private batch");

    let listed = owner_a
        .list_by_thread_id("thread_subagent_batch", "thread-a", 1)
        .await
        .expect("list target thread batches");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].record_id, "batch-target");

    let private = owner_b
        .list_by_thread_id("thread_subagent_batch", "thread-a", 10)
        .await
        .expect("list owner b batches");
    assert_eq!(private.len(), 1);
    assert_eq!(private[0].record_id, "batch-private");
}

#[tokio::test]
async fn recovery_scan_is_state_filtered_paginated_and_returns_owner_identity() {
    let owner_a = ledger("owner-a").await;
    let owner_b = owner_a.scoped_to("owner-b");
    owner_a
        .put("thread_subagent_batch", "batch-a", "queued", json!({"thread_id":"thread-a"}), Some(0))
        .await
        .expect("create owner a batch");
    owner_b
        .put("thread_subagent_batch", "batch-b", "queued", json!({"thread_id":"thread-b"}), Some(0))
        .await
        .expect("create owner b batch");
    owner_b
        .put("thread_subagent_batch", "batch-done", "completed", json!({"thread_id":"thread-c"}), Some(0))
        .await
        .expect("create completed batch");

    let first = owner_a
        .list_all_owners_for_recovery("thread_subagent_batch", "queued", 0, 1)
        .await
        .expect("first recovery page");
    let second = owner_a
        .list_all_owners_for_recovery("thread_subagent_batch", "queued", 1, 1)
        .await
        .expect("second recovery page");
    assert_eq!(first.len(), 1);
    assert_eq!(second.len(), 1);
    assert_ne!(first[0].owner_id, second[0].owner_id);
    assert!(first.iter().chain(second.iter()).all(|row| row.state == "queued"));
}

#[tokio::test]
async fn owners_cannot_see_each_others_records() {
    let owner_a = ledger("owner-a").await;
    let owner_b = ledger("owner-b").await;
    owner_a
        .put("mission", "m-1", "planned", json!({}), Some(0))
        .await
        .expect("create as a");

    assert!(owner_b.get("mission", "m-1").await.expect("get as b").is_none());
    assert!(owner_b.list("mission", None, 10).await.expect("list as b").is_empty());
    assert!(!owner_b.delete("mission", "m-1").await.expect("delete as b"));
    assert!(owner_a.get("mission", "m-1").await.expect("still there").is_some());
}

#[tokio::test]
async fn stale_version_is_rejected() {
    let ledger = ledger("owner-a").await;
    ledger
        .put("harness_bundle", "b-1", "draft", json!({"n": 1}), Some(0))
        .await
        .expect("create");

    // A write that claims the wrong version must fail rather than overwrite.
    let conflict = ledger
        .put("harness_bundle", "b-1", "promoted", json!({"n": 2}), Some(7))
        .await;
    let message = conflict.expect_err("stale version must be refused").to_string();
    assert!(message.contains("version_conflict"), "unexpected error: {message}");

    // The correct version succeeds and advances the record.
    let updated = ledger
        .put("harness_bundle", "b-1", "promoted", json!({"n": 2}), Some(1))
        .await
        .expect("update");
    assert_eq!(updated.version, 2);
    assert_eq!(updated.state, "promoted");
}

#[tokio::test]
async fn journal_sequence_is_monotonic_per_record() {
    let ledger = ledger("owner-a").await;
    ledger
        .put("company_board", "board", "active", json!({"cards": []}), Some(0))
        .await
        .expect("create");

    for expected in 1..=3u64 {
        let event = ledger
            .append_event("company_board", "board", "card_created", json!({"n": expected}))
            .await
            .expect("append");
        assert_eq!(event.seq, expected);
    }
    // A different record starts its own sequence.
    ledger
        .put("company_board", "board-2", "active", json!({"cards": []}), Some(0))
        .await
        .expect("create second");
    let other = ledger
        .append_event("company_board", "board-2", "card_created", json!({}))
        .await
        .expect("append second");
    assert_eq!(other.seq, 1);

    let events = ledger.events("company_board", "board", 0, 10).await.expect("events");
    assert_eq!(events.len(), 3);
    assert_eq!(events.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![1, 2, 3]);
    let after = ledger.events("company_board", "board", 2, 10).await.expect("events after");
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].seq, 3);
}

#[tokio::test]
async fn multimodal_execution_history_records_owner_scoped_lifecycle_events() {
    let owner_a = ledger("owner-a").await;
    let (started, start_event) = owner_a
        .put_and_append_event(
            "multimodal_request",
            "stt_01",
            "running",
            json!({"kind": "stt", "input": {"suffix": "webm", "audio_bytes": 128}}),
            Some(0),
            "execution_started",
            json!({"kind": "stt"}),
        )
        .await
        .expect("create execution and its start event atomically");
    assert_eq!(started.version, 1);
    assert_eq!(start_event.seq, 1);

    let (finished, finish_event) = owner_a
        .put_and_append_event(
            "multimodal_request",
            "stt_01",
            "succeeded",
            json!({"kind": "stt", "result": {"transcript_characters": 18}}),
            Some(started.version),
            "execution_succeeded",
            json!({"transcript_characters": 18}),
        )
        .await
        .expect("persist terminal state and its event atomically");
    assert_eq!(finished.version, 2);
    assert_eq!(finish_event.seq, 2);

    let history = owner_a
        .events("multimodal_request", "stt_01", 0, 10)
        .await
        .expect("read lifecycle history");
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].kind, "execution_started");
    assert_eq!(history[1].kind, "execution_succeeded");

    let other_owner = ledger("owner-b").await;
    assert!(other_owner
        .get("multimodal_request", "stt_01")
        .await
        .expect("owner-scoped lookup")
        .is_none());
}

#[tokio::test]
async fn collection_and_id_validation_rejects_unsafe_names() {
    let ledger = ledger("owner-a").await;
    assert!(ledger.put("Bad Name", "x", "s", json!({}), Some(0)).await.is_err());
    assert!(ledger.put("good", "../escape", "s", json!({}), Some(0)).await.is_err());
    assert!(ledger.put("good", "", "s", json!({}), Some(0)).await.is_err());
}

#[tokio::test]
async fn reversible_migration_drops_and_restores_the_schema() {
    let engine = SurrealEngine::open_in_memory().await.expect("in-memory engine");
    let ledger = SurrealCapabilityLedger::new(engine.clone(), "owner-a");
    ledger
        .put("mission", "m-1", "planned", json!({"objective": "x"}), Some(0))
        .await
        .expect("create");

    engine
        .query::<serde_json::Value>(DOWN)
        .await
        .expect("down migration applies");

    // The records are gone with the tables. After `REMOVE TABLE` a read either
    // returns nothing or fails because the table no longer exists; both mean "gone",
    // and neither may return the record.
    let after_down = ledger.get("mission", "m-1").await;
    if let Ok(Some(record)) = &after_down {
        panic!("record survived the down migration: {record:?}");
    }

    // A fresh datastore replays every capability-ledger migration in order, so the test
    // must too: 0072 creates the tables, 0076 adds the `thread_id` projection the write
    // path populates, and 0077 adds the recovery index. Re-applying only 0072 would test
    // a schema that no fresh install ever has.
    for (label, statement) in [
        ("0072", UP),
        ("0076 thread query", THREAD_QUERY_UP),
        ("0077 recovery index", RECOVERY_INDEX_UP),
    ] {
        engine
            .query::<serde_json::Value>(statement)
            .await
            .unwrap_or_else(|error| panic!("up migration {label} re-applies: {error}"));
    }

    // The schema is usable again, and the unique index still guards duplicate inserts.
    ledger
        .put("mission", "m-2", "planned", json!({"objective": "y"}), Some(0))
        .await
        .expect("create after up");
    let duplicate = ledger
        .put("mission", "m-2", "planned", json!({}), Some(0))
        .await;
    assert!(duplicate.is_err(), "Some(0) must refuse an existing record");
}

#[test]
fn thread_query_migration_is_additive_and_reversible_without_dropping_records() {
    assert!(THREAD_QUERY_UP.contains("DEFINE FIELD IF NOT EXISTS thread_id"));
    assert!(THREAD_QUERY_UP.contains("capability_doc_thread"));
    assert!(THREAD_QUERY_UP.contains("encoding::json::decode(body_json)"));
    assert!(THREAD_QUERY_DOWN.contains("REMOVE INDEX IF EXISTS capability_doc_thread"));
    assert!(THREAD_QUERY_DOWN.contains("REMOVE FIELD IF EXISTS thread_id"));
    assert!(!THREAD_QUERY_DOWN.contains("REMOVE TABLE"));
}

#[test]
fn recovery_index_migration_is_additive_and_reversible() {
    assert!(RECOVERY_INDEX_UP.contains("capability_doc_recovery"));
    assert!(RECOVERY_INDEX_UP.contains("collection, state, updated_at"));
    assert!(RECOVERY_INDEX_DOWN.contains("REMOVE INDEX IF EXISTS capability_doc_recovery"));
    assert!(!RECOVERY_INDEX_DOWN.contains("REMOVE TABLE"));
}
