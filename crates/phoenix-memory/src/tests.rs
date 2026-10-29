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
use crate::policy::{
    Consent, MemoryState, Provenance, ProvenanceSource, RelationKind, Sensitivity,
};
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

#[test]
fn every_memory_type_name_is_accepted_by_config_validation() {
    let mut config = phoenix_config::Config::default();
    config.memory.type_retention_days = MemoryType::ALL
        .iter()
        .map(|memory_type| (memory_type.as_str().to_string(), 90))
        .collect();
    config.memory.type_capture_enabled = MemoryType::ALL
        .iter()
        .map(|memory_type| (memory_type.as_str().to_string(), true))
        .collect();
    config.memory.type_retrieval_enabled = MemoryType::ALL
        .iter()
        .map(|memory_type| (memory_type.as_str().to_string(), true))
        .collect();

    let policy_errors: Vec<_> = config
        .validate()
        .into_iter()
        .filter(|error| error.path.starts_with("memory.type_retention_days."))
        .collect();
    assert!(policy_errors.is_empty(), "{policy_errors:?}");
}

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
async fn typed_memory_writes_redact_credentials_before_hashing_and_persistence() {
    let s = service().await;
    let raw = "api_key=abcd1234efgh5678";
    let item = s
        .write(
            MemoryWrite::new(
                MemoryType::Note,
                format!("Keep this deployment note; {raw}"),
            )
            .with_summary(format!("Credential example: {raw}")),
        )
        .await
        .unwrap();

    assert!(!item.content.contains(raw));
    assert!(!item.summary.as_deref().unwrap_or_default().contains(raw));
    assert!(item.content.contains("[REDACTED]"));
    let persisted = s.list_typed(MemoryType::Note, "workspace", 10).await.unwrap();
    assert_eq!(persisted.len(), 1);
    assert!(!persisted[0].content.contains(raw));
    assert!(!persisted[0].summary.as_deref().unwrap_or_default().contains(raw));
}

#[tokio::test]
async fn typed_memory_write_rejects_credentials_in_scope_and_key_fields() {
    let s = service().await;
    let scope_error = s
        .write(MemoryWrite::new(MemoryType::Note, "safe content").in_scope("sk-abcdefghijklmnopqrstuvwxyz123456"))
        .await
        .unwrap_err();
    assert!(matches!(scope_error, PhoenixError::Invalid(_)));

    let key_error = s
        .write(MemoryWrite::new(MemoryType::Note, "safe content").with_key("password=secret-value-123"))
        .await
        .unwrap_err();
    assert!(matches!(key_error, PhoenixError::Invalid(_)));
    assert!(s.list_typed(MemoryType::Note, "workspace", 10).await.unwrap().is_empty());
}

#[tokio::test]
async fn staged_memory_proposals_redact_credentials_before_persistence() {
    let service = service().await;
    let raw = "api_key=abcd1234efgh5678";
    let proposal = service
        .stage_proposal(
            "semantic".into(),
            "workspace".into(),
            format!("Keep this note; {raw}"),
            Some(format!("Summary with {raw}")),
            vec![format!("tag-{raw}")],
            0.8,
            0.5,
            format!("Review context included {raw}"),
        )
        .await
        .unwrap();

    assert!(!proposal.content.contains(raw));
    assert!(!proposal.summary.as_deref().unwrap_or_default().contains(raw));
    assert!(proposal.tags.iter().all(|tag| !tag.contains(raw)));
    assert!(!proposal.reason.contains(raw));
    let stored = service.pending_proposals().await.unwrap();
    assert_eq!(stored.len(), 1);
    assert!(!stored[0].content.contains(raw));
    assert!(!stored[0].reason.contains(raw));
}

#[tokio::test]
async fn configured_provider_secrets_are_redacted_from_memory() {
    let store = service().await;
    let secret = "phoenix-configured-secret-9f86d081";
    let service = store.with_redactor(Arc::new(
        phoenix_security::Redactor::new().with_secrets(&[secret]),
    ));
    let item = service
        .write(MemoryWrite::new(
            MemoryType::Note,
            format!("deployment credential: {secret}"),
        ))
        .await
        .unwrap();

    assert!(!item.content.contains(secret));
    assert!(item.content.contains("[REDACTED]"));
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

#[tokio::test]
async fn per_type_retention_overrides_the_global_lifetime() {
    let service = service()
        .await
        .with_retention_days(30)
        .with_type_retention_days(std::collections::BTreeMap::from([("note".into(), 5)]));
    let id = service
        .add(
            "note",
            "workspace",
            "this note has a type-specific lifetime",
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
    assert!(remaining.num_days() >= 4);
    assert!(remaining.num_days() <= 5);
}

#[tokio::test]
async fn zero_type_retention_disables_automatic_expiry_for_that_type() {
    let service = service()
        .await
        .with_retention_days(30)
        .with_type_retention_days(std::collections::BTreeMap::from([("note".into(), 0)]));
    let id = service
        .add(
            "note",
            "workspace",
            "this note remains until explicitly revoked",
            None::<String>,
            &[],
            0.5,
            0.5,
        )
        .await
        .unwrap();
    let item = service.get(&id).await.unwrap().unwrap();
    assert!(item.expires_at.is_none());
}

#[tokio::test]
async fn retention_policy_updates_reach_existing_service_clones() {
    let service = service().await;
    let existing_view = service.clone();
    service.update_retention_policy(
        0,
        std::collections::BTreeMap::from([("semantic".into(), 2)]),
    )
    .unwrap();

    let id = existing_view
        .add(
            "semantic",
            "workspace",
            "uses the refreshed retention policy",
            None::<String>,
            &[],
            0.5,
            0.5,
        )
        .await
        .unwrap();
    let item = existing_view.get(&id).await.unwrap().unwrap();
    let remaining = chrono::DateTime::parse_from_rfc3339(item.expires_at.as_deref().unwrap())
        .unwrap()
        .with_timezone(&chrono::Utc)
        - chrono::Utc::now();
    assert!(remaining.num_days() >= 1);
    assert!(remaining.num_days() <= 2);
}

#[tokio::test]
async fn invalid_retention_update_is_rejected_without_replacing_the_policy() {
    let service = service().await.with_retention_days(30);
    let existing_view = service.clone();
    let error = service
        .update_retention_policy(
            10,
            std::collections::BTreeMap::from([("not_a_memory_type".into(), 3)]),
        )
        .unwrap_err();
    assert!(matches!(error, PhoenixError::Invalid(_)));

    let id = existing_view
        .add(
            "semantic",
            "workspace",
            "the existing policy remains intact",
            None::<String>,
            &[],
            0.5,
            0.5,
        )
        .await
        .unwrap();
    let item = existing_view.get(&id).await.unwrap().unwrap();
    let remaining = chrono::DateTime::parse_from_rfc3339(item.expires_at.as_deref().unwrap())
        .unwrap()
        .with_timezone(&chrono::Utc)
        - chrono::Utc::now();
    assert!(remaining.num_days() >= 29);
    assert!(remaining.num_days() <= 30);
}

#[tokio::test]
async fn disabled_memory_capture_rejects_new_records() {
    let service = service()
        .await
        .with_type_access_policies(
            std::collections::BTreeMap::from([("episodic".into(), false)]),
            std::collections::BTreeMap::new(),
        );
    let error = service
        .write(MemoryWrite::new(MemoryType::Episodic, "capture disabled"))
        .await
        .unwrap_err();
    assert!(matches!(error, PhoenixError::Unavailable(_)));
    assert!(service.list("workspace", 10).await.unwrap().is_empty());
}

#[tokio::test]
async fn general_memory_listing_keeps_only_live_non_superseded_records() {
    let service = service().await;
    let expired = service
        .write(MemoryWrite {
            expires_at: Some((chrono::Utc::now() - chrono::Duration::days(1)).to_rfc3339()),
            ..MemoryWrite::new(MemoryType::Note, "expired record")
        })
        .await
        .unwrap();
    let superseded = service
        .write(MemoryWrite::new(MemoryType::Note, "superseded record"))
        .await
        .unwrap();
    service
        .invalidate(&superseded.id, MemoryState::Superseded)
        .await
        .unwrap();
    let live = service
        .write(MemoryWrite::new(MemoryType::Note, "live record"))
        .await
        .unwrap();

    let listed = service.list_all("workspace", 20).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, live.id);
    assert_ne!(listed[0].id, expired.id);
    assert_ne!(listed[0].id, superseded.id);
}

#[tokio::test]
async fn configured_memory_policy_applies_the_same_settings_together() {
    let config = phoenix_config::MemoryConfig {
        retention_days: 21,
        type_retention_days: std::collections::BTreeMap::from([("semantic".into(), 0)]),
        type_capture_enabled: std::collections::BTreeMap::from([("episodic".into(), false)]),
        type_retrieval_enabled: std::collections::BTreeMap::from([("sensory".into(), false)]),
        decay_enabled: false,
        ..phoenix_config::MemoryConfig::default()
    };
    let service = service().await.with_configured_policy(&config);

    assert!(!service.capture_enabled(MemoryType::Episodic));
    assert!(!service.retrieval_enabled(MemoryType::Sensory));
    assert!(!service.decay_enabled());
    let semantic = service
        .write(
            MemoryWrite::new(MemoryType::Semantic, "a type-specific non-expiring fact")
                .with_provenance(Provenance::single(ProvenanceSource::new("test"))),
        )
        .await
        .unwrap();
    assert!(semantic.expires_at.is_none());
    let note = service
        .write(MemoryWrite::new(MemoryType::Note, "a globally retained note"))
        .await
        .unwrap();
    assert!(note.expires_at.is_some());
}

#[tokio::test]
async fn disabled_memory_retrieval_filters_search_and_hybrid_recall() {
    let service = service().await;
    let stored = service
        .write(MemoryWrite::new(
            MemoryType::Semantic,
            "semantic policy blocks this recall",
        ))
        .await
        .unwrap();
    service
        .update_type_access_policies(
            std::collections::BTreeMap::new(),
            std::collections::BTreeMap::from([("semantic".into(), false)]),
        )
        .unwrap();
    let invalid_update = service.update_type_access_policies(
        std::collections::BTreeMap::from([("episodic".into(), false)]),
        std::collections::BTreeMap::from([("unknown_type".into(), false)]),
    );
    assert!(matches!(invalid_update, Err(PhoenixError::Invalid(_))));

    assert!(service
        .search("semantic policy", Some("workspace"), 10)
        .await
        .unwrap()
        .is_empty());
    assert!(service.list("workspace", 10).await.unwrap().is_empty());
    assert!(service.list_all("workspace", 10).await.unwrap().is_empty());
    assert!(service
        .list_typed(MemoryType::Semantic, "workspace", 10)
        .await
        .unwrap()
        .is_empty());
    assert_eq!(service.tree(Some("workspace"), 3, 10).await.unwrap().count, 0);
    assert!(service.get(&stored.id).await.unwrap().is_some());
    assert!(ContextAssembler::new(service.clone())
        .parametric_digest("workspace", 1024)
        .await
        .unwrap()
        .text
        .is_empty());
    let hits = HybridRetriever::new(service)
        .retrieve(
            "semantic policy",
            Some("workspace"),
            &RetrievalOptions::default(),
        )
        .await
        .unwrap();
    assert!(hits.is_empty());
}

#[tokio::test]
async fn disabled_memory_retrieval_hides_counts_and_graph_edges() {
    let service = service().await;
    let hidden = service
        .write(
            MemoryWrite::new(MemoryType::Semantic, "a hidden semantic fact")
                .with_provenance(Provenance::single(ProvenanceSource::new("test"))),
        )
        .await
        .unwrap();
    let visible = service
        .write(MemoryWrite::new(MemoryType::Note, "a visible note"))
        .await
        .unwrap();
    service
        .link(&hidden.id, &visible.id, RelationKind::Supports, 0.9)
        .await
        .unwrap();
    service
        .link(&visible.id, &hidden.id, RelationKind::DerivedFrom, 0.9)
        .await
        .unwrap();
    service
        .update_type_access_policies(
            std::collections::BTreeMap::new(),
            std::collections::BTreeMap::from([("semantic".into(), false)]),
        )
        .unwrap();

    assert!(service
        .overview("workspace")
        .await
        .unwrap()
        .iter()
        .all(|(memory_type, _)| *memory_type != MemoryType::Semantic));
    assert!(service.links(&hidden.id).await.unwrap().is_empty());
    assert!(service.links(&visible.id).await.unwrap().is_empty());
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
            MemoryWrite::new(
                MemoryType::Episodic,
                "the build failed on the release runner",
            )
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
            MemoryWrite::new(MemoryType::Working, "checkpoint one")
                .in_scope("workspace")
                .with_key("checkpoint"),
        )
        .await
        .unwrap();
    let second = service
        .write(
            MemoryWrite::new(MemoryType::Working, "checkpoint two")
                .in_scope("workspace")
                .with_key("checkpoint"),
        )
        .await
        .unwrap();
    assert_eq!(first.id, second.id);
    let live = service
        .list_typed(MemoryType::Working, "workspace", 10)
        .await
        .unwrap();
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
        .write(
            MemoryWrite::new(MemoryType::Episodic, "we saw a build failure").in_scope("workspace"),
        )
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
    assert!(service
        .invalidate(&item.id, MemoryState::Deleted)
        .await
        .unwrap());
    let hits = service
        .search("temporary observation", Some("workspace"), 10)
        .await
        .unwrap();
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
        .write(
            MemoryWrite::new(MemoryType::Note, "shared wording about deployment")
                .in_scope("workspace"),
        )
        .await
        .unwrap();
    service
        .write(
            MemoryWrite::new(MemoryType::Goal, "shared wording about deployment")
                .in_scope("workspace"),
        )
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
    let digest = assembler
        .parametric_digest("workspace", 1024)
        .await
        .unwrap();
    assert!(digest.text.contains("Standing profile"));
    assert!(digest.text.contains("SQLite"));
    // A transient record must not appear in the standing profile.
    assert!(!digest.text.contains("transient scratch value"));
    assert!(digest.text.len() <= 1024);
}

#[test]
fn compression_cuts_at_a_clause_boundary() {
    let text =
        "The first sentence is here. The second sentence is much longer than the budget allows.";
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
                MemoryWrite::new(
                    MemoryType::Episodic,
                    format!("the integration test failed with {outcome}"),
                )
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
    let facts = service
        .list_typed(MemoryType::Semantic, "workspace", 10)
        .await
        .unwrap();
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
    let live = service
        .list_typed(MemoryType::Semantic, "workspace", 10)
        .await
        .unwrap();
    assert_eq!(live.len(), 1);
}

#[tokio::test]
async fn a_reinforced_short_term_record_is_promoted_to_long_term() {
    let service = service().await;
    let item = service
        .write(MemoryWrite {
            memory_type: Some(MemoryType::ShortTerm),
            scope: Some("workspace".into()),
            content: "the release train leaves on thursday".into(),
            salience: Some(0.9),
            ..MemoryWrite::default()
        })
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
    let long_term = service
        .list_typed(MemoryType::LongTerm, "workspace", 10)
        .await
        .unwrap();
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
            MemoryWrite::new(MemoryType::Note, "an observation with a short life")
                .in_scope("workspace"),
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

/// A record with neutral defaults, for the tests that need one in their hand.
fn item(content: &str) -> crate::service::MemoryItem {
    crate::service::MemoryItem {
        id: "a".into(),
        memory_type: MemoryType::Semantic,
        kind: crate::service::MemoryKind::Semantic,
        scope: "workspace".into(),
        workspace: None,
        agent_id: None,
        key: Some("db.engine".into()),
        content: content.into(),
        summary: None,
        tags: vec![],
        source_kind: None,
        source_ref: None,
        confidence: 0.5,
        salience: 0.5,
        importance: 0.5,
        uncertainty: 0.5,
        affect: crate::policy::Affect::neutral(),
        state: MemoryState::Active,
        provenance: Provenance::default(),
        valid_from: None,
        valid_to: None,
        observed_at: None,
        accessed_at: None,
        access_count: 0,
        success_count: 0,
        failure_count: 0,
        last_reinforced_at: None,
        created_at: "now".into(),
        updated_at: "now".into(),
        expires_at: None,
        content_hash: None,
        embedded: false,
    }
}

#[test]
fn contradiction_detection_compares_subjects_and_wording() {
    let first = item("the engine is sqlite");
    let mut second = first.clone();
    second.id = "b".into();
    second.content = "the engine is postgres".into();
    assert!(subjects_collide(&first, &second));
    assert!(similarity(&first.content, &second.content) < 0.5);

    let mut different = first.clone();
    different.key = Some("db.other".into());
    assert!(!subjects_collide(&first, &different));
}

// ---- the second wave: affect, decay, procedures, summaries, benchmarks, backups ---

#[test]
fn the_decay_plugin_uses_one_shared_assessment_for_all_scores() {
    let mut memory = item("a recent event");
    memory.memory_type = MemoryType::Episodic;
    memory.created_at = (chrono::Utc::now() - chrono::Duration::days(30)).to_rfc3339();
    let assessment = crate::MemoryDecayService.assess(&memory);

    assert_eq!(assessment.daily_rate, crate::daily_decay_rate(memory.memory_type));
    assert_eq!(assessment.salience, memory.salience.clamp(0.0, 1.0) * assessment.factor);
    assert_eq!(
        assessment.importance,
        memory.importance.clamp(0.0, 1.0) * assessment.factor
    );
    assert!(assessment.factor < 1.0);
}

#[tokio::test]
async fn a_record_carries_its_affect() {
    let service = service().await;
    let item = service
        .write(MemoryWrite {
            memory_type: Some(MemoryType::Episodic),
            scope: Some("workspace".into()),
            content: "the release pipeline failed again".into(),
            affect: crate::policy::Affect::negative(),
            ..MemoryWrite::default()
        })
        .await
        .unwrap();
    assert_eq!(item.affect.valence, -0.7);
    assert_eq!(item.affect.arousal, 0.7);
    let read = service.get(&item.id).await.unwrap().unwrap();
    assert_eq!(read.affect.valence, -0.7);
}

#[tokio::test]
async fn an_out_of_range_affect_is_clamped() {
    let service = service().await;
    let item = service
        .write(MemoryWrite {
            memory_type: Some(MemoryType::Note),
            scope: Some("workspace".into()),
            content: "an out of range tone".into(),
            affect: crate::policy::Affect {
                valence: 5.0,
                arousal: -2.0,
            },
            ..MemoryWrite::default()
        })
        .await
        .unwrap();
    assert_eq!(item.affect.valence, 1.0);
    assert_eq!(item.affect.arousal, 0.0);
}

#[tokio::test]
async fn reinforcement_raises_importance_and_resets_the_decay_clock() {
    let service = service().await;
    let item = service
        .write(MemoryWrite::new(MemoryType::Note, "a memory worth keeping").in_scope("workspace"))
        .await
        .unwrap();
    let before = item.importance;
    assert!(service.reinforce(&item.id).await.unwrap());
    let after = service.get(&item.id).await.unwrap().unwrap();
    assert!(after.importance > before);
    assert_eq!(after.access_count, 1);
    assert!(after.last_reinforced_at.is_some());
}

#[tokio::test]
async fn a_procedure_outcome_moves_its_confidence() {
    let service = service().await;
    let item = service
        .write(
            MemoryWrite::new(
                MemoryType::Procedural,
                "run the migration before the deploy",
            )
            .in_scope("workspace")
            .with_provenance(provenance("user")),
        )
        .await
        .unwrap();
    assert!(service
        .record_procedure_outcome(&item.id, true)
        .await
        .unwrap());
    let after_success = service.get(&item.id).await.unwrap().unwrap();
    assert_eq!(after_success.success_count, 1);
    assert_eq!(after_success.failure_count, 0);
    assert!(after_success.confidence > item.confidence);

    assert!(service
        .record_procedure_outcome(&item.id, false)
        .await
        .unwrap());
    let after_failure = service.get(&item.id).await.unwrap().unwrap();
    assert_eq!(after_failure.success_count, 1);
    assert_eq!(after_failure.failure_count, 1);
    assert!(after_failure.confidence < after_success.confidence);
}

#[tokio::test]
async fn a_record_fades_when_it_is_not_used_and_stays_sharp_when_it_is() {
    let service = service().await;
    let item = service
        .write(MemoryWrite::new(MemoryType::ShortTerm, "a fading note").in_scope("workspace"))
        .await
        .unwrap();

    // A record that was just written keeps essentially all of its salience. The
    // fraction of a second since it was written is not zero, so the comparison is
    // approximate rather than exact.
    let fresh = crate::decay::decayed_salience(&item);
    assert!(
        (fresh - item.salience).abs() < 0.001,
        "{fresh} should be about {}",
        item.salience
    );

    // A record nobody has touched for a week keeps much less of it.
    let mut old = item.clone();
    old.created_at = (chrono::Utc::now() - chrono::Duration::days(30)).to_rfc3339();
    old.accessed_at = None;
    old.last_reinforced_at = None;
    let decayed = crate::decay::decayed_salience(&old);
    assert!(
        decayed < old.salience,
        "{decayed} should be below {}",
        old.salience
    );

    // A reinforced record keeps its salience.
    let mut reinforced = old.clone();
    reinforced.last_reinforced_at = Some(chrono::Utc::now().to_rfc3339());
    assert_eq!(
        crate::decay::decayed_salience(&reinforced),
        reinforced.salience
    );
}

#[tokio::test]
async fn a_strongly_felt_memory_fades_more_slowly_than_a_flat_one() {
    let mut flat = item("a flat note");
    flat.memory_type = MemoryType::ShortTerm;
    flat.created_at = (chrono::Utc::now() - chrono::Duration::days(30)).to_rfc3339();
    flat.accessed_at = None;
    flat.last_reinforced_at = None;

    let mut felt = flat.clone();
    felt.affect = crate::policy::Affect::negative();

    assert!(crate::decay::decayed_salience(&felt) > crate::decay::decayed_salience(&flat));
}

#[tokio::test]
async fn the_standing_profile_never_fades() {
    let mut profile = item("the project uses SQLite");
    profile.memory_type = MemoryType::Parametric;
    profile.created_at = (chrono::Utc::now() - chrono::Duration::days(365)).to_rfc3339();
    profile.accessed_at = None;
    profile.last_reinforced_at = None;
    assert_eq!(crate::decay::daily_decay_rate(MemoryType::Parametric), 0.0);
    assert_eq!(crate::decay::decayed_salience(&profile), profile.salience);
}

#[tokio::test]
async fn a_tier_record_writes_its_structured_projection() {
    let service = service().await;
    let item = service
        .write(
            MemoryWrite::new(
                MemoryType::Episodic,
                "the integration test failed on the runner",
            )
            .in_scope("workspace")
            .with_key("runner.failure"),
        )
        .await
        .unwrap();
    let episodes = service
        .store()
        .list_episodic("workspace", 10)
        .await
        .unwrap();
    assert_eq!(episodes.len(), 1);
    assert_eq!(episodes[0].id, item.id);
    assert!(episodes[0].content.contains("integration test failed"));
}

#[tokio::test]
async fn a_procedural_record_writes_its_projection_with_the_steps() {
    let service = service().await;
    service
        .write(
            MemoryWrite::new(
                MemoryType::Procedural,
                "run the migration\nwait for the backfill\ndeploy the api",
            )
            .in_scope("workspace")
            .with_key("release:runbook")
            .with_summary("the release runbook")
            .with_provenance(provenance("user")),
        )
        .await
        .unwrap();
    let procedures = service.store().list_procedural("workspace").await.unwrap();
    assert_eq!(procedures.len(), 1);
    assert_eq!(procedures[0].skill_id, "release:runbook");
    assert_eq!(procedures[0].title, "the release runbook");
    let steps: Vec<String> = serde_json::from_str(&procedures[0].steps).unwrap();
    assert_eq!(steps.len(), 3);
}

#[tokio::test]
async fn a_temporal_edge_only_holds_inside_its_interval() {
    let service = service().await;
    let first = service
        .write(MemoryWrite::new(MemoryType::Note, "the old belief").in_scope("workspace"))
        .await
        .unwrap();
    let second = service
        .write(MemoryWrite::new(MemoryType::Note, "the new belief").in_scope("workspace"))
        .await
        .unwrap();
    let now = chrono::Utc::now();
    service
        .link_with_validity(
            &second.id,
            &first.id,
            crate::policy::RelationKind::Supersedes,
            1.0,
            Some(&(now - chrono::Duration::days(1)).to_rfc3339()),
            Some(&(now + chrono::Duration::days(1)).to_rfc3339()),
        )
        .await
        .unwrap();

    // The edge holds now.
    let holding = service
        .links_at(&second.id, &now.to_rfc3339())
        .await
        .unwrap();
    assert_eq!(holding.len(), 1);

    // It did not hold a week ago.
    let earlier = (now - chrono::Duration::days(7)).to_rfc3339();
    assert!(service
        .links_at(&second.id, &earlier)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn a_conversation_is_compressed_into_a_summary_memory() {
    let service = service().await;
    let turns = vec![
        crate::summarize::Turn::user("the release pipeline is failing on the windows runner"),
        crate::summarize::Turn::assistant(
            "the windows runner is missing the visual studio build tools",
        ),
        crate::summarize::Turn::user("please fix the release pipeline so the windows runner works"),
        crate::summarize::Turn::assistant(
            "I installed the build tools and the pipeline passes now",
        ),
    ];
    let summaries = crate::summarize::SummaryService::new(service.clone());
    let summary = summaries
        .summarize("workspace", Some("thr_1"), &turns)
        .await
        .unwrap();
    assert_eq!(summary.message_count, 4);
    assert!(!summary.content.is_empty());
    // The summary is also a retrievable memory record.
    let records = service
        .list_typed(MemoryType::Summary, "workspace", 10)
        .await
        .unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].content, summary.content);
}

#[tokio::test]
async fn the_extractive_summary_keeps_the_intent() {
    let turns = vec![
        crate::summarize::Turn::user("please migrate the database to postgres before friday"),
        crate::summarize::Turn::assistant("the sqlite migration script is in the repository"),
    ];
    let summary = crate::summarize::extractive_summary(&turns, 4, 2_000);
    assert!(summary.contains("migrate") || summary.contains("postgres"));
    assert!(summary.len() < 2_000);
}

#[tokio::test]
async fn the_retrieval_benchmark_measures_quality_latency_and_storage() {
    let service = service_with_embedder().await;
    let options = crate::benchmark::BenchmarkOptions {
        records: 60,
        topics: 6,
        queries: 12,
        // Ten records per topic, so a depth of ten can reach all of them.
        top_k: 10,
        scope: "benchmark".into(),
        cleanup: true,
    };
    let report = crate::benchmark::run_benchmark(&service, &options)
        .await
        .unwrap();
    assert_eq!(report.records, 60);
    assert_eq!(report.queries, 12);
    // The queries ask for a topic by its marker, and every record of that topic
    // carries it, so the retrieval should find all of them.
    assert!(
        report.recall_at_k > 0.9,
        "the recall was {}",
        report.recall_at_k
    );
    assert!(
        report.recall_at_k <= 1.0,
        "the recall was {}",
        report.recall_at_k
    );
    assert!(report.precision_at_1 > 0.9);
    assert!(report.mrr > 0.9);
    assert!(report.ndcg_at_k > 0.9);
    assert!(report.latency_p50_ms >= 0.0);
    assert!(report.corpus_bytes > 0);
    assert!(report.bytes_per_record > 0.0);
    // Every record carried a vector, because the service had an embedder.
    assert_eq!(report.embedded, 60);
    assert_eq!(report.empty_recalls, 0);
    // The corpus is cleaned up afterwards.
    let left = service
        .list_typed(MemoryType::Note, "benchmark", 10)
        .await
        .unwrap();
    assert!(left.is_empty());
}

#[tokio::test]
async fn a_backup_round_trips_through_a_checksum() {
    let service = service().await;
    service
        .write(
            MemoryWrite::new(
                MemoryType::Semantic,
                "the project stores its state in SQLite",
            )
            .in_scope("workspace")
            .with_provenance(provenance("user")),
        )
        .await
        .unwrap();
    crate::preferences::PreferenceService::new(service.clone())
        .set(
            "workspace",
            "user",
            "response_style",
            "concise",
            crate::policy::Sensitivity::Normal,
            crate::policy::Consent::Granted,
        )
        .await
        .unwrap();

    let document = crate::backup::export(&service, "workspace").await.unwrap();
    assert_eq!(document.records.len(), 1);
    assert_eq!(document.preferences.len(), 1);
    assert!(document.verify());

    // A backup that was edited is refused.
    let mut tampered = document.clone();
    tampered.records[0].content = "something else entirely".into();
    assert!(!tampered.verify());
    assert!(crate::backup::parse_backup(&serde_json::to_string(&tampered).unwrap()).is_err());

    // And a good one restores into a fresh store.
    let restored = service_with_embedder().await;
    let report = crate::backup::import(&restored, &document).await.unwrap();
    assert_eq!(report.records, 1);
    assert_eq!(report.preferences, 1);
    let items = restored
        .list_typed(MemoryType::Semantic, "workspace", 10)
        .await
        .unwrap();
    assert_eq!(items.len(), 1);
    assert!(items[0].content.contains("SQLite"));
}

#[tokio::test]
async fn the_retrieval_of_a_used_record_reinforces_it() {
    let service = service_with_embedder().await;
    let item = service
        .write(
            MemoryWrite::new(MemoryType::Note, "the release notes live in the changelog")
                .in_scope("workspace"),
        )
        .await
        .unwrap();
    let retriever = HybridRetriever::new(service.clone());
    let hits = retriever
        .retrieve(
            "release notes changelog",
            Some("workspace"),
            &RetrievalOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    let after = service.get(&item.id).await.unwrap().unwrap();
    assert_eq!(after.access_count, 1);
    assert!(after.last_reinforced_at.is_some());
}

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
    let shared = preferences
        .shared_context_block("workspace", 1024)
        .await
        .unwrap();
    assert!(shared.contains("response_style"));
    assert!(!shared.contains("do-not-share"));
    assert!(!shared.contains("not-consented"));
}

#[tokio::test]
async fn writing_the_same_preference_key_replaces_the_value() {
    let service = service().await;
    let preferences = PreferenceService::new(service);
    preferences
        .set(
            "workspace",
            "user",
            "tone",
            "formal",
            Sensitivity::Normal,
            Consent::Granted,
        )
        .await
        .unwrap();
    preferences
        .set(
            "workspace",
            "user",
            "tone",
            "casual",
            Sensitivity::Normal,
            Consent::Granted,
        )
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
        .set(
            "workspace",
            "user",
            "tone",
            "formal",
            Sensitivity::Normal,
            Consent::Granted,
        )
        .await
        .unwrap();
    assert!(preferences.remove(&preference.id).await.unwrap());
    assert!(preferences.list("workspace").await.unwrap().is_empty());
}

// ---- the health report, the consolidation proposals and the dreaming pass -------

#[tokio::test]
async fn the_health_report_counts_the_store_and_names_the_problems() {
    let service = service_with_embedder().await;
    service
        .write(MemoryWrite::new(MemoryType::Note, "a captured observation").in_scope("workspace"))
        .await
        .unwrap();
    let report = crate::health::report(&service, "workspace").await.unwrap();
    assert_eq!(report.scope, "workspace");
    assert_eq!(report.live, 1);
    assert_eq!(report.embedded, 1);
    assert!(report
        .by_type
        .iter()
        .any(|entry| entry.memory_type == "note"));
    // The capture profile says where the record came from.
    assert!(report
        .capture
        .iter()
        .any(|entry| entry.source_kind == "agent"));
    // A whole store has no problems.
    assert!(report.healthy, "{:?}", report.issues);
    assert!(report.issues.is_empty());
}

#[tokio::test]
async fn the_health_report_notices_a_record_that_the_index_lost() {
    let service = service().await;
    let item = service
        .write(MemoryWrite::new(MemoryType::Note, "an indexable observation").in_scope("workspace"))
        .await
        .unwrap();
    // Simulate index drift: the record survives but its index entry does not.
    service.store().delete_memory_fts(&item.id).await.unwrap();
    let report = crate::health::report(&service, "workspace").await.unwrap();
    assert_eq!(report.missing_from_index, 1);
    assert!(!report.healthy);
    assert!(report
        .issues
        .iter()
        .any(|issue| issue.contains("full-text index")));
}

#[tokio::test]
async fn a_consolidation_plan_changes_nothing_until_it_is_applied() {
    let service = service().await;
    for outcome in ["timeout after 30 seconds", "timeout after 45 seconds"] {
        service
            .write(
                MemoryWrite::new(
                    MemoryType::Episodic,
                    format!("the integration test failed with {outcome}"),
                )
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

    // The plan sees the two episodes and the fact they would become.
    let proposal = consolidation.plan("workspace").await.unwrap();
    assert_eq!(proposal.status, "pending");
    assert_eq!(proposal.plan.facts.len(), 1);
    assert_eq!(proposal.plan.facts[0].episodes.len(), 2);

    // But nothing was written: no fact exists yet.
    let facts = service
        .list_typed(MemoryType::Semantic, "workspace", 10)
        .await
        .unwrap();
    assert!(facts.is_empty());

    // Applying writes the fact and links it to its evidence.
    let report = consolidation
        .apply(&proposal.id, Some("agreed"))
        .await
        .unwrap();
    assert_eq!(report.promoted, 1);
    assert_eq!(report.linked, 2);
    let facts = service
        .list_typed(MemoryType::Semantic, "workspace", 10)
        .await
        .unwrap();
    assert_eq!(facts.len(), 1);
    let links = service.links(&facts[0].id).await.unwrap();
    assert_eq!(links.len(), 2);
    assert!(links.iter().all(|link| link.relation == "derived_from"));

    // The proposal is settled and cannot be applied twice.
    let proposals = consolidation
        .proposals("workspace", Some("applied"))
        .await
        .unwrap();
    assert_eq!(proposals.len(), 1);
    assert!(consolidation.apply(&proposal.id, None).await.is_err());
}

#[tokio::test]
async fn consolidation_preflights_capture_policy_before_applying_anything() {
    let service = service().await;
    for outcome in ["timeout after 30 seconds", "timeout after 45 seconds"] {
        service
            .write(
                MemoryWrite::new(
                    MemoryType::Episodic,
                    format!("the integration test failed with {outcome}"),
                )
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
    let proposal = consolidation.plan("workspace").await.unwrap();
    assert!(!proposal.plan.facts.is_empty());
    service
        .update_type_access_policies(
            std::collections::BTreeMap::from([("semantic".into(), false)]),
            std::collections::BTreeMap::new(),
        )
        .unwrap();

    let error = consolidation.apply(&proposal.id, None).await.unwrap_err();
    assert!(matches!(error, PhoenixError::Unavailable(_)));
    assert!(service
        .list_typed(MemoryType::Semantic, "workspace", 10)
        .await
        .unwrap()
        .is_empty());
    assert_eq!(
        consolidation
            .proposals("workspace", Some("pending"))
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn invalid_persisted_consolidation_plans_are_reported_instead_of_discarded() {
    let service = service().await;
    service
        .store()
        .insert_consolidation_proposal(&phoenix_storage::ConsolidationProposalRow {
            id: "corrupt-plan".into(),
            scope: "workspace".into(),
            plan: "{not-json".into(),
            status: "pending".into(),
            note: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            applied_at: None,
        })
        .await
        .unwrap();
    let consolidation = crate::consolidation::ConsolidationService::new(service);

    assert!(consolidation.apply("corrupt-plan", None).await.is_err());
    assert!(consolidation
        .proposals("workspace", Some("pending"))
        .await
        .is_err());
}

#[tokio::test]
async fn a_rejected_consolidation_proposal_is_not_applied() {
    let service = service().await;
    service
        .write(
            MemoryWrite::new(MemoryType::Note, "a note that should survive").in_scope("workspace"),
        )
        .await
        .unwrap();
    let consolidation = crate::consolidation::ConsolidationService::new(service.clone());
    let proposal = consolidation.plan("workspace").await.unwrap();
    assert!(consolidation
        .reject(&proposal.id, Some("not now"))
        .await
        .unwrap());
    let proposals = consolidation
        .proposals("workspace", Some("pending"))
        .await
        .unwrap();
    assert!(proposals.is_empty());
    let notes = service
        .list_typed(MemoryType::Note, "workspace", 10)
        .await
        .unwrap();
    assert_eq!(notes.len(), 1);
}

#[tokio::test]
async fn the_dreaming_pass_links_related_records_without_removing_anything() {
    let service = service().await;
    let first = service
        .write(
            MemoryWrite::new(
                MemoryType::Note,
                "the deployment pipeline runs the cargo release build on the release runner",
            )
            .in_scope("workspace"),
        )
        .await
        .unwrap();
    let second = service
        .write(
            MemoryWrite::new(
                MemoryType::Note,
                "the deployment pipeline runs the cargo release build on the staging runner",
            )
            .in_scope("workspace"),
        )
        .await
        .unwrap();
    let unrelated = service
        .write(
            MemoryWrite::new(
                MemoryType::Note,
                "the office plants need watering on fridays",
            )
            .in_scope("workspace"),
        )
        .await
        .unwrap();

    let consolidation = crate::consolidation::ConsolidationService::new(service.clone());
    let report = consolidation.dream("workspace").await.unwrap();
    assert_eq!(report.linked, 1);

    // The related pair is connected, in whichever direction the pass walked them.
    let forward = service.links(&first.id).await.unwrap();
    let backward = service.links(&second.id).await.unwrap();
    assert!(
        forward.iter().any(|link| link.to_id == second.id)
            || backward.iter().any(|link| link.to_id == first.id),
        "the related records were not linked"
    );
    // The unrelated record is not.
    let links = service.links(&unrelated.id).await.unwrap();
    assert!(links.is_empty());
    // And nothing was removed.
    let notes = service
        .list_typed(MemoryType::Note, "workspace", 10)
        .await
        .unwrap();
    assert_eq!(notes.len(), 3);

    // A second pass finds nothing new to link.
    let report = consolidation.dream("workspace").await.unwrap();
    assert_eq!(report.linked, 0);
}

// ---- the epistemic layer ------------------------------------------------------

#[tokio::test]
async fn a_belief_is_recorded_and_read_back() {
    let service = service().await;
    let epistemic = crate::epistemic::EpistemicService::new(service.clone());
    let belief = epistemic
        .claim(crate::epistemic::BeliefClaim {
            scope: Some("workspace".into()),
            proposition: "the project stores its state in SQLite".into(),
            subject: Some("storage.engine".into()),
            confidence: Some(0.8),
            evidence: vec!["mem_1".into()],
            reason: Some("read the migration script".into()),
            agent_id: Some("agent-a".into()),
        })
        .await
        .unwrap();
    assert_eq!(belief.confidence, 0.8);
    assert_eq!(belief.status, crate::epistemic::BeliefStatus::Held);
    assert_eq!(belief.evidence, vec!["mem_1".to_string()]);

    let beliefs = epistemic.beliefs("workspace").await.unwrap();
    assert_eq!(beliefs.len(), 1);
    assert_eq!(
        beliefs[0].proposition,
        "the project stores its state in SQLite"
    );
}

#[tokio::test]
async fn a_second_belief_about_the_same_subject_revises_the_first() {
    let service = service().await;
    let epistemic = crate::epistemic::EpistemicService::new(service.clone());
    let first = epistemic
        .claim(crate::epistemic::BeliefClaim {
            scope: Some("workspace".into()),
            proposition: "the build is fast".into(),
            subject: Some("build.speed".into()),
            confidence: Some(0.4),
            ..Default::default()
        })
        .await
        .unwrap();
    let second = epistemic
        .claim(crate::epistemic::BeliefClaim {
            scope: Some("workspace".into()),
            proposition: "the build is fast".into(),
            subject: Some("build.speed".into()),
            confidence: Some(0.8),
            ..Default::default()
        })
        .await
        .unwrap();
    // The same subject is revised, not duplicated.
    assert_eq!(first.id, second.id);
    let beliefs = epistemic.beliefs("workspace").await.unwrap();
    assert_eq!(beliefs.len(), 1);
    // The confidence moves towards the new evidence.
    assert!(second.confidence > first.confidence);
    assert!(second.confidence <= 1.0);
}

#[tokio::test]
async fn an_observation_that_contradicts_a_belief_contests_it() {
    let service = service().await;
    let epistemic = crate::epistemic::EpistemicService::new(service.clone());
    epistemic
        .claim(crate::epistemic::BeliefClaim {
            scope: Some("workspace".into()),
            proposition: "the release pipeline runs on the windows runner".into(),
            subject: Some("release.runner".into()),
            confidence: Some(0.9),
            ..Default::default()
        })
        .await
        .unwrap();
    // An observation about a different subject contradicts it.
    let revisions = epistemic
        .evaluate(
            "workspace",
            "the release pipeline now runs on the linux runner",
            Some("mem_9"),
        )
        .await
        .unwrap();
    assert_eq!(revisions.len(), 1);
    assert!(revisions[0].contested);
    assert!(revisions[0].confidence < revisions[0].previous_confidence);
    let beliefs = epistemic.beliefs("workspace").await.unwrap();
    assert_eq!(beliefs[0].status, crate::epistemic::BeliefStatus::Contested);
    // The belief is contested, not deleted: what the agent used to think survives.
    assert!(beliefs[0].contra_evidence.contains(&"mem_9".to_string()));
}

#[tokio::test]
async fn an_observation_that_agrees_raises_the_confidence() {
    let service = service().await;
    let epistemic = crate::epistemic::EpistemicService::new(service.clone());
    epistemic
        .claim(crate::epistemic::BeliefClaim {
            scope: Some("workspace".into()),
            proposition: "the project stores its state in SQLite".into(),
            subject: Some("storage.engine".into()),
            confidence: Some(0.5),
            ..Default::default()
        })
        .await
        .unwrap();
    let revisions = epistemic
        .evaluate(
            "workspace",
            "the project stores its state in SQLite",
            Some("mem_2"),
        )
        .await
        .unwrap();
    assert_eq!(revisions.len(), 1);
    assert!(!revisions[0].contested);
    assert!(revisions[0].confidence > revisions[0].previous_confidence);
}

#[tokio::test]
async fn a_withdrawn_belief_is_marked_rather_than_deleted() {
    let service = service().await;
    let epistemic = crate::epistemic::EpistemicService::new(service.clone());
    let belief = epistemic
        .claim(crate::epistemic::BeliefClaim {
            scope: Some("workspace".into()),
            proposition: "the release is on friday".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(epistemic
        .retract(&belief.id, Some("the date moved".into()))
        .await
        .unwrap());
    let after = epistemic.belief(&belief.id).await.unwrap().unwrap();
    assert_eq!(after.status, crate::epistemic::BeliefStatus::Retracted);
    // The proposition is still there: what the agent used to believe is worth knowing.
    assert_eq!(after.proposition, "the release is on friday");
}

#[tokio::test]
async fn an_experience_is_gated_on_its_evidence() {
    let service = service().await;
    let epistemic = crate::epistemic::EpistemicService::new(service.clone());
    let experience = epistemic
        .record_experience(crate::epistemic::ExperienceRecord {
            scope: Some("workspace".into()),
            situation: "the integration test fails on the windows runner".into(),
            action: "install the visual studio build tools".into(),
            outcome: "the test passes".into(),
            evidence: Some("run_1".into()),
            success: true,
            min_evidence: Some(2),
        })
        .await
        .unwrap();
    // One success is an anecdote, not a rule.
    assert!(!experience.is_usable());
    assert!(epistemic
        .usable_experiences("workspace")
        .await
        .unwrap()
        .is_empty());

    // The second success opens the gate.
    epistemic
        .record_experience_outcome(&experience.id, true, Some("run_2".into()))
        .await
        .unwrap();
    let usable = epistemic.usable_experiences("workspace").await.unwrap();
    assert_eq!(usable.len(), 1);
    assert!(usable[0].is_usable());
}

#[tokio::test]
async fn an_experience_that_keeps_failing_is_retired() {
    let service = service().await;
    let epistemic = crate::epistemic::EpistemicService::new(service.clone());
    let experience = epistemic
        .record_experience(crate::epistemic::ExperienceRecord {
            scope: Some("workspace".into()),
            situation: "the migration fails".into(),
            action: "rerun the migration".into(),
            outcome: "it fails again".into(),
            evidence: None,
            success: false,
            min_evidence: Some(2),
        })
        .await
        .unwrap();
    assert!(!experience.is_usable());
    // The maintenance pass retires it rather than deleting it.
    assert_eq!(epistemic.maintain("workspace").await.unwrap(), 1);
    let after = epistemic.experience(&experience.id).await.unwrap().unwrap();
    assert!(!after.enabled);
    assert!(!after.is_usable());
}

#[tokio::test]
async fn the_consequence_simulator_reports_what_an_action_would_touch() {
    let service = service().await;
    // A goal, a procedure and a fact the action touches.
    service
        .write(
            MemoryWrite::new(MemoryType::Goal, "ship the release by friday").in_scope("workspace"),
        )
        .await
        .unwrap();
    service
        .write(
            MemoryWrite::new(
                MemoryType::Procedural,
                "run the migration before the release deploy",
            )
            .in_scope("workspace")
            .with_provenance(provenance("runbook")),
        )
        .await
        .unwrap();
    let simulator = crate::consequence::ConsequenceSimulator::new(service.clone());
    let consequences = simulator
        .simulate("workspace", "run the migration before the release deploy")
        .await
        .unwrap();
    assert!(!consequences.is_empty());
    assert!(!consequences.goals.is_empty());
    assert!(!consequences.procedures.is_empty());
    assert!(consequences.considered > 0);
    assert!(consequences.summary().contains("goal"));
}

#[tokio::test]
async fn the_consequence_simulator_says_when_it_knows_nothing() {
    let service = service().await;
    let simulator = crate::consequence::ConsequenceSimulator::new(service.clone());
    let consequences = simulator
        .simulate(
            "workspace",
            "do something entirely unrelated to anything remembered",
        )
        .await
        .unwrap();
    assert!(consequences.is_empty());
    assert!(consequences.summary().contains("nothing relevant"));
}

#[tokio::test]
async fn the_belief_ledger_marks_a_contested_belief() {
    let service = service().await;
    let epistemic = crate::epistemic::EpistemicService::new(service.clone());
    epistemic
        .claim(crate::epistemic::BeliefClaim {
            scope: Some("workspace".into()),
            proposition: "the deploy is green".into(),
            subject: Some("deploy.state".into()),
            confidence: Some(0.9),
            ..Default::default()
        })
        .await
        .unwrap();
    epistemic
        .evaluate("workspace", "the deploy is red", None)
        .await
        .unwrap();
    let beliefs = epistemic.beliefs("workspace").await.unwrap();
    let block = crate::epistemic::EpistemicService::ledger_block(&beliefs, 4_096);
    assert!(block.contains("contested"));
    assert!(block.contains("the deploy is green"));
    // The ledger is the agent's own estimate, and it says so.
    assert!(block.contains("not facts"));
}

// ---- the claim grounding and the sentinel ------------------------------------

#[tokio::test]
async fn a_claim_backed_by_the_evidence_is_supported() {
    let grounder = crate::grounding::ClaimGrounder::new();
    let evidence = vec![
        crate::grounding::Evidence::new("tool_output", "cargo test: 42 passed; 0 failed"),
        crate::grounding::Evidence::new("file", "the test suite lives in crates/"),
    ];
    let grounding = grounder.ground("the test suite passes with 42 tests", &evidence);
    assert!(grounding.is_supported(), "{grounding:?}");
    assert!(grounding.summary().contains("supported"));
}

#[tokio::test]
async fn a_claim_the_evidence_contradicts_is_reported_as_contradicted() {
    let grounder = crate::grounding::ClaimGrounder::new();
    let evidence = vec![crate::grounding::Evidence::new(
        "test_output",
        "cargo test: 3 failed; 39 passed",
    )];
    let grounding = grounder.ground("the test suite passes", &evidence);
    assert!(grounding.is_contradicted(), "{grounding:?}");
    assert!(grounding.summary().contains("CONTRADICTED"));
}

#[tokio::test]
async fn a_claim_the_evidence_says_nothing_about_is_ungrounded() {
    let grounder = crate::grounding::ClaimGrounder::new();
    let evidence = vec![crate::grounding::Evidence::new(
        "tool_output",
        "cargo test: 42 passed; 0 failed",
    )];
    let grounding = grounder.ground("the deployment is scheduled for friday", &evidence);
    assert!(matches!(
        grounding,
        crate::grounding::Grounding::Ungrounded { considered: 1 }
    ));
}

#[tokio::test]
async fn a_report_says_which_of_its_claims_are_not_grounded() {
    let grounder = crate::grounding::ClaimGrounder::new();
    let evidence = vec![crate::grounding::Evidence::new(
        "test_output",
        "cargo test: 42 passed; 0 failed",
    )];
    let claims = vec![
        "the test suite passes".to_string(),
        "the deployment is scheduled for friday".to_string(),
    ];
    let report = grounder.ground_report(&claims, &evidence);
    assert_eq!(report.total, 2);
    assert_eq!(report.grounded, 1);
    assert_eq!(report.ungrounded, 1);
    assert_eq!(report.contradicted, 0);
    assert!((report.coverage() - 0.5).abs() < 1e-9);
    assert!(report.summary().contains("1 of 2"));
}

#[tokio::test]
async fn the_sentinel_repairs_an_index_that_drifted() {
    let service = service().await;
    let item = service
        .write(MemoryWrite::new(MemoryType::Note, "an indexable observation").in_scope("workspace"))
        .await
        .unwrap();
    // The record survives but its index entry does not.
    service.store().delete_memory_fts(&item.id).await.unwrap();

    let sentinel = crate::sentinel::Sentinel::new(service.clone());
    let report = sentinel.repair("workspace").await.unwrap();
    assert_eq!(report.records_missing_from_index, 1);
    assert!(report.index_entries_rebuilt > 0);
    assert!(!report.is_clean());

    // The record is findable by keyword again.
    let hits = service
        .search("indexable observation", Some("workspace"), 5)
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
}

#[tokio::test]
async fn the_sentinel_reports_a_whole_store_as_clean() {
    let service = service().await;
    service
        .write(MemoryWrite::new(MemoryType::Note, "a healthy observation").in_scope("workspace"))
        .await
        .unwrap();
    let sentinel = crate::sentinel::Sentinel::new(service.clone());
    let report = sentinel.repair("workspace").await.unwrap();
    assert!(report.is_clean(), "{report:?}");
    assert!(report.summary().contains("whole"));
}

#[tokio::test]
async fn the_sentinel_expires_the_records_that_outlived_their_window() {
    let service = service().await;
    let item = service
        .write(
            MemoryWrite::new(MemoryType::Note, "a short-lived observation").in_scope("workspace"),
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
    let sentinel = crate::sentinel::Sentinel::new(service.clone());
    let report = sentinel.repair("workspace").await.unwrap();
    assert!(report.records_expired >= 1);
    let record = service.get(&item.id).await.unwrap().unwrap();
    assert_eq!(record.state, MemoryState::Expired);
}

// ---- the improvements ---------------------------------------------------------

#[tokio::test]
async fn a_record_infers_its_own_tone_when_the_writer_states_none() {
    let service = service().await;
    let unhappy = service
        .write(
            MemoryWrite::new(
                MemoryType::Episodic,
                "the release pipeline failed again and the build crashed",
            )
            .in_scope("workspace"),
        )
        .await
        .unwrap();
    let calm = service
        .write(
            MemoryWrite::new(
                MemoryType::Episodic,
                "the changelog lists the version numbers of each release",
            )
            .in_scope("workspace"),
        )
        .await
        .unwrap();
    // The failing memory is unpleasant and strongly felt.
    assert!(unhappy.affect.valence < 0.0, "{:?}", unhappy.affect);
    assert!(unhappy.affect.arousal > calm.affect.arousal);
    // The changelog note is neither.
    assert_eq!(calm.affect.valence, 0.0);
}

#[tokio::test]
async fn a_stated_tone_is_kept_and_not_overwritten_by_the_inference() {
    let service = service().await;
    let stated = service
        .write(MemoryWrite {
            memory_type: Some(MemoryType::Episodic),
            scope: Some("workspace".into()),
            content: "the build failed".into(),
            affect: crate::policy::Affect::positive(),
            ..MemoryWrite::default()
        })
        .await
        .unwrap();
    assert_eq!(stated.affect.valence, 0.6);
}

#[tokio::test]
async fn the_sentinel_leaves_a_foreign_models_vector_alone() {
    let service = service_with_embedder().await;
    let item = service
        .write(MemoryWrite::new(MemoryType::Note, "a note with a vector").in_scope("workspace"))
        .await
        .unwrap();
    // The record's vector came from a model that is no longer configured.
    service
        .store()
        .set_memory_record_embedding(&item.id, &[0.1, 0.2, 0.3], "text-embedding-3-small")
        .await
        .unwrap();
    let sentinel = crate::sentinel::Sentinel::new(service.clone());
    let report = sentinel.repair("workspace").await.unwrap();
    // The vector is reported, not replaced: the local embedder's would be worse.
    assert_eq!(report.vectors_stale, 1);
    assert_eq!(report.vectors_rebuilt, 0);
    let after = service.get(&item.id).await.unwrap().unwrap();
    assert!(after.embedded);
}

#[tokio::test]
async fn the_sentinel_repairs_only_the_records_that_lost_their_index_entry() {
    let service = service().await;
    let kept = service
        .write(
            MemoryWrite::new(MemoryType::Note, "a record that kept its entry")
                .in_scope("workspace"),
        )
        .await
        .unwrap();
    let lost = service
        .write(
            MemoryWrite::new(MemoryType::Note, "a record that lost its entry")
                .in_scope("workspace"),
        )
        .await
        .unwrap();
    service.store().delete_memory_fts(&lost.id).await.unwrap();
    let sentinel = crate::sentinel::Sentinel::new(service.clone());
    let report = sentinel.repair("workspace").await.unwrap();
    assert_eq!(report.records_missing_from_index, 1);
    // Both records are findable again.
    let hits = service
        .search("record kept entry", Some("workspace"), 5)
        .await
        .unwrap();
    assert!(hits.iter().any(|hit| hit.item.id == kept.id));
    let hits = service
        .search("record lost entry", Some("workspace"), 5)
        .await
        .unwrap();
    assert!(hits.iter().any(|hit| hit.item.id == lost.id));
}

#[tokio::test]
async fn a_procedure_outcome_also_files_an_experience() {
    let service = service().await;
    let procedure = service
        .write(MemoryWrite {
            memory_type: Some(MemoryType::Procedural),
            scope: Some("workspace".into()),
            content: "run the migration before the deploy".into(),
            key: Some("release.migration".into()),
            summary: Some("the release migration".into()),
            provenance: provenance("runbook"),
            ..MemoryWrite::default()
        })
        .await
        .unwrap();
    let epistemic = crate::epistemic::EpistemicService::new(service.clone());
    assert!(epistemic
        .record_procedure_outcome(&procedure.id, true, Some("run_1".into()))
        .await
        .unwrap());
    // The procedure's confidence moved.
    let after = service.get(&procedure.id).await.unwrap().unwrap();
    assert_eq!(after.success_count, 1);
    // And the experience library learned from the same event.
    let experiences = epistemic.experiences("workspace").await.unwrap();
    assert_eq!(experiences.len(), 1);
    assert_eq!(experiences[0].success_count, 1);
}

#[tokio::test]
async fn the_consolidation_pass_and_the_plan_agree() {
    let service = service().await;
    for outcome in ["timeout after 30 seconds", "timeout after 45 seconds"] {
        service
            .write(
                MemoryWrite::new(
                    MemoryType::Episodic,
                    format!("the integration test failed with {outcome}"),
                )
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
    // The direct pass and the reviewed pass are the same pass: the direct one goes
    // through the plan.
    let proposal = consolidation.plan("workspace").await.unwrap();
    assert_eq!(proposal.plan.facts.len(), 1);
    let report = consolidation.consolidate("workspace").await.unwrap();
    assert_eq!(report.promoted.len(), 1);
    // And the fact exists exactly once.
    let facts = service
        .list_typed(MemoryType::Semantic, "workspace", 10)
        .await
        .unwrap();
    assert_eq!(facts.len(), 1);
}

#[tokio::test]
async fn a_pair_that_is_already_a_conflict_is_not_reported_again() {
    let service = service().await;
    service
        .write(MemoryWrite {
            memory_type: Some(MemoryType::Semantic),
            scope: Some("workspace".into()),
            content: "the database engine is sqlite".into(),
            key: Some("database.engine".into()),
            provenance: provenance("user"),
            ..MemoryWrite::default()
        })
        .await
        .unwrap();
    service
        .write(MemoryWrite {
            memory_type: Some(MemoryType::Semantic),
            scope: Some("workspace".into()),
            content: "the database engine is postgres".into(),
            key: Some("database.engine".into()),
            provenance: provenance("user"),
            ..MemoryWrite::default()
        })
        .await
        .unwrap();
    let consolidation = crate::consolidation::ConsolidationService::new(service.clone());
    let first = consolidation.detect_conflicts("workspace").await.unwrap();
    assert_eq!(first.len(), 1);
    // The second pass finds the same disagreement and does not record it twice.
    let second = consolidation.detect_conflicts("workspace").await.unwrap();
    assert!(second.is_empty());
    let stored = service
        .store()
        .list_memory_conflicts("workspace", Some("open"), 10)
        .await
        .unwrap();
    assert_eq!(stored.len(), 1);
}

// ---- the multi-agent consensus -----------------------------------------------

#[tokio::test]
async fn the_consensus_finds_where_two_agents_diverge() {
    let service = service().await;
    // Two agents write about the same subject and disagree.
    service
        .write(MemoryWrite {
            memory_type: Some(MemoryType::Semantic),
            scope: Some("shared".into()),
            content: "the database engine is sqlite".into(),
            key: Some("database.engine".into()),
            agent_id: Some("agent-a".into()),
            provenance: provenance("agent-a"),
            ..MemoryWrite::default()
        })
        .await
        .unwrap();
    service
        .write(MemoryWrite {
            memory_type: Some(MemoryType::Semantic),
            scope: Some("shared".into()),
            content: "the database engine is postgres".into(),
            key: Some("database.engine".into()),
            agent_id: Some("agent-b".into()),
            provenance: provenance("agent-b"),
            ..MemoryWrite::default()
        })
        .await
        .unwrap();

    let consensus = crate::consensus::ConsensusService::new(service.clone());
    let reports = consensus.report("shared").await.unwrap();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].subject, "database.engine");
    assert_eq!(reports[0].agents.len(), 2);
    assert!(reports[0].agreed.is_empty());
    assert_eq!(reports[0].divergent.len(), 2);
    assert!(reports[0].has_divergence());

    // The divergence is recorded as a conflict, so the operator resolves it the same
    // way they resolve a single agent's contradiction.
    let recorded = consensus.record_divergences("shared").await.unwrap();
    assert_eq!(recorded, 1);
    let conflicts = service
        .store()
        .list_memory_conflicts("shared", Some("open"), 10)
        .await
        .unwrap();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].subject, "database.engine");
}

#[tokio::test]
async fn the_consensus_reports_what_the_agents_agree_on() {
    let service = service().await;
    // Two agents say the same thing in slightly different words. The wording
    // differs, so the records are distinct; the meaning agrees.
    for (agent, content) in [
        ("agent-a", "the project stores its state in SQLite"),
        (
            "agent-b",
            "the project stores its state in the SQLite database",
        ),
    ] {
        service
            .write(MemoryWrite {
                memory_type: Some(MemoryType::Semantic),
                scope: Some("shared".into()),
                content: content.into(),
                key: Some("storage.engine".into()),
                agent_id: Some(agent.into()),
                provenance: provenance(agent),
                ..MemoryWrite::default()
            })
            .await
            .unwrap();
    }
    let consensus = crate::consensus::ConsensusService::new(service.clone());
    let reports = consensus.report("shared").await.unwrap();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].agreed.len(), 1);
    assert!(reports[0].divergent.is_empty());
    assert!(!reports[0].has_divergence());
}

#[tokio::test]
async fn one_agents_account_is_not_a_consensus() {
    let service = service().await;
    service
        .write(MemoryWrite {
            memory_type: Some(MemoryType::Semantic),
            scope: Some("shared".into()),
            content: "the project stores its state in SQLite".into(),
            key: Some("storage.engine".into()),
            agent_id: Some("agent-a".into()),
            provenance: provenance("agent-a"),
            ..MemoryWrite::default()
        })
        .await
        .unwrap();
    let consensus = crate::consensus::ConsensusService::new(service.clone());
    assert!(consensus.report("shared").await.unwrap().is_empty());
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
    let summaries = service
        .summaries("workspace", Some("thr_1"), 10)
        .await
        .unwrap();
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
        .write(MemoryWrite {
            memory_type: Some(MemoryType::Temporal),
            scope: Some("workspace".into()),
            content: "the release branch was cut on friday".into(),
            provenance: provenance("user"),
            valid_from: Some((now - chrono::Duration::days(2)).to_rfc3339()),
            valid_to: Some((now - chrono::Duration::days(1)).to_rfc3339()),
            ..MemoryWrite::default()
        })
        .await
        .unwrap();
    let filter = phoenix_storage::MemoryRecordFilter {
        scope: Some("workspace".into()),
        state: Some(MemoryState::Active.as_str().to_string()),
        valid_at: Some(now.to_rfc3339()),
        ..phoenix_storage::MemoryRecordFilter::default()
    };
    let rows = service
        .store()
        .list_memory_records(&filter, 10)
        .await
        .unwrap();
    assert!(rows.is_empty());

    let earlier = phoenix_storage::MemoryRecordFilter {
        valid_at: Some(
            (now - chrono::Duration::days(1) - chrono::Duration::hours(12)).to_rfc3339(),
        ),
        ..filter.clone()
    };
    let rows = service
        .store()
        .list_memory_records(&earlier, 10)
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
}
