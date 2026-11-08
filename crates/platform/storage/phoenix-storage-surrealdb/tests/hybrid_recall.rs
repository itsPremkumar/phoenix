//! The one-query hybrid recall (`src/recall.rs`): vector KNN + BM25 + graph context
//! in a single scoped statement, against a real in-memory SurrealDB 4.0.0 engine.
//!
//! The tests seed records through the crate's own write path (`write_text`, which
//! also derives the HNSW embedding), stamp tenancy with the recall's stamp helper,
//! link graph edges through the repository, and assert on the blended ordering.
//!
//! Each test body runs on a dedicated large-stack thread: the SurrealQL parser
//! recurses once per expression, and the hybrid statement (two candidate subqueries,
//! a union, a graph-annotated hydration, an object envelope) overflows a default
//! test-thread stack on Windows — the same reason [`SurrealEngine::open`] applies the
//! schema on a 64 MB thread.

use std::future::Future;

use phoenix_storage_surrealdb::engine::SurrealEngine;
use phoenix_storage_surrealdb::recall::{RecallQuery, RecallWeights};
use phoenix_storage_surrealdb::support::HashingEmbedding;
use phoenix_storage_surrealdb::SurrealMemoryStore;

const OWNER: &str = "hybrid-recall-owner";
const DIMENSION: usize = 384;

/// Run one async test body on a big-stack thread with its own current-thread runtime.
fn recall_test<F, Fut>(body: F)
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

/// Open a store on a fresh in-memory engine with the full schema applied.
async fn store() -> SurrealMemoryStore {
    let engine = SurrealEngine::open_in_memory().await.unwrap();
    SurrealMemoryStore::new(engine)
}

/// Seed one record through the house write path and return its Phoenix id.
async fn seed(store: &SurrealMemoryStore, content: &str) -> String {
    store
        .write_text(OWNER, "global", "semantic", content, None, Vec::new())
        .await
        .unwrap()
}

/// Seed one record and stamp its workspace/project tenancy axes.
async fn seed_scoped(
    store: &SurrealMemoryStore,
    content: &str,
    workspace: Option<&str>,
    project: Option<&str>,
) -> String {
    let id = seed(store, content).await;
    store
        .stamp_memory_tenancy(OWNER, &id, workspace, project)
        .await
        .unwrap();
    id
}

fn embed(text: &str) -> Vec<f32> {
    assert_eq!(HashingEmbedding::DEFAULT_DIMENSIONS, DIMENSION);
    HashingEmbedding::default().embed_sync(text)
}

/// A vector-only recall: no text, all weight on the HNSW signal.
fn vector_only(content: &str) -> RecallQuery {
    RecallQuery {
        workspace: String::new(),
        project: String::new(),
        owner: OWNER.to_string(),
        query_text: String::new(),
        query_vector: embed(content),
        limit: 20,
        weights: RecallWeights {
            vector: 1.0,
            text: 0.0,
            graph: 0.0,
        },
        graph_depth: 1,
    }
}

#[test]
fn pure_vector_recall_orders_by_similarity() {
    recall_test(|| async {
        let store = store().await;
        let close = seed(&store, "ferrous magnetic alloy compounds").await;
        let nearer = seed(&store, "ferrous magnetic alloys").await;
        let unrelated = seed(&store, "colonial maritime trade routes").await;

        let hits = store
            .recall_hybrid(&vector_only("ferrous magnetic alloys"))
            .await
            .unwrap();

        assert!(!hits.is_empty());
        // The record whose embedding is (near) the query vector itself is first.
        assert_eq!(hits[0].record_id, nearer);
        // The lexically unrelated record ranks behind both related ones.
        let position = |id: &str| {
            hits.iter()
                .position(|hit| hit.record_id == id)
                .unwrap_or(usize::MAX)
        };
        assert!(position(&nearer) < position(&close));
        assert!(position(&nearer) < position(&unrelated));
        // Scores stay inside the blended range and descend.
        assert!(hits[0].score > 0.99);
        assert!(hits.windows(2).all(|pair| pair[0].score >= pair[1].score));
    });
}

#[test]
fn pure_text_recall_hits_a_distinct_term_via_bm25() {
    recall_test(|| async {
        let store = store().await;
        let matching = seed(&store, "the kumquat harvest surplus was traded inland").await;
        seed(&store, "routine ledger reconciliation completed").await;

        let query = RecallQuery {
            query_text: "kumquat".to_string(),
            query_vector: embed("routine ledger reconciliation"),
            weights: RecallWeights {
                vector: 0.0,
                text: 1.0,
                graph: 0.0,
            },
            ..RecallQuery::new(OWNER, "kumquat", embed("routine ledger reconciliation"))
        };
        let hits = store.recall_hybrid(&query).await.unwrap();

        assert!(!hits.is_empty());
        // Exactly one record contains the term, and the full-text signal puts it
        // first with the maximum score.
        assert_eq!(hits[0].record_id, matching);
        assert!(hits[0].score > 0.99, "best text hit should score 1.0");
        assert!(hits[0].text.contains("kumquat"));
    });
}

#[test]
fn hybrid_weights_flip_the_ordering_between_signals() {
    recall_test(|| async {
        let store = store().await;
        // Text half: contains the query term. Vector half: unrelated to the query
        // vector, which is the embedding of the other record's content.
        let text_match = seed(&store, "kumquat orchard handbook").await;
        let vector_match = seed(&store, "xylophone rehearsal notes").await;

        let mut query = RecallQuery::new(OWNER, "kumquat", embed("xylophone rehearsal"));

        query.weights = RecallWeights {
            vector: 1.0,
            text: 0.0,
            graph: 0.0,
        };
        let vector_led = store.recall_hybrid(&query).await.unwrap();
        assert_eq!(vector_led[0].record_id, vector_match);

        query.weights = RecallWeights {
            vector: 0.0,
            text: 1.0,
            graph: 0.0,
        };
        let text_led = store.recall_hybrid(&query).await.unwrap();
        assert_eq!(text_led[0].record_id, text_match);
    });
}

#[test]
fn default_weights_blend_vector_over_text() {
    recall_test(|| async {
        let store = store().await;
        let text_match = seed(&store, "kumquat orchard handbook").await;
        let vector_match = seed(&store, "xylophone rehearsal notes").await;

        // Defaults (0.6 vector / 0.3 text / 0.1 graph) with a query vector aimed at
        // the xylophone record: the semantic signal dominates the lexical one, whose
        // hit still arrives second because its text score is the maximum.
        let query = RecallQuery::new(OWNER, "kumquat", embed("xylophone rehearsal notes"));
        let hits = store.recall_hybrid(&query).await.unwrap();

        assert!(hits.len() >= 2);
        assert_eq!(hits[0].record_id, vector_match);
        let lexical_hit = hits
            .iter()
            .find(|hit| hit.record_id == text_match)
            .expect("the text match must still be recalled");
        assert!(hits[0].score > lexical_hit.score);
        // Scores are normalized into [0, 1].
        assert!((0.0..=1.0).contains(&hits[0].score));
    });
}

#[test]
fn recall_is_scoped_by_owner_workspace_and_project() {
    recall_test(|| async {
        let store = store().await;
        let other_owner = "hybrid-recall-intruder";

        let in_scope = seed_scoped(
            &store,
            "propulsion coolant loop diagram",
            Some("alpha"),
            Some("p1"),
        )
        .await;
        seed_scoped(
            &store,
            "propulsion coolant pump manual",
            Some("alpha"),
            Some("p2"),
        )
        .await;
        seed_scoped(
            &store,
            "propulsion coolant history notes",
            Some("beta"),
            Some("p1"),
        )
        .await;
        store
            .write_text(
                other_owner,
                "global",
                "semantic",
                "propulsion coolant rival schematic",
                None,
                Vec::new(),
            )
            .await
            .unwrap();

        let mut query = vector_only("propulsion coolant");
        query.workspace = "alpha".to_string();
        query.project = "p1".to_string();
        let hits = store.recall_hybrid(&query).await.unwrap();

        let ids: Vec<&str> = hits.iter().map(|hit| hit.record_id.as_str()).collect();
        assert!(
            ids.contains(&in_scope.as_str()),
            "the in-scope record must be recalled"
        );
        assert!(
            hits.iter().all(|hit| hit.text.contains("diagram")),
            "only the alpha/p1 record may surface, got {ids:?}"
        );
        // The rival owner's record never crosses the boundary, even though the
        // vector half's table carries no workspace/project columns of its own.
        assert!(hits
            .iter()
            .all(|hit| !hit.text.contains("rival") && !hit.text.contains("beta")));
    });
}

#[test]
fn graph_context_is_populated_from_memory_rel_edges() {
    recall_test(|| async {
        let store = store().await;
        let source = seed(&store, "tide gauge calibration protocol").await;
        let target = seed(&store, "tide gauge maintenance windows").await;
        store
            .link(&source, &target, "relates_to", 1.0)
            .await
            .unwrap();

        let mut query = vector_only("tide gauge calibration");
        query.weights.graph = 0.0;
        let hits = store.recall_hybrid(&query).await.unwrap();

        let source_hit = hits
            .iter()
            .find(|hit| hit.record_id == source)
            .expect("the queried record must be recalled");
        assert!(
            source_hit.graph_context.iter().any(|id| id == &target),
            "outgoing edge must appear in the graph context: {:?}",
            source_hit.graph_context
        );

        // The reverse direction is part of the same context.
        let mut reverse = vector_only("tide gauge maintenance");
        reverse.weights.graph = 0.0;
        let reverse_hits = store.recall_hybrid(&reverse).await.unwrap();
        let target_hit = reverse_hits
            .iter()
            .find(|hit| hit.record_id == target)
            .expect("the linked record must be recalled");
        assert!(
            target_hit.graph_context.iter().any(|id| id == &source),
            "incoming edge must appear in the graph context: {:?}",
            target_hit.graph_context
        );
    });
}

#[test]
fn graph_depth_controls_context_hops() {
    recall_test(|| async {
        let store = store().await;
        let a = seed(&store, "orchard irrigation schedule").await;
        let b = seed(&store, "orchard irrigation valves").await;
        let c = seed(&store, "orchard irrigation warranty").await;
        store.link(&a, &b, "relates_to", 1.0).await.unwrap();
        store.link(&b, &c, "relates_to", 1.0).await.unwrap();

        let mut one_hop = vector_only("orchard irrigation schedule");
        one_hop.graph_depth = 1;
        let hits = store.recall_hybrid(&one_hop).await.unwrap();
        let a_one = hits.iter().find(|hit| hit.record_id == a).unwrap();
        assert!(a_one.graph_context.iter().any(|id| id == &b));
        assert!(!a_one.graph_context.iter().any(|id| id == &c));

        let mut two_hops = vector_only("orchard irrigation schedule");
        two_hops.graph_depth = 2;
        let hits = store.recall_hybrid(&two_hops).await.unwrap();
        let a_two = hits.iter().find(|hit| hit.record_id == a).unwrap();
        assert!(a_two.graph_context.iter().any(|id| id == &b));
        assert!(a_two.graph_context.iter().any(|id| id == &c));
    });
}

#[test]
fn graph_weight_boosts_connected_records() {
    recall_test(|| async {
        let store = store().await;
        // All weight on the graph signal, so connectivity alone orders the hits:
        // one record carries two `memory_rel` edges, the other is isolated.
        let plain = seed(&store, "harbor fog signal archive").await;
        let connected = seed(&store, "harbor fog horn maintenance").await;
        let anchor = seed(&store, "harbor fog visibility log").await;
        store
            .link(&connected, &anchor, "relates_to", 1.0)
            .await
            .unwrap();
        store
            .link(&connected, &plain, "relates_to", 1.0)
            .await
            .unwrap();

        let mut query = vector_only("harbor fog signal archive");
        query.weights = RecallWeights {
            vector: 0.0,
            text: 0.0,
            graph: 1.0,
        };
        let hits = store.recall_hybrid(&query).await.unwrap();

        let connected_hit = hits.iter().find(|hit| hit.record_id == connected).unwrap();
        let plain_hit = hits.iter().find(|hit| hit.record_id == plain).unwrap();
        assert!(
            connected_hit.score > plain_hit.score,
            "the record with two graph neighbours must outscore the isolated one under a \
             graph-only weighting"
        );
        assert_eq!(connected_hit.graph_context.len(), 2);
        assert_eq!(plain_hit.graph_context.len(), 1);
    });
}

#[test]
fn empty_index_returns_no_hits() {
    recall_test(|| async {
        let store = store().await;

        let query = RecallQuery::new(OWNER, "anything", embed("anything"));
        let hits = store.recall_hybrid(&query).await.unwrap();
        assert!(hits.is_empty());

        // And the vector-only statement shape on an empty index.
        let hits = store.recall_hybrid(&vector_only("anything")).await.unwrap();
        assert!(hits.is_empty());
    });
}

#[test]
fn a_bad_query_vector_is_rejected_before_any_query_runs() {
    recall_test(|| async {
        let store = store().await;

        let mut query = vector_only("anything");
        query.query_vector = vec![0.5; DIMENSION - 1];
        assert!(store.recall_hybrid(&query).await.is_err());

        let mut query = vector_only("anything");
        query.query_vector = vec![f32::NAN; DIMENSION];
        assert!(store.recall_hybrid(&query).await.is_err());
    });
}

#[test]
fn limit_truncates_and_weights_survive_serde_defaults() {
    recall_test(|| async {
        let store = store().await;
        for content in [
            "lighthouse lens assembly",
            "lighthouse lens rotation",
            "lighthouse keeper logbook",
            "lighthouse storm shutters",
        ] {
            seed(&store, content).await;
        }

        let mut query = vector_only("lighthouse lens");
        query.limit = 2;
        let hits = store.recall_hybrid(&query).await.unwrap();
        assert_eq!(hits.len(), 2);

        // The serde surface: an absent weights block deserializes to the documented
        // 0.6/0.3/0.1 defaults, and an absent limit/graph_depth to 20/1.
        let json = serde_json::json!({
            "owner": OWNER,
            "query_text": "lighthouse",
            "query_vector": embed("lighthouse lens"),
        });
        let parsed: RecallQuery = serde_json::from_value(json).unwrap();
        assert_eq!(parsed.limit, 20);
        assert_eq!(parsed.graph_depth, 1);
        assert_eq!(parsed.weights, RecallWeights::default());
    });
}
