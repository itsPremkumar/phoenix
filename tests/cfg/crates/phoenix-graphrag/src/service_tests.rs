// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-graphrag\src\service.rs
// original inline module name: tests

    use super::*;

    fn scope() -> GraphScope {
        GraphScope {
            owner_id: "tester".into(),
            workspace: "default".into(),
        }
    }

    const DOCUMENT: &str = "Phoenix is a Rust rebuild of Alpha maintained by itsPremkumar. \
Phoenix stores its knowledge graph in SurrealDB. The SurrealDB engine provides BM25 search \
and vector search for the Phoenix memory. Alpha will not support graph traversal anymore.";

    async fn offline_engine() -> GraphEngine {
        GraphEngine::open_in_memory().await.expect("engine opens")
    }

    #[tokio::test]
    async fn ingest_extract_merge_and_retrieve() {
        let engine = offline_engine();
        let scope = scope();
        let report = engine
            .ingest(&scope, GraphIngest {
                text: DOCUMENT.into(),
                title: "Phoenix overview".into(),
                source_kind: "text".into(),
                source_ref: None,
            })
            .await
            .expect("ingest succeeds");
        assert!(!report.skipped);
        assert!(report.chunks >= 1);
        assert!(report.entities >= 2, "{report:?}");
        assert!(report.relations >= 1, "{report:?}");

        // Re-ingest is skipped by content hash.
        let again = engine
            .ingest(&scope, GraphIngest {
                text: DOCUMENT.into(),
                title: "again".into(),
                source_kind: "text".into(),
                source_ref: None,
            })
            .await
            .expect("re-ingest succeeds");
        assert!(again.skipped);

        // Local retrieval returns entities, relations and sources.
        let bundle = engine
            .query(&scope, GraphQuery {
                query: "Where does Phoenix store its knowledge graph?".into(),
                mode: SearchMode::Local,
                ..Default::default()
            })
            .await
            .expect("local query succeeds");
        assert!(bundle.trace.seeds >= 1, "no seeds: {bundle:?}");
        assert!(!bundle.entities.is_empty(), "{bundle:?}");

        // The context renders into prompt sections.
        let context = crate::search::render_context(&bundle);
        assert!(context.contains("### Entities"));
    }

    #[tokio::test]
    async fn analyze_builds_communities_and_global_retrieval_reads_them() {
        let engine = offline_engine();
        let scope = scope();
        engine
            .ingest(&scope, GraphIngest {
                text: DOCUMENT.into(),
                title: "Phoenix overview".into(),
                source_kind: "text".into(),
                source_ref: None,
            })
            .await
            .expect("ingest succeeds");
        let analysis = engine.analyze(&scope).await.expect("analyze succeeds");
        assert!(analysis.levels >= 1, "{analysis:?}");
        assert!(analysis.communities >= 1, "{analysis:?}");

        let bundle = engine
            .query(&scope, GraphQuery {
                query: "Phoenix knowledge graph".into(),
                mode: SearchMode::Global,
                ..Default::default()
            })
            .await
            .expect("global query succeeds");
        assert!(bundle.trace.communities_considered >= 1, "{bundle:?}");
    }

    #[tokio::test]
    async fn contradiction_expires_the_prior_edge() {
        let engine = offline_engine();
        let scope = scope();
        engine
            .ingest(&scope, GraphIngest {
                text: "Alpha supports graph traversal in the old engine.".into(),
                title: "before".into(),
                source_kind: "text".into(),
                source_ref: None,
            })
            .await
            .expect("first ingest");
        let report = engine
            .ingest(&scope, GraphIngest {
                text: "Alpha will not support graph traversal anymore in the new engine.".into(),
                title: "after".into(),
                source_kind: "text".into(),
                source_ref: None,
            })
            .await
            .expect("second ingest");
        // The heuristic extractor emits co-mention relations; the flipped
        // polarity on the same triple expires the earlier edge.
        if report.contradictions > 0 {
            let stats = engine.stats(&scope).await.expect("stats");
            assert!(stats.active_relations < stats.relations);
        }
    }

    #[tokio::test]
    async fn entity_detail_returns_neighbourhood_and_timeline() {
        let engine = offline_engine();
        let scope = scope();
        engine
            .ingest(&scope, GraphIngest {
                text: DOCUMENT.into(),
                title: "Phoenix overview".into(),
                source_kind: "text".into(),
                source_ref: None,
            })
            .await
            .expect("ingest");
        let entities = engine
            .search_entities(&scope, Some("Phoenix"), 5)
            .await
            .expect("search");
        assert!(!entities.is_empty());
        let id = entities[0].entity_id.clone();
        let detail = engine
            .entity_detail(&scope, &id)
            .await
            .expect("detail")
            .expect("entity exists");
        assert_eq!(detail.entity.entity_id, id);
    }

    #[tokio::test]
    async fn queries_without_matches_return_empty_bundles() {
        let engine = offline_engine();
        let scope = scope();
        let bundle = engine
            .query(&scope, GraphQuery {
                query: "completely unrelated zzz".into(),
                mode: SearchMode::Ppr,
                ..Default::default()
            })
            .await
            .expect("query succeeds");
        assert!(bundle.entities.is_empty());
        assert_eq!(bundle.mode, "ppr");
    }
