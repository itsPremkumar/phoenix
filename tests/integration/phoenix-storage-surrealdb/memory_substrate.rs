use std::future::Future;

use phoenix_storage_surrealdb::engine::{value, SurrealEngine};
use phoenix_storage_surrealdb::memory_substrate::{
    MemorySubstrate, RecallQuery, RecallWeights, RememberRequest, CALIBRATION_FLOOR,
};
use phoenix_storage_surrealdb::support::HashingEmbedding;
use phoenix_storage_surrealdb::SurrealMemoryStore;

const OWNER: &str = "substrate-owner";
const OTHER_OWNER: &str = "substrate-intruder";
const DIMENSION: usize = 384;

fn substrate_test<F, Fut>(body: F)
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
                .expect("test runtime")
                .block_on(body())
        })
        .expect("test thread")
        .join()
        .expect("test body panicked");
}

async fn substrate() -> MemorySubstrate {
    let engine = SurrealEngine::open_in_memory().await.unwrap();
    let store = SurrealMemoryStore::new(engine);
    let substrate = store.substrate();
    substrate.apply_schema().await.unwrap();
    substrate
}

fn request(content: &str) -> RememberRequest {
    RememberRequest::new(OWNER, content)
}

fn embed(text: &str) -> Vec<f32> {
    assert_eq!(HashingEmbedding::DEFAULT_DIMENSIONS, DIMENSION);
    HashingEmbedding::default().embed_sync(text)
}

fn vector_only(content: &str) -> RecallQuery {
    RecallQuery {
        weights: RecallWeights {
            vector: 1.0,
            text: 0.0,
            graph: 0.0,
        },
        ..RecallQuery::new(OWNER, "", embed(content))
    }
}

fn rfc3339(hours: i64) -> String {
    (chrono::Utc::now() + chrono::Duration::hours(hours))
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn record_key(raw: &str) -> String {
    raw.split_once(':')
        .map(|(_, key)| key)
        .unwrap_or(raw)
        .trim_start_matches('\u{27e8}')
        .trim_end_matches('\u{27e9}')
        .trim_matches('`')
        .to_string()
}

#[test]
fn remember_stamps_the_plan_defaults() {
    substrate_test(|| async {
        let substrate = substrate().await;
        let id = substrate
            .remember(&request("the deploy window is tuesdays"))
            .await
            .unwrap();

        let record = substrate
            .get_record(OWNER, &id)
            .await
            .unwrap()
            .expect("the remembered record must be readable");
        assert_eq!(record.id, id);
        assert_eq!(record.owner, OWNER);
        assert_eq!(record.pillar, "experiential");
        assert_eq!(record.category, "knowledge");
        assert_eq!(record.confidence, 0.6);
        assert_eq!(record.trust, 0.5);
        assert_eq!(record.salience, 0.5);
        assert_eq!(record.state, "active");
        assert_eq!(record.success_count, 0);
        assert_eq!(record.fail_count, 0);
        assert!(record.asserted_at.is_some());
        assert!(record.valid_from.is_some());
        assert!(record.valid_until.is_none());
        assert!(record.created_at.is_some());
        let embedding = record.embedding.expect("the record carries its embedding");
        assert_eq!(embedding.len(), DIMENSION);
    });
}

#[test]
fn remember_preserves_fine_grained_type_separately_from_category() {
    substrate_test(|| async {
        let substrate = substrate().await;
        let mut req = request("the user prefers short technical answers");
        req.category = "knowledge".to_string();
        req.memory_type = Some("preference".to_string());
        let id = substrate.remember(&req).await.unwrap();
        let record = substrate
            .get_record(OWNER, &id)
            .await
            .unwrap()
            .expect("the typed record must be readable");
        assert_eq!(record.category, "knowledge");
        assert_eq!(record.memory_type, "preference");
    });
}

#[test]
fn calibration_gate_writes_uncertainty_and_never_overwrites() {
    substrate_test(|| async {
        let substrate = substrate().await;

        let belief_id = substrate
            .remember(&request("the release channel is stable"))
            .await
            .unwrap();

        let mut doubtful = request("maybe the release channel is canary");
        doubtful.confidence = CALIBRATION_FLOOR - 0.05;
        let doubtful_id = substrate.remember(&doubtful).await.unwrap();
        assert_ne!(
            belief_id, doubtful_id,
            "remember never overwrites: fresh ids"
        );

        let doubtful_record = substrate
            .get_record(OWNER, &doubtful_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(doubtful_record.state, "uncertain");
        assert_eq!(doubtful_record.category, "uncertainty");
        assert_eq!(doubtful_record.pillar, "experiential");

        let belief = substrate
            .get_record(OWNER, &belief_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(belief.state, "active");
        assert_eq!(belief.category, "knowledge");

        let mut at_floor = request("the floor boundary probe");
        at_floor.confidence = CALIBRATION_FLOOR;
        let at_floor_id = substrate.remember(&at_floor).await.unwrap();
        assert_eq!(
            substrate
                .get_record(OWNER, &at_floor_id)
                .await
                .unwrap()
                .unwrap()
                .state,
            "active"
        );
    });
}

#[test]
fn reconcile_authoritative_vs_experiential_writes_an_uncertainty_record() {
    substrate_test(|| async {
        let substrate = substrate().await;

        let mut authoritative = request("the coolant capacity is 6.2 liters");
        authoritative.pillar = "authoritative".to_string();
        authoritative.confidence = 0.95;
        authoritative.about = Some("coolant-capacity".to_string());
        let existing_id = substrate.remember(&authoritative).await.unwrap();

        let mut experiential = request("the coolant capacity looked like 7 liters");
        experiential.pillar = "experiential".to_string();
        experiential.confidence = 0.7;
        experiential.about = Some("coolant-capacity".to_string());
        let outcome = substrate
            .reconcile(&experiential, &existing_id)
            .await
            .unwrap();

        assert_eq!(
            outcome.mode,
            phoenix_storage_surrealdb::memory_substrate::ReconcileMode::Uncertainty
        );
        let existing = substrate
            .get_record(OWNER, &existing_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(existing.state, "active");
        assert_eq!(existing.pillar, "authoritative");
        let new_record = substrate
            .get_record(OWNER, &outcome.new_record_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(new_record.state, "active");
        assert_eq!(new_record.pillar, "experiential");

        let uncertainty_id = outcome
            .uncertainty_record_id
            .expect("the uncertainty record");
        let uncertainty = substrate
            .get_record(OWNER, &uncertainty_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(uncertainty.state, "uncertain");
        assert_eq!(uncertainty.category, "uncertainty");
        assert_eq!(uncertainty.supersedes, None);
        assert_eq!(uncertainty.about.as_deref(), Some("coolant-capacity"));

        use surrealdb::types::RecordId;
        let outs: Vec<serde_json::Value> = substrate
            .engine()
            .query_with(
                "SELECT VALUE out FROM $u->uncertain_about;",
                vec![(
                    "u",
                    value(RecordId::new("memory_item", uncertainty_id.clone())),
                )],
            )
            .await
            .unwrap();
        let linked: Vec<String> = outs
            .into_iter()
            .map(|out| record_key(out.as_str().expect("the edge target is a string")))
            .collect();
        assert!(linked.iter().any(|id| id == &outcome.new_record_id));
        assert!(linked.iter().any(|id| id == &existing_id));
    });
}

#[test]
fn reconcile_same_stream_supersedes() {
    substrate_test(|| async {
        let substrate = substrate().await;

        let mut first = request("the build takes about four minutes");
        first.pillar = "experiential".to_string();
        first.confidence = 0.7;
        let existing_id = substrate.remember(&first).await.unwrap();

        let mut second = request("the build now takes about six minutes");
        second.pillar = "experiential".to_string();
        second.confidence = 0.75;
        let outcome = substrate.reconcile(&second, &existing_id).await.unwrap();

        assert_eq!(
            outcome.mode,
            phoenix_storage_surrealdb::memory_substrate::ReconcileMode::Superseded
        );
        assert_eq!(
            outcome.superseded_record_id.as_deref(),
            Some(existing_id.as_str())
        );
        assert!(outcome.uncertainty_record_id.is_none());

        let new_record = substrate
            .get_record(OWNER, &outcome.new_record_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(new_record.state, "active");
        assert_eq!(new_record.supersedes.as_deref(), Some(existing_id.as_str()));

        let old_record = substrate
            .get_record(OWNER, &existing_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(old_record.state, "superseded");
        assert!(old_record.valid_until.is_some());
    });
}

#[test]
fn reconcile_below_floor_leaves_the_existing_record_alone() {
    substrate_test(|| async {
        let substrate = substrate().await;

        let mut first = request("the staging cluster runs kubernetes 1.29");
        first.pillar = "experiential".to_string();
        first.confidence = 0.8;
        let existing_id = substrate.remember(&first).await.unwrap();

        let mut whisper = request("someone said the staging cluster runs nomad");
        whisper.pillar = "experiential".to_string();
        whisper.confidence = 0.1;
        let outcome = substrate.reconcile(&whisper, &existing_id).await.unwrap();

        assert_eq!(
            outcome.mode,
            phoenix_storage_surrealdb::memory_substrate::ReconcileMode::Gated
        );
        assert!(outcome.uncertainty_record_id.is_none());
        assert!(outcome.superseded_record_id.is_none());

        let existing = substrate
            .get_record(OWNER, &existing_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(existing.state, "active");
        let whisper_record = substrate
            .get_record(OWNER, &outcome.new_record_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(whisper_record.state, "uncertain");
        assert_eq!(whisper_record.category, "uncertainty");
    });
}

#[test]
fn supersede_builds_the_chain_and_the_gate_blocks_it() {
    substrate_test(|| async {
        let substrate = substrate().await;

        let old_id = substrate
            .remember(&request("the quota is 100 requests per minute"))
            .await
            .unwrap();
        let replacement = request("the quota is now 200 requests per minute");
        let outcome = substrate.supersede(&old_id, &replacement).await.unwrap();
        assert!(!outcome.gated);
        assert!(outcome.chained);

        let new_record = substrate
            .get_record(OWNER, &outcome.new_record_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(new_record.supersedes.as_deref(), Some(old_id.as_str()));
        assert_eq!(new_record.state, "active");
        let old_record = substrate.get_record(OWNER, &old_id).await.unwrap().unwrap();
        assert_eq!(old_record.state, "superseded");
        assert!(old_record.valid_until.is_some());

        let anchor_id = substrate
            .remember(&request("the retry budget is five per hour"))
            .await
            .unwrap();
        let mut weak = request("the retry budget might be four per hour");
        weak.confidence = 0.2;
        let gated = substrate.supersede(&anchor_id, &weak).await.unwrap();
        assert!(gated.gated);
        assert!(!gated.chained);
        assert_eq!(
            substrate
                .get_record(OWNER, &anchor_id)
                .await
                .unwrap()
                .unwrap()
                .state,
            "active"
        );
        assert_eq!(
            substrate
                .get_record(OWNER, &gated.new_record_id)
                .await
                .unwrap()
                .unwrap()
                .state,
            "uncertain"
        );
    });
}

#[test]
fn corroborate_writes_separate_provenance_and_promotes() {
    substrate_test(|| async {
        let substrate = substrate().await;
        let target_id = substrate
            .remember(&request("the incident bridge is on channel 7"))
            .await
            .unwrap();

        let first = substrate
            .corroborate(OWNER, &target_id, "agent-a")
            .await
            .unwrap();
        let second = substrate
            .corroborate(OWNER, &target_id, "agent-b")
            .await
            .unwrap();
        let _third = substrate
            .corroborate(OWNER, &target_id, "agent-a")
            .await
            .unwrap();
        assert_ne!(first, second);

        let count = substrate
            .corroboration_count(OWNER, &target_id)
            .await
            .unwrap();
        assert_eq!(count, 2);

        let provenance = substrate.get_record(OWNER, &first).await.unwrap().unwrap();
        assert_eq!(provenance.content, "the incident bridge is on channel 7");
        assert_eq!(provenance.source_kind.as_deref(), Some("corroboration"));
        assert_eq!(provenance.source_ref.as_deref(), Some(target_id.as_str()));

        let promoted = substrate
            .promote_if_corroborated(OWNER, &target_id, 2)
            .await
            .unwrap();
        assert!(promoted);
        let record = substrate
            .get_record(OWNER, &target_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(record.pillar, "authoritative");

        let not_promoted = substrate
            .promote_if_corroborated(OWNER, &target_id, 3)
            .await
            .unwrap();
        assert!(!not_promoted);
    });
}

#[test]
fn trace_recall_feeds_reinforcement() {
    substrate_test(|| async {
        let substrate = substrate().await;
        let traced = substrate
            .remember(&request("the pager rotation is weekly"))
            .await
            .unwrap();
        let untraced = substrate
            .remember(&request("the pager escalation is hourly"))
            .await
            .unwrap();

        assert_eq!(
            substrate
                .reinforcement(OWNER, &traced, "30d")
                .await
                .unwrap(),
            0
        );

        let session = substrate
            .trace_recall(OWNER, &traced, Some("session-1"), "who is on call", 0)
            .await
            .unwrap();
        substrate
            .trace_recall(OWNER, &traced, Some(session.as_str()), "who is on call", 1)
            .await
            .unwrap();

        assert_eq!(
            substrate
                .reinforcement(OWNER, &traced, "30d")
                .await
                .unwrap(),
            2
        );
        assert_eq!(
            substrate.reinforcement(OWNER, &traced, "1s").await.unwrap(),
            2
        );
        assert_eq!(
            substrate
                .reinforcement(OWNER, &untraced, "30d")
                .await
                .unwrap(),
            0
        );
    });
}

#[test]
fn forget_soft_deletes_and_recall_excludes() {
    substrate_test(|| async {
        let substrate = substrate().await;
        let keeper_id = substrate
            .remember(&request("the lighthouse lens assembly is brass"))
            .await
            .unwrap();
        let forgotten_id = substrate
            .remember(&request("the lighthouse keeper logbook is missing"))
            .await
            .unwrap();

        assert!(substrate.forget(OWNER, &forgotten_id).await.unwrap());
        assert!(!substrate.forget(OWNER, &forgotten_id).await.unwrap());

        let forgotten = substrate
            .get_record(OWNER, &forgotten_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(forgotten.state, "forgotten");
        assert!(forgotten.valid_until.is_some());
        assert_eq!(
            forgotten.content,
            "the lighthouse keeper logbook is missing"
        );

        let hits = substrate
            .recall_hybrid(&vector_only("the lighthouse keeper logbook is missing"))
            .await
            .unwrap();
        assert!(hits.iter().all(|hit| hit.record_id != forgotten_id));

        let hits = substrate
            .recall_hybrid(&vector_only("the lighthouse lens assembly is brass"))
            .await
            .unwrap();
        assert!(hits.iter().any(|hit| hit.record_id == keeper_id));
    });
}

#[test]
fn stale_lists_only_unreinforced_records() {
    substrate_test(|| async {
        let substrate = substrate().await;
        let reinforced_id = substrate
            .remember(&request("the export job runs at midnight"))
            .await
            .unwrap();
        let stale_id = substrate
            .remember(&request("the export job writes to the archive bucket"))
            .await
            .unwrap();

        let older_than = rfc3339(1);
        let stale = substrate.stale(OWNER, &older_than, 0).await.unwrap();
        let ids: Vec<&str> = stale
            .iter()
            .map(|record| record.record_id.as_str())
            .collect();
        assert!(ids.contains(&reinforced_id.as_str()));
        assert!(ids.contains(&stale_id.as_str()));

        substrate
            .trace_recall(OWNER, &reinforced_id, None, "export schedule", 0)
            .await
            .unwrap();
        let stale = substrate.stale(OWNER, &older_than, 1).await.unwrap();
        let ids: Vec<&str> = stale
            .iter()
            .map(|record| record.record_id.as_str())
            .collect();
        assert!(
            !ids.contains(&reinforced_id.as_str()),
            "a reinforced record is not stale"
        );
        assert!(ids.contains(&stale_id.as_str()));
        let stale_record = stale.iter().find(|r| r.record_id == stale_id).unwrap();
        assert_eq!(stale_record.reinforcements, 0);
        assert_eq!(stale_record.pillar, "experiential");
    });
}

#[test]
fn hybrid_recall_orders_by_similarity_then_text() {
    substrate_test(|| async {
        let substrate = substrate().await;
        let vector_match = substrate
            .remember(&request("xylophone rehearsal notes"))
            .await
            .unwrap();
        let text_match = substrate
            .remember(&request("kumquat orchard handbook"))
            .await
            .unwrap();

        let hits = substrate
            .recall_hybrid(&vector_only("xylophone rehearsal notes"))
            .await
            .unwrap();
        assert!(!hits.is_empty());
        assert_eq!(hits[0].record_id, vector_match);
        assert!(
            hits[0].score > 0.7,
            "a perfect similarity outruns the prior"
        );
        assert!(hits.windows(2).all(|pair| pair[0].score >= pair[1].score));
        let hit = &hits[0];
        assert_eq!(hit.pillar, "experiential");
        assert_eq!(hit.category, "knowledge");

        let mut query = RecallQuery::new(OWNER, "kumquat", Vec::new());
        query.weights = RecallWeights {
            vector: 0.0,
            text: 1.0,
            graph: 0.0,
        };
        let hits = substrate.recall_hybrid(&query).await.unwrap();
        assert!(!hits.is_empty());
        assert_eq!(hits[0].record_id, text_match);
        assert!(hits[0].text.contains("kumquat"));

        let query = RecallQuery::new(OWNER, "kumquat", embed("xylophone rehearsal notes"));
        let hits = substrate.recall_hybrid(&query).await.unwrap();
        assert!(hits.iter().any(|hit| hit.record_id == vector_match));
        assert!(hits.iter().any(|hit| hit.record_id == text_match));
    });
}

#[test]
fn hybrid_recall_excludes_uncertainty_forgotten_and_provenance() {
    substrate_test(|| async {
        let substrate = substrate().await;
        let content = "ferrous magnetic alloys resist corrosion";
        let active_id = substrate.remember(&request(content)).await.unwrap();

        let mut doubtful = request(content);
        doubtful.confidence = 0.1;
        let uncertain_id = substrate.remember(&doubtful).await.unwrap();

        let forgotten_id = substrate.remember(&request(content)).await.unwrap();
        substrate.forget(OWNER, &forgotten_id).await.unwrap();

        let provenance_id = substrate
            .corroborate(OWNER, &active_id, "agent-a")
            .await
            .unwrap();

        let hits = substrate
            .recall_hybrid(&vector_only(content))
            .await
            .unwrap();
        let ids: Vec<&str> = hits.iter().map(|hit| hit.record_id.as_str()).collect();
        assert!(
            ids.contains(&active_id.as_str()),
            "the active belief surfaces"
        );
        assert!(
            !ids.contains(&uncertain_id.as_str()),
            "uncertainty stays hidden by default"
        );
        assert!(
            !ids.contains(&forgotten_id.as_str()),
            "forgotten records stay hidden"
        );
        assert!(
            !ids.contains(&provenance_id.as_str()),
            "provenance is evidence, not a hit"
        );

        let mut query = vector_only(content);
        query.include_uncertain = true;
        let hits = substrate.recall_hybrid(&query).await.unwrap();
        let ids: Vec<&str> = hits.iter().map(|hit| hit.record_id.as_str()).collect();
        assert!(ids.contains(&uncertain_id.as_str()));
        assert!(!ids.contains(&forgotten_id.as_str()));
        assert!(!ids.contains(&provenance_id.as_str()));
    });
}

#[test]
fn hybrid_recall_is_scoped_by_owner_workspace_and_project() {
    substrate_test(|| async {
        let substrate = substrate().await;

        let mut scoped = request("propulsion coolant loop diagram");
        scoped.workspace = Some("alpha".to_string());
        scoped.project = Some("p1".to_string());
        let in_scope_id = substrate.remember(&scoped).await.unwrap();

        let mut other_project = request("propulsion coolant pump manual");
        other_project.workspace = Some("alpha".to_string());
        other_project.project = Some("p2".to_string());
        substrate.remember(&other_project).await.unwrap();

        let mut other_workspace = request("propulsion coolant history notes");
        other_workspace.workspace = Some("beta".to_string());
        other_workspace.project = Some("p1".to_string());
        substrate.remember(&other_workspace).await.unwrap();

        let mut rival = request("propulsion coolant rival schematic");
        rival.owner = OTHER_OWNER.to_string();
        let rival_id = substrate.remember(&rival).await.unwrap();

        let mut query = vector_only("propulsion coolant");
        query.workspace = "alpha".to_string();
        query.project = "p1".to_string();
        let hits = substrate.recall_hybrid(&query).await.unwrap();
        let ids: Vec<&str> = hits.iter().map(|hit| hit.record_id.as_str()).collect();
        assert!(ids.contains(&in_scope_id.as_str()));
        assert_eq!(
            hits.iter()
                .filter(|hit| hit.text.contains("coolant"))
                .count(),
            1
        );

        let query = vector_only("propulsion coolant");
        let hits = substrate.recall_hybrid(&query).await.unwrap();
        let ids: Vec<&str> = hits.iter().map(|hit| hit.record_id.as_str()).collect();
        assert_eq!(ids.len(), 3);
        assert!(!ids.contains(&rival_id.as_str()));
    });
}

#[test]
fn due_intentions_fire_and_archive() {
    substrate_test(|| async {
        let substrate = substrate().await;
        let now = rfc3339(0);

        let mut overdue = request("rotate the api keys when the window opens");
        overdue.category = "instructions".to_string();
        overdue.trigger_when = Some(serde_json::json!({ "at": rfc3339(-1), "kind": "time" }));
        let overdue_id = substrate.remember(&overdue).await.unwrap();

        let mut upcoming = request("rotate the tls certs next quarter");
        upcoming.category = "instructions".to_string();
        upcoming.trigger_when = Some(serde_json::json!({ "at": rfc3339(24), "kind": "time" }));
        let upcoming_id = substrate.remember(&upcoming).await.unwrap();

        let mut event_cue = request("ping the deploy channel after a release");
        event_cue.category = "instructions".to_string();
        event_cue.trigger_when = Some(serde_json::json!({ "event": "release", "kind": "event" }));
        substrate.remember(&event_cue).await.unwrap();

        let due = substrate.due_intentions(OWNER, &now).await.unwrap();
        let ids: Vec<&str> = due.iter().map(|record| record.id.as_str()).collect();
        assert_eq!(ids, vec![overdue_id.as_str()]);

        assert!(substrate
            .mark_intention_done(OWNER, &overdue_id)
            .await
            .unwrap());
        assert_eq!(
            substrate
                .get_record(OWNER, &overdue_id)
                .await
                .unwrap()
                .unwrap()
                .state,
            "archived"
        );
        assert!(substrate
            .due_intentions(OWNER, &now)
            .await
            .unwrap()
            .is_empty());
        assert_eq!(
            substrate
                .get_record(OWNER, &upcoming_id)
                .await
                .unwrap()
                .unwrap()
                .state,
            "active"
        );
    });
}

#[test]
fn due_intentions_derived_then_archived_idempotent() {
    substrate_test(|| async {
        let substrate = substrate().await;
        let now = rfc3339(0);

        let mut intention = request("synchronize local vector store when index updates");
        intention.category = "instructions".to_string();
        intention.trigger_when = Some(serde_json::json!({ "at": rfc3339(-2), "kind": "time" }));
        let id = substrate.remember(&intention).await.unwrap();

        let due = substrate.due_intentions(OWNER, &now).await.unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].id, id);

        assert!(substrate
            .mark_intention_done_as(OWNER, &id, "derived")
            .await
            .unwrap());
        let record = substrate.get_record(OWNER, &id).await.unwrap().unwrap();
        assert_eq!(record.state, "derived");
        assert_eq!(
            record
                .trigger_when
                .as_ref()
                .and_then(|v| v.get("fired"))
                .and_then(|v| v.as_bool()),
            Some(true)
        );

        assert!(substrate
            .due_intentions(OWNER, &now)
            .await
            .unwrap()
            .is_empty());

        assert!(substrate
            .mark_intention_done_as(OWNER, &id, "derived")
            .await
            .unwrap());

        assert!(substrate.mark_intention_done(OWNER, &id).await.unwrap());
        let record = substrate.get_record(OWNER, &id).await.unwrap().unwrap();
        assert_eq!(record.state, "archived");

        assert!(substrate.mark_intention_done(OWNER, &id).await.unwrap());

        assert!(substrate
            .mark_intention_done_as(OWNER, &id, "derived")
            .await
            .unwrap());

        assert!(!substrate
            .mark_intention_done_as(OWNER, "missing-id", "derived")
            .await
            .unwrap());
        assert!(!substrate
            .mark_intention_done(OWNER, "missing-id")
            .await
            .unwrap());
    });
}

#[test]
fn matching_intentions() {
    substrate_test(|| async {
        let substrate = substrate().await;

        let mut event_req = request("notify slack on release");
        event_req.category = "instructions".to_string();
        event_req.trigger_when = Some(serde_json::json!({ "event": "release_event" }));
        let event_id = substrate.remember(&event_req).await.unwrap();

        let mut match_req = request("run integration suite on deploy finish");
        match_req.category = "instructions".to_string();
        match_req.trigger_when =
            Some(serde_json::json!({ "event_match": { "kind": "deploy.finished" } }));
        let match_id = substrate.remember(&match_req).await.unwrap();

        let mut milestone_req = request("promote staging after m1");
        milestone_req.category = "instructions".to_string();
        milestone_req.trigger_when = Some(serde_json::json!({ "after_milestone": "m1_complete" }));
        let milestone_id = substrate.remember(&milestone_req).await.unwrap();

        let mut tag_req = request("run security scan on tagged commit");
        tag_req.category = "instructions".to_string();
        tag_req.tags = vec!["tag_hook".to_string()];
        let tag_id = substrate.remember(&tag_req).await.unwrap();

        let results = substrate
            .matching_intentions(OWNER, "release_event")
            .await
            .unwrap();
        let ids: Vec<&str> = results.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, vec![event_id.as_str()]);

        let results = substrate
            .matching_intentions(OWNER, "deploy.finished")
            .await
            .unwrap();
        let ids: Vec<&str> = results.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, vec![match_id.as_str()]);

        let results = substrate
            .matching_intentions(OWNER, "m1_complete")
            .await
            .unwrap();
        let ids: Vec<&str> = results.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, vec![milestone_id.as_str()]);

        let results = substrate
            .matching_intentions(OWNER, "tag_hook")
            .await
            .unwrap();
        let ids: Vec<&str> = results.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, vec![tag_id.as_str()]);

        let results = substrate
            .matching_intentions(OWNER, "non_existent")
            .await
            .unwrap();
        assert!(results.is_empty());

        let intruder = substrate
            .matching_intentions(OTHER_OWNER, "release_event")
            .await
            .unwrap();
        assert!(intruder.is_empty());
    });
}

#[test]
fn procedural_outcomes_accumulate() {
    substrate_test(|| async {
        let substrate = substrate().await;
        let mut procedure = request("roll the database migration with the shadow check");
        procedure.category = "procedural".to_string();
        procedure.steps = Some(vec![
            serde_json::json!({"step": "snapshot", "tool": "phoenix"}),
            serde_json::json!({"step": "migrate", "tool": "sqlx"}),
        ]);
        let id = substrate.remember(&procedure).await.unwrap();

        let record = substrate.get_record(OWNER, &id).await.unwrap().unwrap();
        assert_eq!(record.steps.as_ref().unwrap().len(), 2);

        assert!(substrate
            .record_procedure_outcome(OWNER, &id, true)
            .await
            .unwrap());
        assert!(substrate
            .record_procedure_outcome(OWNER, &id, true)
            .await
            .unwrap());
        assert!(substrate
            .record_procedure_outcome(OWNER, &id, false)
            .await
            .unwrap());

        let record = substrate.get_record(OWNER, &id).await.unwrap().unwrap();
        assert_eq!(record.success_count, 2);
        assert_eq!(record.fail_count, 1);
    });
}

#[test]
fn write_summary_writes_hierarchical_nodes() {
    substrate_test(|| async {
        let substrate = substrate().await;
        let id = substrate
            .write_summary(
                OWNER,
                1,
                "2026-10-01/2026-10-31",
                "October: the migration finished and the pager stayed quiet",
                None,
            )
            .await
            .unwrap();

        let record = substrate.get_record(OWNER, &id).await.unwrap().unwrap();
        assert_eq!(record.pillar, "consolidation");
        assert_eq!(record.category, "summary");
        assert_eq!(record.level, Some(1));
        assert_eq!(record.covers.as_deref(), Some("2026-10-01/2026-10-31"));
        assert_eq!(record.embedding.as_ref().unwrap().len(), DIMENSION);

        let hits = substrate
            .recall_hybrid(&vector_only(
                "October: the migration finished and the pager stayed quiet",
            ))
            .await
            .unwrap();
        assert!(hits.iter().any(|hit| hit.record_id == id));
    });
}

#[test]
fn blackboard_roundtrip_and_sections() {
    substrate_test(|| async {
        let substrate = substrate().await;

        let first = substrate
            .blackboard_post(
                OWNER,
                "tasks",
                "refuel",
                serde_json::json!({"task": "refuel the generator", "priority": 3}),
                "agent-a",
            )
            .await
            .unwrap();
        let second = substrate
            .blackboard_post(
                OWNER,
                "tasks",
                "drain",
                serde_json::json!({"task": "drain the tank", "priority": 1}),
                "agent-b",
            )
            .await
            .unwrap();
        substrate
            .blackboard_post(
                OWNER,
                "notes",
                "",
                serde_json::json!({"note": "the tank smells odd"}),
                "agent-a",
            )
            .await
            .unwrap();

        let tasks = substrate.blackboard_read(OWNER, "tasks").await.unwrap();
        assert_eq!(tasks.len(), 2);
        assert!(tasks.iter().all(|entry| entry.topic == "tasks"));
        assert!(tasks.iter().any(|entry| entry.id == first));
        assert!(tasks.iter().any(|entry| entry.id == second));
        let refuel = tasks.iter().find(|entry| entry.key == "refuel").unwrap();
        assert_eq!(refuel.written_by, "agent-a");
        assert_eq!(
            refuel.payload.as_ref().unwrap()["task"],
            "refuel the generator"
        );
        assert_eq!(refuel.payload.as_ref().unwrap()["priority"], 3);

        let notes = substrate.blackboard_read(OWNER, "notes").await.unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(
            notes[0].payload.as_ref().unwrap()["note"],
            "the tank smells odd"
        );

        assert!(substrate
            .blackboard_read(OWNER, "signals")
            .await
            .unwrap()
            .is_empty());
        assert!(substrate
            .blackboard_read(OTHER_OWNER, "tasks")
            .await
            .unwrap()
            .is_empty());

        let direct_refuel = substrate
            .blackboard_read_key(OWNER, "tasks", "refuel")
            .await
            .unwrap();
        assert!(direct_refuel.is_some());
        assert_eq!(direct_refuel.unwrap().id, first);
        assert!(substrate
            .blackboard_read_key(OWNER, "tasks", "nonexistent")
            .await
            .unwrap()
            .is_none());
        assert!(substrate
            .blackboard_read_key(OTHER_OWNER, "tasks", "refuel")
            .await
            .unwrap()
            .is_none());

        assert!(substrate
            .blackboard_post(
                OWNER,
                "tasks",
                "",
                serde_json::json!("a bare string"),
                "agent-a"
            )
            .await
            .is_err());
    });
}

#[test]
fn subject_lookup_finds_active_records_for_reconciliation() {
    substrate_test(|| async {
        let substrate = substrate().await;
        let mut fact = request("the deployment window is tuesday morning");
        fact.about = Some("deploy-window".to_string());
        substrate.remember(&fact).await.unwrap();

        let mut provenance_target = request("the deployment window is tuesday morning too");
        provenance_target.about = Some("deploy-window".to_string());
        let target_id = substrate.remember(&provenance_target).await.unwrap();
        substrate
            .corroborate(OWNER, &target_id, "agent-a")
            .await
            .unwrap();

        let found = substrate
            .find_active_about(OWNER, "deploy-window", 10)
            .await
            .unwrap();
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|record| record.state == "active"));
    });
}

#[test]
fn spatial_payload_roundtrips_and_validates() {
    substrate_test(|| async {
        let substrate = substrate().await;
        use phoenix_storage_surrealdb::memory_substrate::SpatialPayload;

        let point = SpatialPayload {
            kind: "point".to_string(),
            frame: Some("wgs84".to_string()),
            units: Some("degrees".to_string()),
            coordinates: vec![-73.935242, 40.730610],
            uncertainty: Some(5.0),
        };
        let id = substrate
            .remember(&request("the office is near union square").with_spatial(point))
            .await
            .unwrap();
        let record = substrate.get_record(OWNER, &id).await.unwrap().unwrap();
        let stored = record
            .spatial
            .expect("the record carries its spatial payload");
        assert_eq!(stored.kind, "point");
        assert_eq!(stored.frame.as_deref(), Some("wgs84"));
        assert_eq!(stored.units.as_deref(), Some("degrees"));
        assert_eq!(stored.coordinates, vec![-73.935242, 40.730610]);
        assert_eq!(stored.uncertainty, Some(5.0));

        let region = SpatialPayload {
            kind: "region".to_string(),
            frame: None,
            units: Some("meters".to_string()),
            coordinates: vec![0.0, 0.0, 10.0, 0.0, 0.0, 10.0],
            uncertainty: None,
        };
        let region_id = substrate
            .remember(&request("the staging area bounds").with_spatial(region))
            .await
            .unwrap();
        assert_eq!(
            substrate
                .get_record(OWNER, &region_id)
                .await
                .unwrap()
                .unwrap()
                .spatial
                .unwrap()
                .kind,
            "region"
        );

        let bad_kind = SpatialPayload {
            kind: "circle".to_string(),
            ..SpatialPayload::default()
        };
        assert!(substrate
            .remember(&request("bad kind").with_spatial(bad_kind))
            .await
            .is_err());

        let odd = SpatialPayload {
            coordinates: vec![1.0, 2.0, 3.0],
            ..SpatialPayload::default()
        };
        assert!(substrate
            .remember(&request("odd length").with_spatial(odd))
            .await
            .is_err());

        let nan = SpatialPayload {
            coordinates: vec![f64::NAN, 0.0],
            ..SpatialPayload::default()
        };
        assert!(substrate
            .remember(&request("nan coordinate").with_spatial(nan))
            .await
            .is_err());

        let path = SpatialPayload {
            kind: "path".to_string(),
            coordinates: vec![0.0, 0.0, 1.0, 1.0, 2.0, 0.0],
            ..SpatialPayload::default()
        };
        assert!(substrate
            .remember(&request("the route").with_spatial(path))
            .await
            .is_ok());

        let small_region = SpatialPayload {
            kind: "region".to_string(),
            coordinates: vec![0.0, 0.0, 1.0, 1.0],
            ..SpatialPayload::default()
        };
        assert!(substrate
            .remember(&request("tiny region").with_spatial(small_region))
            .await
            .is_err());
    });
}

#[test]
fn parametric_registry_roundtrips_and_is_owner_scoped() {
    substrate_test(|| async {
        let substrate = substrate().await;
        use phoenix_storage_surrealdb::memory_substrate::ParametricRegistryRow;

        let mut row = ParametricRegistryRow {
            owner: OWNER.to_string(),
            model_id: "mercury-3".to_string(),
            provider: Some("inception".to_string()),
            version: Some("3.0".to_string()),
            training_method: Some("diffusion".to_string()),
            dataset_ref: Some("phoenix-private".to_string()),
            repo_ref: Some("github:inception/mercury".to_string()),
            ..ParametricRegistryRow::default()
        };
        let id = substrate.upsert_parametric_registry(&row).await.unwrap();
        assert!(!id.is_empty());

        let got = substrate
            .get_parametric_registry(OWNER, &id)
            .await
            .unwrap()
            .expect("the row is readable");
        assert_eq!(got.model_id, "mercury-3");
        assert_eq!(got.provider.as_deref(), Some("inception"));
        assert_eq!(got.training_method.as_deref(), Some("diffusion"));
        assert!(got.created_at.is_some());

        row.record_id = id.clone();
        row.version = Some("3.1".to_string());
        let again = substrate.upsert_parametric_registry(&row).await.unwrap();
        assert_eq!(again, id);

        let list = substrate.list_parametric_registry(OWNER, 10).await.unwrap();
        assert!(list.iter().any(|r| r.record_id == id));

        assert!(substrate
            .get_parametric_registry(OTHER_OWNER, &id)
            .await
            .unwrap()
            .is_none());
        assert!(substrate
            .list_parametric_registry(OTHER_OWNER, 10)
            .await
            .unwrap()
            .is_empty());
        assert!(!substrate
            .delete_parametric_registry(OTHER_OWNER, &id)
            .await
            .unwrap());

        assert!(substrate
            .delete_parametric_registry(OWNER, &id)
            .await
            .unwrap());
        assert!(substrate
            .get_parametric_registry(OWNER, &id)
            .await
            .unwrap()
            .is_none());
    });
}
