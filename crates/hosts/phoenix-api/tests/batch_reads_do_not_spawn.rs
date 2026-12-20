//! LIF4-4 pin: reading a subagent batch must never start its execution.
//!
//! The three read routes used to spawn a batch worker for every non-terminal
//! batch, so one GET could begin running the batch's pending items. This test
//! seeds one queued batch with a pending item through the real capability
//! ledger, drives the three read routes through the real host router on an
//! isolated database of the external SurrealDB test service, and proves the
//! item is still pending afterwards: no state, attempt or start time moved.

use std::time::Duration;

use axum::http::{header, StatusCode};
use axum::Router;
use phoenix_core::ThreadId;
use phoenix_storage_surrealdb::{
    CapabilityLedger, ConversationRepository, SurrealRepositories, LOCAL_OWNER_SCOPE,
};
use serde_json::{json, Value};

mod support {
    include!("support/request_simple.rs");
    include!("support/json.rs");
}

use support::{json, request_simple as request};

/// The capability-ledger collection the subagent batch routes persist under.
const BATCHES: &str = "thread_subagent_batch";
const SEEDED_AT: f64 = 1_767_000_000.0;

/// Opens the composed host router on a fresh isolated database of the
/// external test store. Fails closed: there is no embedded fallback.
async fn external_app() -> (Router, SurrealRepositories, String) {
    let surreal = phoenix_storage_surrealdb::SurrealConfig::isolated_for_tests()
        .expect("the isolated external SurrealDB test store is configured");
    assert!(
        matches!(
            surreal.endpoint,
            phoenix_storage_surrealdb::config::SurrealEndpoint::Remote { .. }
        ),
        "the batch read pin runs only against the external SurrealDB service"
    );
    let database = surreal.database.clone();
    let repositories = SurrealRepositories::open(&surreal, LOCAL_OWNER_SCOPE)
        .await
        .expect("open the isolated external database");
    let store = repositories.store_for_owner(LOCAL_OWNER_SCOPE);
    let config = phoenix_config::Config::default();
    let models = phoenix_models::build_router(&config, None, None).expect("build the model router");
    let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).expect("empty tool registry");
    // The read routes need the conversation repository (parent thread lookup)
    // and the capability ledger. The run repository is wired too: if a read
    // ever spawned a batch worker again, that worker would reach the
    // dispatch path and visibly move the pending item instead of failing
    // early on a missing dependency.
    let extras = phoenix_api::Extras {
        conversation_repository: Some(repositories.conversations.clone()),
        capability_ledger: Some(repositories.capability_ledger.clone()),
        run_repository: Some(repositories.runs.clone()),
        ..phoenix_api::Extras::default()
    };
    let app = phoenix_api::router_with_extras(store, config, models, tools, Vec::new(), extras);
    (app, repositories, database)
}

async fn cleanup(repositories: SurrealRepositories, database: String) {
    repositories
        .engine
        .remove_database(&database)
        .await
        .expect("remove the isolated test database");
}

/// Seeds one queued (non-terminal) batch with a single pending item, in the
/// exact body shape the batch submission route persists.
async fn seed_queued_batch(
    repositories: &SurrealRepositories,
    thread_id: &ThreadId,
    batch_id: &str,
) {
    let item_id = "batchitem_read_pin";
    let body = json!({
        "id": batch_id,
        "thread_id": thread_id.to_string(),
        "title": "LIF4-4 read pin",
        "subagent_type": Value::Null,
        "max_concurrent": 2,
        "max_live_items": 2,
        "max_attempts": 3,
        "status": "queued",
        "paused": false,
        "cancel_requested": false,
        "items": [{
            "id": item_id,
            "key": item_id,
            "label": "read pin item",
            "prompt": "a read must not start me",
            "acceptance_criteria": [],
            "acceptance": Value::Null,
            "status": "pending",
            "attempt_count": 0,
            "attempts": [],
            "result": Value::Null,
            "result_preview": Value::Null,
            "result_truncated": false,
            "error": Value::Null,
            "created_at": SEEDED_AT,
            "started_at": Value::Null,
            "ended_at": Value::Null,
            "run_id": Value::Null,
            "child_thread_id": Value::Null,
        }],
        "created_at": SEEDED_AT,
        "updated_at": SEEDED_AT,
    });
    repositories
        .capability_ledger
        .put(BATCHES, batch_id, "queued", body, Some(0))
        .await
        .expect("seed the queued batch");
}

fn only_item(items: &Value) -> &Value {
    let rows = items.as_array().expect("the item list is an array");
    assert_eq!(rows.len(), 1, "the seeded batch has exactly one item");
    &rows[0]
}

#[tokio::test]
async fn reading_a_queued_batch_never_starts_its_pending_item() {
    let (app, repositories, database) = external_app().await;
    // The batch recovery loop scans the store once at startup and then parks
    // on its 15-second timer. Let that startup scan finish before seeding, so
    // this pin observes the read routes only, not background recovery.
    tokio::time::sleep(Duration::from_secs(1)).await;

    let thread_id = ThreadId::new();
    repositories
        .conversations
        .create_thread(thread_id.clone(), Some("LIF4-4 read pin"), None)
        .await
        .expect("create the parent thread");
    let batch_id = format!("batch_read_pin_{}", uuid::Uuid::new_v4().simple());
    seed_queued_batch(&repositories, &thread_id, &batch_id).await;

    let base = format!("/api/threads/{thread_id}/subagent-batches/{batch_id}");

    // -- the three read routes answer over the queued batch ----------------
    let batch = request(&app, "GET", &base, None).await;
    assert_eq!(batch.status(), StatusCode::OK, "reading the batch");
    let batch = json(batch).await;
    assert_eq!(batch["status"], json!("queued"));
    assert_eq!(batch["counts"]["pending"], json!(1));

    let items = request(&app, "GET", &format!("{base}/items"), None).await;
    assert_eq!(items.status(), StatusCode::OK, "listing the batch items");
    let items = json(items).await;
    let item = only_item(&items);
    assert_eq!(item["status"], json!("pending"));
    assert_eq!(item["attempt_count"], json!(0));
    assert!(item["started_at"].is_null());

    let export = request(&app, "GET", &format!("{base}/results.jsonl"), None).await;
    assert_eq!(export.status(), StatusCode::OK, "exporting the results");
    assert_eq!(
        export.headers()[header::CONTENT_TYPE]
            .to_str()
            .expect("the export declares a text content type"),
        "application/x-ndjson"
    );
    let export = axum::body::to_bytes(export.into_body(), 1024 * 1024)
        .await
        .expect("read the export body");
    let export = String::from_utf8(export.to_vec()).expect("the export is UTF-8");
    assert_eq!(export.lines().count(), 1, "one line per item: {export}");
    assert!(
        export.contains("\"status\":\"pending\""),
        "the exported item is still pending: {export}"
    );

    // -- a worker started by a read would move the item within this window --
    // The window stays well inside the recovery loop's 15-second idle timer,
    // so only a worker started by one of the reads above can move the item.
    for tick in 0..8 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let items = request(&app, "GET", &format!("{base}/items"), None).await;
        assert_eq!(items.status(), StatusCode::OK, "tick {tick}: listing items");
        let items = json(items).await;
        let item = only_item(&items);
        assert_eq!(
            item["status"],
            json!("pending"),
            "tick {tick}: a read started the batch worker: {item}"
        );
        assert_eq!(
            item["attempt_count"],
            json!(0),
            "tick {tick}: the item was attempted: {item}"
        );
        assert!(
            item["started_at"].is_null(),
            "tick {tick}: the item was started: {item}"
        );
        assert!(
            item["run_id"].is_null() && item["child_thread_id"].is_null(),
            "tick {tick}: the item was dispatched: {item}"
        );
    }

    // -- the stored record is untouched, not merely projected that way -----
    let record = repositories
        .capability_ledger
        .get(BATCHES, &batch_id)
        .await
        .expect("read the seeded batch")
        .expect("the seeded batch still exists");
    assert_eq!(record.version, 1, "no read wrote the batch record");
    assert_eq!(record.state, "queued");
    let item = only_item(&record.body["items"]);
    assert_eq!(item["status"], json!("pending"));
    assert_eq!(item["attempt_count"], json!(0));
    assert!(item["started_at"].is_null());
    assert!(item["run_id"].is_null());

    cleanup(repositories, database).await;
}
