//! Restart persistence integration test for the Phoenix Agentic Memory Substrate
//! using file-backed SurrealKV (`SurrealEndpoint::Local { path }`).
//!
//! Verifies that all canonical substrate state survives datastore teardown and restart:
//! - Memory items across multiple categories (episodic, semantic, concept).
//! - Prospective intentions with `TriggerWhen::At` time triggers and state transitions.
//! - Graph relationships (`linked_to`, `recalled`, `corroborated_by`) and traversal.
//! - Durable lifecycle watermarks in `_lifecycle_watermark` blackboard section.
//! - Schema idempotency over repeated restarts and re-applications of `SUBSTRATE_SCHEMA`.
//! - Strict multi-tenant isolation preserved across restart boundaries.

use std::collections::{HashSet, VecDeque};
use std::future::Future;
use std::path::Path;

use chrono::{Duration, Utc};
use phoenix_storage_surrealdb::memory_substrate::{MemorySubstrate, RememberRequest};
use phoenix_storage_surrealdb::schema::SUBSTRATE_SCHEMA;
use phoenix_storage_surrealdb::{SurrealConfig, SurrealEndpoint, SurrealEngine};
use serde_json::json;

const OWNER_A: &str = "owner-agent-alice";
const OWNER_B: &str = "owner-agent-bob";

/// Run one async test body on a 64MB dedicated thread stack with a current-thread runtime.
/// SurrealQL schema parsing and recursive query compilation require a generous stack on Windows.
fn run_restart_test<F, Fut>(body: F)
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: Future<Output = ()>,
{
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .name("restart-persistence-test".into())
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("tokio current thread runtime")
                .block_on(body())
        })
        .expect("spawn 64MB test thread")
        .join()
        .expect("restart persistence test body panicked");
}

/// Helper to produce a file-backed SurrealConfig under the target path.
fn make_config(dir: &Path) -> SurrealConfig {
    SurrealConfig {
        endpoint: SurrealEndpoint::Local {
            path: dir.to_path_buf(),
        },
        namespace: "restart_durability".into(),
        database: "persistence_suite".into(),
        ..SurrealConfig::default()
    }
}

/// Helper to generate an RFC3339 timestamp offset by `hours` from the current time.
fn rfc3339_offset(hours: i64) -> String {
    (Utc::now() + Duration::hours(hours)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// Breadth-first traversal of the `linked_to` graph leaving `start_id` under `owner`.
async fn graph_traverse(
    substrate: &MemorySubstrate,
    owner: &str,
    start_id: &str,
    max_depth: usize,
) -> Vec<String> {
    let mut visited = Vec::new();
    let mut queue = VecDeque::new();
    let mut seen = HashSet::new();

    queue.push_back((start_id.to_string(), 0));
    seen.insert(start_id.to_string());

    while let Some((current_id, depth)) = queue.pop_front() {
        if depth >= max_depth {
            continue;
        }
        let links = substrate
            .links_from(owner, &current_id, None)
            .await
            .expect("links_from traversal");
        for link in links {
            if !seen.contains(&link.to) {
                seen.insert(link.to.clone());
                visited.push(link.to.clone());
                queue.push_back((link.to.clone(), depth + 1));
            }
        }
    }
    visited
}

#[test]
fn test_surrealkv_restart_durability_across_engine_drops() {
    run_restart_test(|| async {
        let root = tempfile::Builder::new()
            .prefix("phoenix-restart-durability-")
            .tempdir()
            .expect("create temp dir");
        let store_path = root.path().join("store");
        let config = make_config(&store_path);

        // =======================================================================
        // PHASE 1: Populate State in File-Backed SurrealKV Datastore
        // =======================================================================
        let (ep_id, sem_id, concept_id, past_due_id, future_id, watermark_payload) = {
            let engine = SurrealEngine::open(&config)
                .await
                .expect("phase 1: file-backed SurrealEngine open");
            let substrate = MemorySubstrate::new(engine);
            substrate
                .apply_schema()
                .await
                .expect("phase 1: apply SUBSTRATE_SCHEMA");

            // 1. Create multiple memory records across categories and pillars
            let mut ep_req = RememberRequest::new(
                OWNER_A,
                "Episodic event: agent encountered transient lock timeout in storage subsystem",
            );
            ep_req.category = "episodic".to_string();
            ep_req.pillar = "experiential".to_string();
            ep_req.confidence = 0.90;
            ep_req.trust = 0.85;
            let ep_id = substrate
                .remember(&ep_req)
                .await
                .expect("remember episodic");

            let mut sem_req = RememberRequest::new(
                OWNER_A,
                "Semantic rule: memory items must persist and survive complete engine drops",
            );
            sem_req.category = "semantic".to_string();
            sem_req.pillar = "authoritative".to_string();
            sem_req.confidence = 0.95;
            sem_req.trust = 0.92;
            let sem_id = substrate
                .remember(&sem_req)
                .await
                .expect("remember semantic");

            let mut concept_req = RememberRequest::new(
                OWNER_A,
                "Conceptual model: graph edges reinforce associative memory recall",
            );
            concept_req.category = "concept".to_string();
            concept_req.pillar = "authoritative".to_string();
            concept_req.confidence = 0.80;
            let concept_id = substrate
                .remember(&concept_req)
                .await
                .expect("remember concept");

            // Prospective intentions with TriggerWhen::At:
            // Past-due trigger (due 2 hours ago)
            let past_due_time = rfc3339_offset(-2);
            let mut past_due_req = RememberRequest::new(
                OWNER_A,
                "Prospective intention: flush durable journal buffers and update checkpoints",
            );
            past_due_req.category = "instructions".to_string();
            past_due_req.pillar = "procedural".to_string();
            past_due_req.trigger_when = Some(json!({
                "at": past_due_time,
                "kind": "time"
            }));
            let past_due_id = substrate
                .remember(&past_due_req)
                .await
                .expect("remember past-due intention");

            // Future trigger (due in 24 hours)
            let future_due_time = rfc3339_offset(24);
            let mut future_req = RememberRequest::new(
                OWNER_A,
                "Prospective intention: archive inactive episodic memories after retention window",
            );
            future_req.category = "instructions".to_string();
            future_req.pillar = "procedural".to_string();
            future_req.trigger_when = Some(json!({
                "at": future_due_time,
                "kind": "time"
            }));
            let future_id = substrate
                .remember(&future_req)
                .await
                .expect("remember future intention");

            // 2. Create graph edges:
            // linked_to: ep_id -> elaborates -> sem_id -> derives_from -> concept_id
            substrate
                .link_records(OWNER_A, &ep_id, &sem_id, "elaborates", 0.90)
                .await
                .expect("link elaborates");
            substrate
                .link_records(OWNER_A, &sem_id, &concept_id, "derives_from", 0.85)
                .await
                .expect("link derives_from");

            // recalled: trace recall edge from session to ep_id
            substrate
                .trace_recall(
                    OWNER_A,
                    &ep_id,
                    Some("session-phase1-audit"),
                    "storage lock timeout analysis",
                    0,
                )
                .await
                .expect("trace recall");

            // corroborated_by: peer corroboration of sem_id
            substrate
                .corroborate(OWNER_A, &sem_id, "agent-verifier-alpha")
                .await
                .expect("corroborate");

            // 3. Persist lifecycle watermark in blackboard section `_lifecycle_watermark`
            let watermark_payload = json!({
                "runner_id": "phoenix-lifecycle-worker",
                "pass_count": 16,
                "watermark_ts": "2026-11-08T09:20:00Z",
                "active_jobs": ["dreamer", "consolidator", "reflector", "forgetter", "elaborator", "reconciler"],
                "metrics": {
                    "processed": 64,
                    "reconciled": 12
                }
            });
            substrate
                .blackboard_post(
                    OWNER_A,
                    "_lifecycle_watermark",
                    "runner",
                    watermark_payload.clone(),
                    "supervisor",
                )
                .await
                .expect("blackboard post watermark");

            // Both substrate and engine are cleanly dropped here as this block terminates
            (
                ep_id,
                sem_id,
                concept_id,
                past_due_id,
                future_id,
                watermark_payload,
            )
        };

        // =======================================================================
        // PHASE 2: Re-open File-Backed SurrealKV Datastore and Verify Persistence
        // =======================================================================
        {
            let engine = SurrealEngine::open(&config)
                .await
                .expect("phase 2: re-open file-backed SurrealEngine");
            let substrate = MemorySubstrate::new(engine);

            // Re-apply SUBSTRATE_SCHEMA to verify DDL idempotency across restarts
            assert!(
                !SUBSTRATE_SCHEMA.is_empty(),
                "SUBSTRATE_SCHEMA must not be empty"
            );
            for statement in SUBSTRATE_SCHEMA {
                substrate.shared_engine().execute(statement).await.expect(
                    "direct execution of SUBSTRATE_SCHEMA statement must succeed idempotently",
                );
            }
            substrate
                .apply_schema()
                .await
                .expect("phase 2: re-apply SUBSTRATE_SCHEMA idempotently");

            // 1. Verify memory records survive and match expected contents
            let ep = substrate
                .get_record(OWNER_A, &ep_id)
                .await
                .expect("query ep")
                .expect("episodic record must survive restart");
            assert_eq!(
                ep.content,
                "Episodic event: agent encountered transient lock timeout in storage subsystem"
            );
            assert_eq!(ep.category, "episodic");
            assert_eq!(ep.pillar, "experiential");
            assert_eq!(ep.state, "active");

            let sem = substrate
                .get_record(OWNER_A, &sem_id)
                .await
                .expect("query sem")
                .expect("semantic record must survive restart");
            assert_eq!(
                sem.content,
                "Semantic rule: memory items must persist and survive complete engine drops"
            );
            assert_eq!(sem.category, "semantic");
            assert_eq!(sem.pillar, "authoritative");
            assert_eq!(sem.state, "active");

            let concept = substrate
                .get_record(OWNER_A, &concept_id)
                .await
                .expect("query concept")
                .expect("concept record must survive restart");
            assert_eq!(
                concept.content,
                "Conceptual model: graph edges reinforce associative memory recall"
            );
            assert_eq!(concept.category, "concept");
            assert_eq!(concept.pillar, "authoritative");
            assert_eq!(concept.state, "active");

            // Strict tenant isolation: other owner cannot read OWNER_A's records
            assert!(
                substrate
                    .get_record(OWNER_B, &ep_id)
                    .await
                    .expect("query B")
                    .is_none(),
                "OWNER_B must not be able to read OWNER_A's records after restart"
            );

            // 2. Verify prospective intentions survive and are returned by due_intentions
            let now = rfc3339_offset(0);
            let due = substrate
                .due_intentions(OWNER_A, &now)
                .await
                .expect("due_intentions query");
            assert!(
                due.iter().any(|r| r.id == past_due_id),
                "past-due intention must survive restart and be surfaced by due_intentions"
            );
            assert!(
                !due.iter().any(|r| r.id == future_id),
                "future intention must NOT be surfaced by due_intentions"
            );

            // Tenant isolation on due intentions
            let due_b = substrate
                .due_intentions(OWNER_B, &now)
                .await
                .expect("due_intentions B");
            assert!(
                due_b.is_empty(),
                "OWNER_B must see no due intentions from OWNER_A"
            );

            // Intention transition: mark past-due intention as derived
            let marked = substrate
                .mark_intention_done_as(OWNER_A, &past_due_id, "derived")
                .await
                .expect("mark intention done as derived");
            assert!(marked, "mark_intention_done_as must return true");

            let updated_intention = substrate
                .get_record(OWNER_A, &past_due_id)
                .await
                .expect("get intention")
                .expect("intention exists");
            assert_eq!(updated_intention.state, "derived");

            let due_after = substrate
                .due_intentions(OWNER_A, &now)
                .await
                .expect("due_intentions after mark");
            assert!(
                !due_after.iter().any(|r| r.id == past_due_id),
                "derived intention must no longer appear in due_intentions"
            );

            // 3. Verify graph relationships survive and can be traversed via graph_traverse
            let reachable = graph_traverse(&substrate, OWNER_A, &ep_id, 3).await;
            assert_eq!(
                reachable,
                vec![sem_id.clone(), concept_id.clone()],
                "multi-hop traversal across restart must visit semantic and concept nodes"
            );

            // Verify outbound links from episodic record
            let ep_links = substrate
                .links_from(OWNER_A, &ep_id, None)
                .await
                .expect("ep links");
            assert_eq!(ep_links.len(), 1);
            assert_eq!(ep_links[0].to, sem_id);
            assert_eq!(ep_links[0].kind, "elaborates");
            assert!((ep_links[0].confidence - 0.90).abs() < 1e-4);

            // Verify outbound links from semantic record with kind filter
            let sem_links = substrate
                .links_from(OWNER_A, &sem_id, Some("derives_from"))
                .await
                .expect("sem links");
            assert_eq!(sem_links.len(), 1);
            assert_eq!(sem_links[0].to, concept_id);
            assert_eq!(sem_links[0].kind, "derives_from");

            // Verify recalled traces survived restart
            let traces = substrate
                .recent_traces(OWNER_A, &ep_id, 10)
                .await
                .expect("recent_traces");
            assert_eq!(traces.len(), 1);
            assert_eq!(traces[0].session.as_deref(), Some("session-phase1-audit"));
            assert_eq!(traces[0].query, "storage lock timeout analysis");
            assert_eq!(traces[0].rank, 0);

            let reinforcement = substrate
                .reinforcement(OWNER_A, &ep_id, "30d")
                .await
                .expect("reinforcement");
            assert_eq!(reinforcement, 1);

            // Verify corroborated_by count survived restart
            let corr_count = substrate
                .corroboration_count(OWNER_A, &sem_id)
                .await
                .expect("corroboration_count");
            assert_eq!(corr_count, 1, "corroboration count must survive restart");

            // 4. Verify lifecycle watermark survives and is returned by blackboard_read / blackboard_read_key
            let blackboard_entries = substrate
                .blackboard_read(OWNER_A, "_lifecycle_watermark")
                .await
                .expect("blackboard_read");
            assert_eq!(blackboard_entries.len(), 1);
            assert_eq!(blackboard_entries[0].key, "runner");
            assert_eq!(blackboard_entries[0].topic, "_lifecycle_watermark");
            assert_eq!(blackboard_entries[0].written_by, "supervisor");
            assert_eq!(
                blackboard_entries[0].payload.as_ref().unwrap()["pass_count"],
                16
            );
            assert_eq!(
                blackboard_entries[0].payload.as_ref().unwrap()["metrics"]["processed"],
                64
            );

            let watermark_direct = substrate
                .blackboard_read_key(OWNER_A, "_lifecycle_watermark", "runner")
                .await
                .expect("blackboard_read_key")
                .expect("watermark key must exist");
            assert_eq!(watermark_direct.key, "runner");
            assert_eq!(watermark_direct.written_by, "supervisor");
            assert_eq!(
                watermark_direct.payload.as_ref().unwrap(),
                &watermark_payload
            );

            // Multi-tenant isolation for blackboard across restart
            assert!(
                substrate
                    .blackboard_read(OWNER_B, "_lifecycle_watermark")
                    .await
                    .expect("read B")
                    .is_empty(),
                "OWNER_B must not see OWNER_A's blackboard section after restart"
            );
            assert!(
                substrate
                    .blackboard_read_key(OWNER_B, "_lifecycle_watermark", "runner")
                    .await
                    .expect("read key B")
                    .is_none(),
                "OWNER_B must not see OWNER_A's blackboard key after restart"
            );
        }
    });
}

#[test]
fn test_surrealkv_restart_schema_idempotency_multiple_cycles() {
    run_restart_test(|| async {
        let root = tempfile::Builder::new()
            .prefix("phoenix-restart-idempotency-")
            .tempdir()
            .expect("create temp dir");
        let store_path = root.path().join("store");
        let config = make_config(&store_path);

        // Cycle 1: Open, apply schema, write initial record and blackboard post
        let record_id = {
            let engine = SurrealEngine::open(&config)
                .await
                .expect("cycle 1 open engine");
            let substrate = MemorySubstrate::new(engine);
            substrate
                .apply_schema()
                .await
                .expect("cycle 1 apply schema");

            let req = RememberRequest::new(OWNER_A, "Cycle 1 memory datum");
            let rid = substrate.remember(&req).await.expect("remember cycle 1");

            substrate
                .blackboard_post(
                    OWNER_A,
                    "_lifecycle_watermark",
                    "cycle_state",
                    json!({ "cycle": 1 }),
                    "cycle_runner",
                )
                .await
                .expect("cycle 1 post");

            rid
        };

        // Cycle 2: Re-open, re-apply schema, verify cycle 1 data, write cycle 2 data
        let record_id_2 = {
            let engine = SurrealEngine::open(&config)
                .await
                .expect("cycle 2 open engine");
            let substrate = MemorySubstrate::new(engine);
            substrate
                .apply_schema()
                .await
                .expect("cycle 2 apply schema idempotently");

            // Verify Cycle 1 survived
            let rec1 = substrate
                .get_record(OWNER_A, &record_id)
                .await
                .expect("get rec1")
                .expect("rec1 exists");
            assert_eq!(rec1.content, "Cycle 1 memory datum");

            let post1 = substrate
                .blackboard_read_key(OWNER_A, "_lifecycle_watermark", "cycle_state")
                .await
                .expect("read post1")
                .expect("post1 exists");
            assert_eq!(post1.payload.as_ref().unwrap()["cycle"], 1);

            // Write Cycle 2
            let req2 = RememberRequest::new(OWNER_A, "Cycle 2 memory datum");
            let rid2 = substrate.remember(&req2).await.expect("remember cycle 2");

            substrate
                .link_records(OWNER_A, &record_id, &rid2, "elaborates", 0.95)
                .await
                .expect("link cycle 1 -> cycle 2");

            substrate
                .blackboard_post(
                    OWNER_A,
                    "_lifecycle_watermark",
                    "cycle_state",
                    json!({ "cycle": 2 }),
                    "cycle_runner",
                )
                .await
                .expect("cycle 2 update post");

            rid2
        };

        // Cycle 3: Re-open again, verify both records, edge, and updated blackboard entry
        {
            let engine = SurrealEngine::open(&config)
                .await
                .expect("cycle 3 open engine");
            let substrate = MemorySubstrate::new(engine);
            substrate
                .apply_schema()
                .await
                .expect("cycle 3 apply schema idempotently");

            let rec1 = substrate
                .get_record(OWNER_A, &record_id)
                .await
                .expect("get rec1")
                .expect("rec1 exists");
            assert_eq!(rec1.content, "Cycle 1 memory datum");

            let rec2 = substrate
                .get_record(OWNER_A, &record_id_2)
                .await
                .expect("get rec2")
                .expect("rec2 exists");
            assert_eq!(rec2.content, "Cycle 2 memory datum");

            let links = substrate
                .links_from(OWNER_A, &record_id, Some("elaborates"))
                .await
                .expect("get links");
            assert_eq!(links.len(), 1);
            assert_eq!(links[0].to, record_id_2);

            let post = substrate
                .blackboard_read_key(OWNER_A, "_lifecycle_watermark", "cycle_state")
                .await
                .expect("read post")
                .expect("post exists");
            assert_eq!(post.payload.as_ref().unwrap()["cycle"], 2);
        }
    });
}
