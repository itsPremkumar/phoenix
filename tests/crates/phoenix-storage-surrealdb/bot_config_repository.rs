use phoenix_storage_surrealdb::{BotConfigRepository, BotModelConfigRow, BotRoutineRow};
use phoenix_storage_surrealdb::runtime::SurrealRepositories;

#[tokio::test]
async fn bot_configs_and_routines_round_trip_with_owner_isolation() {
    let repositories = SurrealRepositories::open_isolated("workforce-owner-a")
        .await
        .unwrap();
    let bot = repositories
        .bots
        .create_bot(phoenix_storage_surrealdb::BotSpec {
            name: "work-bot",
            display_name: None,
            role: "general",
            soul: None,
            model: None,
            department: None,
            capabilities: &[],
            toolsets: &[],
            skills: &[],
            budget: None,
            max_concurrency: 1,
            metadata: None,
            actor: "test",
        })
        .await
        .unwrap();
    let config = BotModelConfigRow {
        bot_name: bot.id.clone(),
        model: "local-model".into(),
        provider: Some("local".into()),
        params: "{\"temperature\":0}".into(),
        updated_at: "2026-10-24T00:00:00Z".into(),
    };
    repositories
        .bot_config
        .set_model_config(&config)
        .await
        .unwrap();
    assert_eq!(
        repositories
            .bot_config
            .get_model_config(&bot.id)
            .await
            .unwrap(),
        Some(config)
    );

    let routine = BotRoutineRow {
        id: "routine-1".into(),
        bot_name: bot.id.clone(),
        name: "review".into(),
        steps: "[\"inspect\"]".into(),
        trigger: "{}".into(),
        state: "active".into(),
        runs: 0,
        created_at: "2026-10-24T00:00:00Z".into(),
        updated_at: None,
    };
    repositories
        .bot_config
        .insert_routine(&routine)
        .await
        .unwrap();
    assert_eq!(
        repositories
            .bot_config
            .list_routines(&bot.id)
            .await
            .unwrap(),
        vec![routine]
    );
    assert!(repositories
        .bot_config
        .delete_routine(&bot.id, "review")
        .await
        .unwrap());
    assert!(!repositories
        .bot_config
        .delete_routine(&bot.id, "review")
        .await
        .unwrap());
    assert!(repositories
        .bot_config
        .delete_model_config(&bot.id)
        .await
        .unwrap());
    assert!(!repositories
        .bot_config
        .delete_model_config(&bot.id)
        .await
        .unwrap());

    let other_owner = phoenix_storage_surrealdb::SurrealBotConfigRepository::new(
        repositories.core.clone(),
        "workforce-owner-b",
    );
    assert!(other_owner
        .get_model_config(&bot.id)
        .await
        .unwrap()
        .is_none());
    assert!(other_owner.list_routines(&bot.id).await.unwrap().is_empty());
}
