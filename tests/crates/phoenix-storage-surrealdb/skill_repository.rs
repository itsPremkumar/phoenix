use phoenix_storage_surrealdb::skills::SkillTier;
use phoenix_storage_surrealdb::SurrealRepositories;

#[tokio::test]
async fn skill_metadata_curation_and_graph_use_the_shared_surreal_database() {
    let repositories = SurrealRepositories::open_isolated("skills-test")
        .await
        .expect("SurrealDB schema opens");
    let skills = &repositories.skills;

    skills
        .register_skill("example", "first description", Some("skills/example"))
        .await
        .unwrap();
    let original = skills.list_skills(100, 0).await.unwrap().remove(0);
    skills
        .register_skill("example", "updated description", Some("skills/new-example"))
        .await
        .unwrap();
    let updated = skills.list_skills(100, 0).await.unwrap().remove(0);
    assert_eq!(updated.id, original.id);
    assert_eq!(updated.installed_at, original.installed_at);
    assert_eq!(updated.description.as_deref(), Some("updated description"));
    assert_eq!(updated.path.as_deref(), Some("skills/new-example"));

    skills
        .set_skill_tier("example", SkillTier::Loadable, Some("used in practice"))
        .await
        .unwrap();
    assert_eq!(
        skills
            .get_skill_tier("example")
            .await
            .unwrap()
            .unwrap()
            .tier,
        "loadable"
    );
    skills
        .insert_skill_graph_edge("example", "helper", "requires")
        .await
        .unwrap();
    skills
        .insert_skill_graph_edge("example", "helper", "requires")
        .await
        .unwrap();
    assert_eq!(skills.list_skill_graph().await.unwrap().len(), 1);

    skills.record_skill_use("example").await.unwrap();
    skills.record_skill_use("example").await.unwrap();
    assert_eq!(skills.list_skill_usage(100, 0).await.unwrap()[0].count, 2);

    skills.pin_skill("example").await.unwrap();
    let first_pin = skills.list_pinned_skills(100, 0).await.unwrap();
    skills.pin_skill("example").await.unwrap();
    assert_eq!(skills.list_pinned_skills(100, 0).await.unwrap(), first_pin);
}
