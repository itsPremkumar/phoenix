use phoenix_storage::{CapabilityCompositionRow, CapabilityRecordRow, CapabilityRepository};
use phoenix_storage_surrealdb::SurrealRepositories;

#[tokio::test]
async fn capability_records_profiles_and_compositions_persist_with_stable_identity() {
    let repositories = SurrealRepositories::open_in_memory("operator")
        .await
        .expect("the SurrealDB schema opens");

    repositories
        .capabilities
        .set_profile("planner", "[\"plan\"]", "{}")
        .await
        .expect("profile is written");
    let first_profile = repositories
        .capabilities
        .get_profile("planner")
        .await
        .expect("profile can be read")
        .expect("profile exists");
    assert_eq!(first_profile.version, 1);
    repositories
        .capabilities
        .set_profile("planner", "[\"plan\",\"review\"]", "{\"score\":0.8}")
        .await
        .expect("profile is replaced");
    let updated_profile = repositories
        .capabilities
        .get_profile("planner")
        .await
        .expect("updated profile can be read")
        .expect("profile exists");
    assert_eq!(updated_profile.version, 2);
    assert_eq!(updated_profile.capabilities, "[\"plan\",\"review\"]");

    let first = CapabilityRecordRow {
        id: "cap_original".into(),
        bot_name: "planner".into(),
        capability: "plan".into(),
        status: "observed".into(),
        score: 0.7,
        samples: 1,
        detail: None,
        created_at: "2025-01-01T00:00:00Z".into(),
        updated_at: None,
    };
    repositories
        .capabilities
        .upsert_record(&first)
        .await
        .expect("record is inserted");
    let inserted = repositories
        .capabilities
        .list_records(Some("planner"))
        .await
        .expect("inserted record can be read")
        .remove(0);
    assert_eq!(inserted.updated_at, None);
    let mut update = first.clone();
    update.id = "cap_replacement_must_not_win".into();
    update.status = "assigned".into();
    update.score = 0.9;
    update.samples = 3;
    update.created_at = "2026-01-01T00:00:00Z".into();
    update.updated_at = Some("2026-01-01T00:00:01Z".into());
    repositories
        .capabilities
        .upsert_record(&update)
        .await
        .expect("record is updated");
    let record = repositories
        .capabilities
        .list_records(Some("planner"))
        .await
        .expect("records can be listed")
        .remove(0);
    assert_eq!(record.id, "cap_original");
    assert_eq!(record.created_at, "2025-01-01T00:00:00Z");
    assert_eq!(record.status, "assigned");
    assert_eq!(record.samples, 3);
    assert!(record.updated_at.is_some());

    let composition = CapabilityCompositionRow {
        id: "composition_one".into(),
        name: "planning team".into(),
        members: "[\"planner\"]".into(),
        intent: Some("planning".into()),
        state: "active".into(),
        created_at: "2025-01-01T00:00:00Z".into(),
    };
    repositories
        .capabilities
        .insert_composition(&composition)
        .await
        .expect("composition is inserted");
    let mut changed = composition.clone();
    changed.id = "composition_two".into();
    changed.members = "[\"planner\",\"reviewer\"]".into();
    changed.created_at = "2026-01-01T00:00:00Z".into();
    repositories
        .capabilities
        .insert_composition(&changed)
        .await
        .expect("same-name composition is updated");
    let loaded = repositories
        .capabilities
        .get_composition("planning team")
        .await
        .expect("composition can be read")
        .expect("composition exists");
    assert_eq!(loaded.id, "composition_one");
    assert_eq!(loaded.members, "[\"planner\",\"reviewer\"]");
    assert_eq!(loaded.created_at, "2025-01-01T00:00:00Z");
    assert_eq!(
        repositories
            .capabilities
            .list_compositions()
            .await
            .expect("list works")
            .len(),
        1
    );
}
