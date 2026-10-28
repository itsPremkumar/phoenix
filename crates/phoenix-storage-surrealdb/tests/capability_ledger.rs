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

    // The records are gone with the tables.
    assert!(ledger.get("mission", "m-1").await.expect("get after down").is_none());

    engine
        .query::<serde_json::Value>(UP)
        .await
        .expect("up migration re-applies");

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