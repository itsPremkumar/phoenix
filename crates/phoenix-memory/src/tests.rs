//! The memory subsystem's tests.
//!
//! Every test here uses a real SQLite database: there is no mock store, because the
//! behaviour that matters in a memory system (deduplication, isolation, lifecycle,
//! ranking) is exactly the behaviour a mock would hide.

use std::sync::Arc;

use phoenix_core::PhoenixError;
use tempfile::tempdir;

use crate::consolidation::{similarity, subjects_collide};
use crate::context::{compress, ContextAssembler};
use crate::policy::{Consent, MemoryState, Provenance, ProvenanceSource, RelationKind, Sensitivity};
use crate::preferences::PreferenceService;
use crate::retrieval::{
    match_expression, HashingEmbedder, HybridRetriever, RetrievalOptions, TrustReranker,
};
use crate::service::{cosine, MemoryService, MemoryWrite};
use crate::types::MemoryType;

async fn service() -> MemoryService {
    let dir = tempdir().unwrap();
    let store = Arc::new(Store::new(&dir.path().join("m.db")).unwrap());
    MemoryService::new(store)
}

async fn service_with_embedder() -> MemoryService {
    let dir = tempdir().unwrap();
    let store = Arc::new(Store::new(&dir.path().join("m.db")).unwrap());
    MemoryService::new(store).with_embedder(Arc::new(HashingEmbedder::default()))
}

use phoenix_storage::Store;

fn provenance(source: &str) -> Provenance {
    Provenance::single(ProvenanceSource::new(source))
}

// ---- the original contract -------------------------------------------------

#[tokio::test]
async fn add_and_search_keyword() {
    let s = service().await;
    let id = s
        .add(
            "semantic",
            "workspace",
            "Rust uses ownership for memory safety",
            Some("rust notes"),
            &["rust"],
            0.9,
            1.0,
        )
        .await
        .unwrap();
    assert!(!id.is_empty());
    let hits = s.search("ownership", None, 10).await.unwrap();
    assert_eq!(hits.len(), 1);
    assert!(hits[0].item.content.contains("ownership"));
}

#[tokio::test]
async fn staged_memory_is_invisible_until_approved_and_rejection_discards_it() {
    let service = service().await;
    let staged = service
        .stage_proposal(
            "semantic".into(),
            "workspace".into(),
            "The user prefers concise status updates".into(),
            Some("Prefers concise status updates".into()),
            vec!["preference".into()],
            0.9,
            0.7,
            "Explicitly stated durable preference".into(),
        )
        .await
        .unwrap();
    assert!(service
        .search("concise status", None, 10)
        .await
        .unwrap()
        .is_empty());
    assert_eq!(service.pending_proposals().await.unwrap().len(), 1);
    let saved_id = service.approve_proposal(&staged.id).await.unwrap().unwrap();
    assert!(service.get(&saved_id).await.unwrap().is_some());
    assert!(service.pending_proposals().await.unwrap().is_empty());
    assert!(service
        .approve_proposal(&staged.id)
        .await
        .unwrap()
        .is_none());

    let rejected = service
        .stage_proposal(
            "semantic".into(),
            "workspace".into(),
            "Temporary note".into(),
            None,
            vec![],
            0.7,
            0.4,
            "Potentially useful".into(),
        )
        .await
        .unwrap();
    assert!(service.reject_proposal(&rejected.id).await.unwrap());
    assert!(!service.reject_proposal(&rejected.id).await.unwrap());
    assert_eq!(service.pending_proposals().await.unwrap().len(), 0);
}

#[tokio::test]
async fn search_uses_multiple_terms_and_respects_scope() {
    let service = service().await;
    service
        .add(
            "semantic",
            "workspace",
            "Phoenix stores local state in SQLite with durable transactions",
            None::<String>,
            &["phoenix", "sqlite"],
            0.9,
            0.8,
        )
        .await
        .unwrap();
    service
        .add(
            "semantic",
            "private-test-scope",
            "Phoenix stores unrelated secret records in another scope",
            None::<String>,
            &["phoenix"],
            1.0,
            1.0,
        )
        .await
        .unwrap();

    let hits = service
        .search(
            "where does Phoenix store durable state in SQLite",
            Some("workspace"),
            5,
        )
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert!(hits[0].item.content.contains("durable transactions"));
}

#[tokio::test]
async fn retrieved_context_is_source_attributed_bounded_and_marked_untrusted() {
    let service = service().await;
    service
        .add(
            "procedural",
            "workspace",
            format!(
                "Use SQLite for a project note. {}",
                "untrusted ".repeat(500)
            ),
            None::<String>,
            &["sqlite"],
            0.8,
            0.9,
        )
        .await
        .unwrap();
    let context = service
        .context_for_scoped("SQLite project note", Some("workspace"), 4, 1024)
        .await
        .unwrap();
    assert!(context.len() <= 1024);
    assert!(context.contains("untrusted; relevance is not truth confidence"));
    assert!(context.contains("\"source\":\"agent\""));
    assert!(context.contains("\"relevance\":"));
}

#[tokio::test]
async fn rejects_invalid_memory_values_before_persistence() {
    let service = service().await;
    let error = service
        .add(
            "semantic",
            "workspace",
            "bad",
            None::<String>,
            &[],
            2.0,
            0.5,
        )
        .await
        .unwrap_err();
    assert!(matches!(error, PhoenixError::Invalid(_)));
    assert!(service.list("workspace", 10).await.unwrap().is_empty());
}

#[tokio::test]
async fn configured_retention_assigns_expiry_to_new_records() {
    let service = service().await.with_retention_days(30);
    let id = service
        .add(
            "semantic",
            "workspace",
            "expires according to local policy",
            None::<String>,
            &[],
            0.5,
            0.5,
        )
        .await
        .unwrap();
    let item = service.get(&id).await.unwrap().unwrap();
    let remaining = chrono::DateTime::parse_from_rfc3339(item.expires_at.as_deref().unwrap())
        .unwrap()
        .with_timezone(&chrono::Utc)
        - chrono::Utc::now();
    assert!(remaining.num_days() >= 29);
    assert!(remaining.num_days() <= 30);
}

#[test]
fn cosine_rejects_non_finite_or_oversized_vectors() {
    assert_eq!(cosine(&[1.0, f32::NAN], &[1.0, 2.0]), 0.0);
    assert_eq!(cosine(&vec![1.0; 8193], &vec![1.0; 8193]), 0.0);
    assert!((cosine(&[1.0, 1.0], &[1.0, 1.0]) - 1.0).abs() < 1e-12);
}

#[tokio::test]
async fn context_for_assembles_prompt() {
    let s = service().await;
    s.add(
        "semantic",
        "workspace",
        "Detail A about the project",
        None::<String>,
        &["a"],
        0.5,
        1.0,
    )
    .await
    .unwrap();
    s.add(
        "semantic",
        "workspace",
        "Detail B about the project",
        None::<String>,
        &["b"],
        0.8,
        1.0,
    )
    .await
    .unwrap();
    let ctx = s.context_for("project", 5).await.unwrap();
    assert!(ctx.contains("Detail A"));
    assert!(ctx.contains("Detail B"));
}

#[tokio::test]
async fn forget_removes_item() {
    let s = service().await;
    let id = s
        .add(
            "semantic",
            "workspace",
            "ephemeral",
            None::<String>,
            &[],
            0.5,
            1.0,
        )
        .await
        .unwrap();
    s.forget(&id).await.unwrap();
    let hits = s.search("ephemeral", None, 5).await.unwrap();
    assert!(hits.is_empty());
}

// ---- the taxonomy ----------------------------------------------------------

#[test]
fn every_memory_type_round_trips_through_its_wire_name() {
    for memory_type in MemoryType::ALL {
        assert_eq!(
            MemoryType::parse(memory_type.as_str()),
            Some(*memory_type),
            "{memory_type:?} did not round-trip"
        );
    }
    assert_eq!(MemoryType::ALL.len(), 24);
}

#[test]
fn an_unknown_memory_type_is_rejected_rather_than_coerced() {
    assert!(MemoryType::parse("not-a-type").is_none());
    assert!(MemoryType::parse("").is_none());
}

#[tokio::test]
async fn an_unknown_memory_type_is_rejected_before_persistence() {
    let service = service().await;
    let error = service
        .add(
            "not-a-type",
            "workspace",
            "content",
            None::<String>,
            &[],
            0.5,
            0.5,
        )
        .await
        .unwrap_err();
    assert!(matches!(error, PhoenixError::Invalid(_)));
    assert!(service.list("workspace", 10).await.unwrap().is_empty());
}

#[test]
fn the_cognitive_tiers_map_onto_the_structured_projections() {
    assert_eq!(
        MemoryType::Episodic.cognitive_tier(),
        Some(phoenix_storage::Tier::Episodic)
    );
    assert_eq!(
        MemoryType::Working.cognitive_tier(),
        Some(phoenix_storage::Tier::Working)
    );
    assert!(MemoryType::Preference.cognitive_tier().is_none());
}

#[test]
fn transient_and_durable_types_are_distinguished() {
    assert!(MemoryType::Working.is_transient());
    assert!(MemoryType::Sensory.is_transient());
    assert!(MemoryType::ShortTerm.is_transient());
    assert!(!MemoryType::Semantic.is_transient());
    assert!(MemoryType::Semantic.is_durable());
    assert!(MemoryType::Preference.is_private());
}

// ---- the typed record ------------------------------------------------------

#[tokio::test]
async fn a_typed_record_carries_its_type_state_and_provenance() {
    let service = service().await;
    let item = service
        .write(
            MemoryWrite::new(MemoryType::Episodic, "the build failed on the release runner")
                .in_scope("workspace")
                .with_provenance(provenance("run")),
        )
        .await
        .unwrap();
    assert_eq!(item.memory_type, MemoryType::Episodic);
    assert_eq!(item.state, MemoryState::Active);
    assert_eq!(item.provenance.len(), 1);
    assert_eq!(item.provenance.sources[0].kind, "run");
    assert!(item.expires_at.is_some());
}

#[tokio::test]
async fn writing_the_same_content_twice_deduplicates() {
    let service = service().await;
    let first = service
        .write(MemoryWrite::new(MemoryType::Note, "the same note").in_scope("workspace"))
        .await
        .unwrap();
    let second = service
        .write(MemoryWrite::new(MemoryType::Note, "the same note").in_scope("workspace"))
        .await
        .unwrap();
    assert_eq!(first.id, second.id);
    assert_eq!(service.list("workspace", 50).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_keyed_record_is_updated_in_place() {
    let service = service().await;
    let first = service
        .write(
            MemoryWrite::new(MemoryType::Working, "checkpoint one").in_scope("workspace").with_key("checkpoint"),
        )
        .await
        .unwrap();
    let second = service
        .write(
            MemoryWrite::new(MemoryType::Working, "checkpoint two").in_scope("workspace").with_key("checkpoint"),
        )
        .await
        .unwrap();
    assert_eq!(first.id, second.id);
    let live = service.list_typed(MemoryType::Working, "workspace", 10).await.unwrap();
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].content, "checkpoint two");
}

#[tokio::test]
async fn a_fact_without_provenance_is_rejected() {
    let service = service().await;
    let error = service
        .write(MemoryWrite::new(MemoryType::Semantic, "the sky is blue").in_scope("workspace"))
        .await
        .unwrap_err();
    assert!(matches!(error, PhoenixError::Invalid(_)));
    assert!(service.list("workspace", 10).await.unwrap().is_empty());
}

#[tokio::test]
async fn an_observation_does_not_need_provenance() {
    let service = service().await;
    let item = service
        .write(MemoryWrite::new(MemoryType::Episodic, "we saw a build failure").in_scope("workspace"))
        .await
        .unwrap();
    assert!(!item.id.is_empty());
}

#[tokio::test]
async fn an_invalidated_record_is_no_longer_retrieved() {
    let service = service().await;
    let item = service
        .write(MemoryWrite::new(MemoryType::Note, "temporary observation").in_scope("workspace"))
        .await
        .unwrap();
    assert!(service.invalidate(&item.id, MemoryState::Deleted).await.unwrap());
    let hits = service.search("temporary observation", Some("workspace"), 10).await.unwrap();
    assert!(hits.is_empty());
    // The record itself is kept, so its provenance survives the withdrawal.
    assert!(service.get(&item.id).await.unwrap().is_some());
}

#[tokio::test]
async fn the_overview_counts_every_memory_type() {
    let service = service().await;
    service
        .write(MemoryWrite::new(MemoryType::Note, "one note").in_scope("workspace"))
        .await
        .unwrap();
    service
        .write(MemoryWrite::new(MemoryType::Note, "another note").in_scope("workspace"))
        .await
        .unwrap();
    let overview = service.overview("workspace").await.unwrap();
    let notes = overview
        .iter()
        .find(|(memory_type, _)| *memory_type == MemoryType::Note)
        .unwrap();
    assert_eq!(notes.1, 2);
}

// ---- hybrid retrieval ------------------------------------------------------

#[tokio::test]
async fn the_lexical_half_finds_a_record_by_keyword() {
    let service = service().await;
    service
        .write(
            MemoryWrite::new(MemoryType::Note, "the deployment pipeline runs cargo build")
                .in_scope("workspace"),
        )
        .await
        .unwrap();
    let retriever = HybridRetriever::new(service);
    let hits = retriever
        .retrieve(
            "deployment pipeline",
            Some("workspace"),
            &RetrievalOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert!(hits[0].lexical_rank.is_some());
}

#[tokio::test]
async fn the_semantic_half_finds_a_record_on_its_own() {
    let service = service_with_embedder().await;
    service
        .write(
            MemoryWrite::new(MemoryType::Note, "the deployment pipeline runs cargo build")
                .in_scope("workspace"),
        )
        .await
        .unwrap();
    let retriever = HybridRetriever::new(service);
    let options = RetrievalOptions {
        lexical_weight: 0.0,
        vector_weight: 1.0,
        ..RetrievalOptions::default()
    };
    let hits = retriever
        .retrieve("cargo build pipeline", Some("workspace"), &options)
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert!(hits[0].vector_rank.is_some());
    assert!(hits[0].lexical_rank.is_none());
}

#[tokio::test]
async fn hybrid_retrieval_fuses_both_halings() {
    let service = service_with_embedder().await;
    service
        .write(
            MemoryWrite::new(MemoryType::Note, "the deployment pipeline runs cargo build")
                .in_scope("workspace"),
        )
        .await
        .unwrap();
    let retriever = HybridRetriever::new(service);
    let hits = retriever
        .retrieve(
            "cargo build pipeline",
            Some("workspace"),
            &RetrievalOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    let hit = &hits[0];
    assert!(hit.lexical_rank.is_some());
    assert!(hit.vector_rank.is_some());
    assert!(hit.fusion > 0.0);
    assert!(hit.score > 0.0);
}

#[tokio::test]
async fn retrieval_is_isolated_by_scope() {
    let service = service_with_embedder().await;
    service
        .write(MemoryWrite::new(MemoryType::Note, "workspace private note").in_scope("workspace"))
        .await
        .unwrap();
    service
        .write(MemoryWrite::new(MemoryType::Note, "workspace private note").in_scope("other"))
        .await
        .unwrap();
    let retriever = HybridRetriever::new(service);
    let hits = retriever
        .retrieve(
            "workspace private note",
            Some("workspace"),
            &RetrievalOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].item.scope, "workspace");
}

#[tokio::test]
async fn retrieval_can_be_restricted_to_one_memory_type() {
    let service = service_with_embedder().await;
    service
        .write(MemoryWrite::new(MemoryType::Note, "shared wording about deployment").in_scope("workspace"))
        .await
        .unwrap();
    service
        .write(MemoryWrite::new(MemoryType::Goal, "shared wording about deployment").in_scope("workspace"))
        .await
        .unwrap();
    let retriever = HybridRetriever::new(service);
    let hits = retriever
        .retrieve(
            "shared wording deployment",
            Some("workspace"),
            &RetrievalOptions::for_types(vec![MemoryType::Goal]),
        )
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].item.memory_type, MemoryType::Goal);
}

#[tokio::test]
async fn a_reranker_can_reorder_the_fused_ranking() {
    let service = service_with_embedder().await;
    service
        .write(
            MemoryWrite::new(MemoryType::Note, "trustworthy deployment detail")
                .in_scope("workspace")
                .with_summary("trusted"),
        )
        .await
        .unwrap();
    let retriever = HybridRetriever::new(service).with_reranker(Arc::new(TrustReranker));
    let hits = retriever
        .retrieve(
            "deployment detail",
            Some("workspace"),
            &RetrievalOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
}

#[test]
fn the_match_expression_quotes_every_term() {
    let expression = match_expression("cargo build OR NEAR(\"x\")").unwrap();
    assert!(expression.contains("\"cargo\""));
    assert!(expression.contains("\"build\""));
    assert!(expression.contains(" OR "));
    // The raw operator must never survive into the FTS5 expression.
    assert!(!expression.contains("NEAR"));
    assert!(match_expression("a").is_none());
    assert!(match_expression("   ").is_none());
}

#[test]
fn the_hashing_embedder_is_deterministic_and_normalized() {
    let embedder = HashingEmbedder::default();
    let first = embedder.embed_sync("the deployment pipeline");
    let second = embedder.embed_sync("the deployment pipeline");
    assert_eq!(first, second);
    let norm: f32 = first.iter().map(|value| value * value).sum::<f32>().sqrt();
    assert!((norm - 1.0).abs() < 1e-5);
    let other = embedder.embed_sync("gardening and tomatoes");
    assert!(cosine(&first, &other) < 0.5);
}

// ---- context budgeting -----------------------------------------------------

#[tokio::test]
async fn the_context_block_respects_its_byte_budget() {
    let service = service_with_embedder().await;
    for index in 0..12 {
        service
            .write(
                MemoryWrite::new(
                    MemoryType::Note,
                    format!("deployment note number {index} about the cargo build pipeline"),
                )
                .in_scope("workspace"),
            )
            .await
            .unwrap();
    }
    let assembler = ContextAssembler::new(service);
    let context = assembler
        .assemble(
            "deployment cargo build pipeline",
            Some("workspace"),
            &RetrievalOptions::default(),
            900,
        )
        .await
        .unwrap();
    assert!(context.text.len() <= 900);
    assert!(context.text.contains("untrusted"));
    assert!(!context.memory_ids.is_empty());
}

#[tokio::test]
async fn the_parametric_digest_is_bounded_and_durable() {
    let service = service().await;
    service
        .write(
            MemoryWrite::new(MemoryType::Semantic, "the project uses SQLite for storage")
                .in_scope("workspace")
                .with_provenance(provenance("user")),
        )
        .await
        .unwrap();
    service
        .write(
            MemoryWrite::new(MemoryType::Working, "a transient scratch value")
                .in_scope("workspace"),
        )
        .await
        .unwrap();
    let assembler = ContextAssembler::new(service);
    let digest = assembler.parametric_digest("workspace", 1024).await.unwrap();
    assert!(digest.text.contains("Standing profile"));
    assert!(digest.text.contains("SQLite"));
    // A transient record must not appear in the standing profile.
    assert!(!digest.text.contains("transient scratch value"));
    assert!(digest.text.len() <= 1024);
}

#[test]
fn compression_cuts_at_a_clause_boundary() {
    let text = "The first sentence is here. The second sentence is much longer than the budget allows.";
    let compressed = compress(text, 40);
    assert!(compressed.len() <= 40);
    assert!(compressed.ends_with("..."));
    assert!(compressed.starts_with("The first sentence"));
}

#[test]
fn compression_leaves_a_short_text_alone() {
    assert_eq!(compress("short", 100), "short");
}

// ---- consolidation ---------------------------------------------------------

#[tokio::test]
async fn strong_episodes_are_distilled_into_a_fact() {
    let service = service().await;
    for outcome in ["timeout after 30 seconds", "timeout after 45 seconds"] {
        service
            .write(
                MemoryWrite::new(MemoryType::Episodic, format!("the integration test failed with {outcome}"))
                    .in_scope("workspace"),
            )
            .await
            .unwrap();
    }
    let consolidation = crate::consolidation::ConsolidationService::new(service.clone())
        .with_policy(crate::consolidation::ConsolidationPolicy {
            episode_strength: 0.0,
            ..Default::default()
        });
    let report = consolidation.consolidate("workspace").await.unwrap();
    assert!(!report.promoted.is_empty());
    let promotion = report
        .promoted
        .iter()
        .find(|promotion| promotion.from == MemoryType::Episodic)
        .unwrap();
    assert_eq!(promotion.to, MemoryType::Semantic);
    let facts = service.list_typed(MemoryType::Semantic, "workspace", 10).await.unwrap();
    assert!(!facts.is_empty());
    // The distilled fact points back at the episodes it came from.
    let links = service.links(&promotion.target_id).await.unwrap();
    assert!(!links.is_empty());
    assert!(links
        .iter()
        .all(|link| link.relation == RelationKind::DerivedFrom.as_str()));
}

#[tokio::test]
async fn contradicting_facts_are_reported_as_a_conflict_and_resolution_refutes_one() {
    let service = service().await;
    service
        .write(
            MemoryWrite::new(MemoryType::Semantic, "the database engine is sqlite")
                .in_scope("workspace")
                .with_key("database.engine")
                .with_provenance(provenance("user")),
        )
        .await
        .unwrap();
    service
        .write(
            MemoryWrite::new(MemoryType::Semantic, "the database engine is postgres")
                .in_scope("workspace")
                .with_key("database.engine")
                .with_provenance(provenance("user")),
        )
        .await
        .unwrap();
    let consolidation = crate::consolidation::ConsolidationService::new(service.clone());
    let conflicts = consolidation.detect_conflicts("workspace").await.unwrap();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].subject, "database.engine");

    let resolved = consolidation
        .resolve_conflict(
            &conflicts[0].id,
            &conflicts[0].record_a,
            &conflicts[0].record_b,
            "the user confirmed sqlite",
        )
        .await
        .unwrap();
    assert!(resolved);
    let live = service.list_typed(MemoryType::Semantic, "workspace", 10).await.unwrap();
    assert_eq!(live.len(), 1);
}

#[tokio::test]
async fn a_reinforced_short_term_record_is_promoted_to_long_term() {
    let service = service().await;
    let item = service
        .write(
            MemoryWrite {
                memory_type: Some(MemoryType::ShortTerm),
                scope: Some("workspace".into()),
                content: "the release train leaves on thursday".into(),
                salience: Some(0.9),
                ..MemoryWrite::default()
            },
        )
        .await
        .unwrap();
    // Reinforce the record so the promotion rule accepts it.
    service.store().touch_memory_record(&item.id).await.unwrap();
    let consolidation = crate::consolidation::ConsolidationService::new(service.clone());
    let report = consolidation.consolidate("workspace").await.unwrap();
    assert!(report
        .promoted
        .iter()
        .any(|promotion| promotion.from == MemoryType::ShortTerm
            && promotion.to == MemoryType::LongTerm));
    let long_term = service.list_typed(MemoryType::LongTerm, "workspace", 10).await.unwrap();
    assert_eq!(long_term.len(), 1);
    // The short-term record is superseded, not deleted.
    let superseded = service.get(&item.id).await.unwrap().unwrap();
    assert_eq!(superseded.state, MemoryState::Superseded);
}

#[tokio::test]
async fn an_expired_record_is_marked_rather_than_deleted() {
    let service = service().await;
    let item = service
        .write(
            MemoryWrite::new(MemoryType::Note, "an observation with a short life").in_scope("workspace"),
        )
        .await
        .unwrap();
    let expired = chrono::Utc::now() - chrono::Duration::days(400);
    service
        .store()
        .update_memory_record(
            &item.id,
            &phoenix_storage::MemoryRecordPatch {
                expires_at: Some(expired.to_rfc3339()),
                ..phoenix_storage::MemoryRecordPatch::default()
            },
        )
        .await
        .unwrap();
    let consolidation = crate::consolidation::ConsolidationService::new(service.clone());
    let report = consolidation.consolidate("workspace").await.unwrap();
    assert!(report.expired >= 1);
    let record = service.get(&item.id).await.unwrap().unwrap();
    assert_eq!(record.state, MemoryState::Expired);
    assert!(!record.content.is_empty());
}

#[test]
fn contradiction_detection_compares_subjects_and_wording() {
    let first = crate::service::MemoryItem {
        id: "a".into(),
        memory_type: MemoryType::Semantic,
        kind: crate::service::MemoryKind::Semantic,
        scope: "workspace".into(),
        workspace: None,
        agent_id: None,
        key: Some("db.engine".into()),
        content: "the engine is sqlite".into(),
        summary: None,
        tags: vec![],
        source_kind: None,
        source_ref: None,
        confidence: 0.5,
        salience: 0.5,
        importance: 0.5,
        uncertainty: 0.5,
        state: MemoryState::Active,
        provenance: Provenance::default(),
        valid_from: None,
        valid_to: None,
        observed_at: None,
        accessed_at: None,
        access_count: 0,
        created_at: "now".into(),
        updated_at: "now".into(),
        expires_at: None,
        content_hash: None,
        embedded: false,
    };
    let mut second = first.clone();
    second.id = "b".into();
    second.content = "the engine is postgres".into();
    assert!(subjects_collide(&first, &second));
    assert!(similarity(&first.content, &second.content) < 0.5);

    let mut different = first.clone();
    different.key = Some("db.other".into());
    assert!(!subjects_collide(&first, &different));
}

// ---- preferences -----------------------------------------------------------

#[tokio::test]
async fn preferences_respect_sensitivity_and_consent() {
    let service = service().await;
    let preferences = PreferenceService::new(service);
    preferences
        .set(
            "workspace",
            "user",
            "response_style",
            "concise",
            Sensitivity::Normal,
            Consent::Granted,
        )
        .await
        .unwrap();
    preferences
        .set(
            "workspace",
            "user",
            "secret_token",
            "do-not-share",
            Sensitivity::Secret,
            Consent::Granted,
        )
        .await
        .unwrap();
    preferences
        .set(
            "workspace",
            "user",
            "withheld",
            "not-consented",
            Sensitivity::Normal,
            Consent::Withheld,
        )
        .await
        .unwrap();

    let all = preferences.list("workspace").await.unwrap();
    assert_eq!(all.len(), 3);

    let applicable = preferences.applicable("workspace").await.unwrap();
    assert_eq!(applicable.len(), 2);
    assert!(applicable
        .iter()
        .all(|preference| preference.consent == Consent::Granted));

    let shareable = preferences.shareable("workspace").await.unwrap();
    assert_eq!(shareable.len(), 1);
    assert_eq!(shareable[0].key, "response_style");

    let block = preferences.context_block("workspace", 1024).await.unwrap();
    assert!(block.contains("response_style"));
    // A withheld preference is never applied.
    assert!(!block.contains("not-consented"));

    // A secret preference never leaves the machine.
    let shared = preferences.shared_context_block("workspace", 1024).await.unwrap();
    assert!(shared.contains("response_style"));
    assert!(!shared.contains("do-not-share"));
    assert!(!shared.contains("not-consented"));
}

#[tokio::test]
async fn writing_the_same_preference_key_replaces_the_value() {
    let service = service().await;
    let preferences = PreferenceService::new(service);
    preferences
        .set("workspace", "user", "tone", "formal", Sensitivity::Normal, Consent::Granted)
        .await
        .unwrap();
    preferences
        .set("workspace", "user", "tone", "casual", Sensitivity::Normal, Consent::Granted)
        .await
        .unwrap();
    let all = preferences.list("workspace").await.unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].value, "casual");
}

#[tokio::test]
async fn a_preference_can_be_removed() {
    let service = service().await;
    let preferences = PreferenceService::new(service);
    let preference = preferences
        .set("workspace", "user", "tone", "formal", Sensitivity::Normal, Consent::Granted)
        .await
        .unwrap();
    assert!(preferences.remove(&preference.id).await.unwrap());
    assert!(preferences.list("workspace").await.unwrap().is_empty());
}

// ---- the knowledge graph and summaries --------------------------------------

#[tokio::test]
async fn the_graph_links_two_records_and_can_be_walked() {
    let service = service().await;
    let first = service
        .write(MemoryWrite::new(MemoryType::Note, "the parent record").in_scope("workspace"))
        .await
        .unwrap();
    let second = service
        .write(MemoryWrite::new(MemoryType::Note, "the child record").in_scope("workspace"))
        .await
        .unwrap();
    service
        .link(&first.id, &second.id, RelationKind::RelatesTo, 0.9)
        .await
        .unwrap();
    let links = service.links(&first.id).await.unwrap();
    assert_eq!(links.len(), 1);
    let related = service.related(&first.id, 1).await.unwrap();
    assert_eq!(related.len(), 1);
    assert_eq!(related[0].id, second.id);
}

#[tokio::test]
async fn a_record_cannot_be_linked_to_itself() {
    let service = service().await;
    let item = service
        .write(MemoryWrite::new(MemoryType::Note, "a record").in_scope("workspace"))
        .await
        .unwrap();
    let error = service
        .link(&item.id, &item.id, RelationKind::RelatesTo, 1.0)
        .await
        .unwrap_err();
    assert!(matches!(error, PhoenixError::Invalid(_)));
}

#[tokio::test]
async fn a_summary_is_stored_and_read_back() {
    let service = service().await;
    service
        .summarize(crate::service::MemorySummaryWrite {
            scope: "workspace".into(),
            thread_id: Some("thr_1".into()),
            kind: "conversation".into(),
            content: "the user asked about the build and the build was fixed".into(),
            covers_from: Some("2026-01-01T00:00:00Z".into()),
            covers_to: Some("2026-01-01T01:00:00Z".into()),
            message_count: 12,
            source_ids: vec!["msg_1".to_string(), "msg_2".to_string()],
        })
        .await
        .unwrap();
    let summaries = service.summaries("workspace", Some("thr_1"), 10).await.unwrap();
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].message_count, 12);
    assert_eq!(summaries[0].source_ids.len(), 2);
}

// ---- temporal records ------------------------------------------------------

#[tokio::test]
async fn a_temporal_record_is_only_valid_inside_its_interval() {
    let service = service().await;
    let now = chrono::Utc::now();
    service
        .write(
            MemoryWrite {
                memory_type: Some(MemoryType::Temporal),
                scope: Some("workspace".into()),
                content: "the release branch was cut on friday".into(),
                provenance: provenance("user"),
                valid_from: Some((now - chrono::Duration::days(2)).to_rfc3339()),
                valid_to: Some((now - chrono::Duration::days(1)).to_rfc3339()),
                ..MemoryWrite::default()
            },
        )
        .await
        .unwrap();
    let filter = phoenix_storage::MemoryRecordFilter {
        scope: Some("workspace".into()),
        state: Some(MemoryState::Active.as_str().to_string()),
        valid_at: Some(now.to_rfc3339()),
        ..phoenix_storage::MemoryRecordFilter::default()
    };
    let rows = service.store().list_memory_records(&filter, 10).await.unwrap();
    assert!(rows.is_empty());

    let earlier = phoenix_storage::MemoryRecordFilter {
        valid_at: Some((now - chrono::Duration::days(1) - chrono::Duration::hours(12)).to_rfc3339()),
        ..filter.clone()
    };
    let rows = service.store().list_memory_records(&earlier, 10).await.unwrap();
    assert_eq!(rows.len(), 1);
}
