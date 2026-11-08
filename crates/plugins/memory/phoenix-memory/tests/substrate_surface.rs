//! End-to-end integration tests for the Phoenix Agentic Memory surface over the
//! canonical SurrealDB 4 `MemorySubstrate`.

use std::sync::Arc;

use phoenix_memory::benchmark::run_strategy_benchmark;
use phoenix_memory::lifecycle_jobs::runner::run_owner_pass;
use phoenix_memory::memory_tools::{
    MemoryContextTool, MemoryForgetTool, MemoryInspectTool, MemoryRecallTool, MemoryReflectTool,
    MemoryRememberTool, MemoryUploadTool, TOOL_SCOPE,
};
use phoenix_memory::service::MemoryService;
use phoenix_plugin_sdk::PhoenixTool;
use serde_json::json;

async fn surreal_service(owner: &str) -> MemoryService {
    let engine = phoenix_memory::storage_backend::engine::SurrealEngine::open_in_memory()
        .await
        .expect("open in-memory SurrealDB engine");
    let store = Arc::new(phoenix_memory::storage_backend::SurrealMemoryStore::new(
        engine,
    ));
    store
        .substrate()
        .apply_schema()
        .await
        .expect("apply substrate schema");
    MemoryService::new(store).for_owner(owner)
}

#[test]
fn surreal_substrate_tools_reconcile_trace_forget_and_isolate_owners() {
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("test runtime")
                .block_on(surreal_substrate_tools_body());
        })
        .expect("test thread")
        .join()
        .expect("test body panicked");
}

async fn surreal_substrate_tools_body() {
    let alice = surreal_service("alice").await;
    // Share the underlying engine so owner isolation is tested on one DB!
    let bob_shared = alice.for_owner("bob");

    let remember = MemoryRememberTool::new(alice.clone());
    let upload = MemoryUploadTool::new(alice.clone());
    let recall = MemoryRecallTool::new(alice.clone());
    let context = MemoryContextTool::new(alice.clone());
    let reflect = MemoryReflectTool::new(alice.clone());
    let inspect = MemoryInspectTool::new(alice.clone());
    let forget = MemoryForgetTool::new(alice.clone());

    // 1. First write with `about = "postgres"` commits.
    let out1 = remember
        .execute(&json!({
            "content": "Postgres listens on port 5432 in staging",
            "category": "knowledge",
            "pillar": "experiential",
            "about": "postgres",
            "source_kind": "user",
        }))
        .await;
    assert!(!out1.is_error, "first remember failed: {}", out1.content);
    let s1 = out1.structured.expect("structured");
    let id1 = s1["record_id"].as_str().expect("id1").to_string();
    assert_eq!(s1["reconcile_action"], json!("committed"));
    assert_eq!(s1["deduplicated"], json!(false));

    // 2. Identical write with `about = "postgres"` skips.
    let out_dup = remember
        .execute(&json!({
            "content": "  postgres   listens on port 5432 in staging ",
            "category": "knowledge",
            "pillar": "experiential",
            "about": "postgres",
        }))
        .await;
    assert!(!out_dup.is_error);
    let s_dup = out_dup.structured.expect("structured");
    assert_eq!(s_dup["reconcile_action"], json!("skipped"));
    assert_eq!(s_dup["deduplicated"], json!(true));
    assert_eq!(s_dup["record_id"], json!(id1));

    // 3. Same-pillar differing write supersedes `id1`.
    let out2 = remember
        .execute(&json!({
            "content": "Postgres listens on port 5433 in staging after failover",
            "category": "knowledge",
            "pillar": "experiential",
            "about": "postgres",
        }))
        .await;
    assert!(!out2.is_error);
    let s2 = out2.structured.expect("structured");
    let id2 = s2["record_id"].as_str().expect("id2").to_string();
    assert_eq!(s2["reconcile_action"], json!("superseded"));
    assert_eq!(s2["superseded_id"], json!(id1));

    // 4. Authoritative upload on same subject conflicts with experiential `id2` -> uncertainty!
    let out_up = upload
        .execute(&json!({
            "title": "postgres",
            "content": "Official runbook: Postgres listens on port 6432 behind PgBouncer",
        }))
        .await;
    assert!(!out_up.is_error, "upload failed: {}", out_up.content);
    let s_up = out_up.structured.expect("structured");
    assert_eq!(s_up["reconcile_action"], json!("uncertainty"));
    assert!(s_up["uncertainty_id"].as_str().is_some());

    // 5. Recall records a `recalled` trace edge and inspect reports it.
    let out_rec = recall
        .execute(&json!({
            "query": "Postgres port PgBouncer",
            "limit": 5,
        }))
        .await;
    assert!(!out_rec.is_error, "recall failed: {}", out_rec.content);
    let s_rec = out_rec.structured.expect("structured");
    let hits = s_rec["hits"].as_array().expect("hits");
    assert!(!hits.is_empty());

    let out_insp = inspect.execute(&json!({ "record_id": id2 })).await;
    assert!(!out_insp.is_error, "inspect failed: {}", out_insp.content);
    let s_insp = out_insp.structured.expect("structured");
    assert_eq!(s_insp["pillar"], json!("experiential"));
    assert_eq!(s_insp["category"], json!("knowledge"));
    assert_eq!(s_insp["supersedes"], json!(id1));
    assert!(
        s_insp["recall_trace_count"].as_i64().unwrap_or(0) >= 1,
        "recall must record a trace edge visible in inspect"
    );

    // 6. Working context + memory_context + memory_reflect.
    let out_ctx_write = remember
        .execute(&json!({
            "content": "Investigating PgBouncer connection pool exhaustion",
            "category": "context",
            "about": "thread-1",
        }))
        .await;
    assert!(!out_ctx_write.is_error);
    let out_ctx = context
        .execute(&json!({ "task": "check Postgres PgBouncer pool", "limit": 5 }))
        .await;
    assert!(!out_ctx.is_error);
    assert!(out_ctx.content.contains("[context]"));

    let out_ref = reflect
        .execute(&json!({ "topic": "Postgres port", "limit": 5 }))
        .await;
    assert!(!out_ref.is_error);
    let s_ref = out_ref.structured.expect("structured");
    assert!(!s_ref["records"].as_array().expect("records").is_empty());
    assert!(!s_ref["traced_queries"]
        .as_array()
        .expect("traced_queries")
        .is_empty());

    // 7. Cross-owner isolation: Bob cannot inspect or forget Alice's record.
    let bob_inspect = MemoryInspectTool::new(bob_shared.clone());
    let bob_forget = MemoryForgetTool::new(bob_shared.clone());
    assert!(
        bob_inspect
            .execute(&json!({ "record_id": id2 }))
            .await
            .is_error
    );
    assert!(
        bob_forget
            .execute(&json!({ "record_id": id2 }))
            .await
            .is_error
    );

    // 8. Soft-forget on SurrealDB sets state = "forgotten" and keeps record inspectable.
    let out_forget = forget.execute(&json!({ "record_id": id2 })).await;
    assert!(
        !out_forget.is_error,
        "forget failed: {}",
        out_forget.content
    );
    let s_forget = out_forget.structured.expect("structured");
    assert_eq!(s_forget["state"], json!("forgotten"));

    let out_insp_after = inspect.execute(&json!({ "record_id": id2 })).await;
    assert!(!out_insp_after.is_error);
    assert_eq!(
        out_insp_after.structured.expect("structured")["state"],
        json!("forgotten")
    );

    // 9. Lifecycle pass and strategy benchmark run cleanly over the same substrate.
    let pass = run_owner_pass(alice.repository(), "alice", TOOL_SCOPE)
        .await
        .expect("lifecycle pass");
    assert!(pass.open_uncertainties >= 1);

    let bench = run_strategy_benchmark(&alice, TOOL_SCOPE, true)
        .await
        .expect("strategy benchmark");
    assert_eq!(bench.strategies_evaluated, 7);
    assert!(
        bench.recall_at_k >= 0.85,
        "recall_at_k was {}",
        bench.recall_at_k
    );
}
