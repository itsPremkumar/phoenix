// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-storage-surrealdb\src\bot_repository.rs
// original inline module name: tests

    use super::*;
    use crate::runtime::SurrealRepositories;

    #[tokio::test]
    async fn bot_repository_is_owner_scoped_and_keeps_revision_events_and_kill_switch() {
        let repositories = SurrealRepositories::open_in_memory("bot-owner-a")
            .await
            .unwrap();
        let core = repositories.core.clone();
        let owner = SurrealBotRepository::new(core.clone(), "bot-owner-a");
        let other = SurrealBotRepository::new(core, "bot-owner-b");
        let bot = owner
            .create_bot(
                "  coder-one ",
                None,
                "coder",
                Some("first"),
                None,
                None,
                &[],
                &[],
                &[],
                None,
                1,
                None,
                "operator",
            )
            .await
            .unwrap();

        assert_eq!(
            owner.get_bot(&bot.id).await.unwrap().unwrap().name,
            "coder-one"
        );
        assert!(other.get_bot(&bot.id).await.unwrap().is_none());
        assert!(other.get_bot_by_name("coder-one").await.unwrap().is_none());
        assert!(other.list_bots(None, None, 50).await.unwrap().is_empty());

        owner
            .core
            .engine()
            .execute_with(
                "UPDATE $id SET state = 'sleeping' WHERE owner_id = $owner;",
                vec![
                    ("id", value(SurrealBotRepository::id(&bot.id))),
                    ("owner", value("bot-owner-a".to_string())),
                ],
            )
            .await
            .unwrap();
        assert!(other.wake_bot(&bot.id, "operator").await.is_err());
        let awake = owner.wake_bot(&bot.id, "operator").await.unwrap();
        assert_eq!(awake.state, "active");
        assert_eq!(owner.wake_bot(&bot.id, "operator").await.unwrap().state, "active");
        let wake_events = owner.bot_events(&bot.id, 20).await.unwrap();
        assert!(wake_events.iter().any(|event| {
            event.kind == "bot.state_changed"
                && event.from_state.as_deref() == Some("sleeping")
                && event.to_state.as_deref() == Some("active")
        }));

        let patched = owner
            .patch_bot(
                &bot.id,
                BotPatch {
                    soul: Some("second".into()),
                    ..BotPatch::default()
                },
                "operator",
            )
            .await
            .unwrap();
        assert_eq!(patched.soul.as_deref(), Some("second"));
        let revisions = owner.list_bot_profile_revisions(&bot.id, 10).await.unwrap();
        assert_eq!(revisions.len(), 2);
        assert!(other.list_bot_profile_revisions(&bot.id, 10).await.is_err());

        owner
            .pause_bot(&bot.id, "maintenance", "operator")
            .await
            .unwrap();
        owner.resume_bot(&bot.id, "operator").await.unwrap();
        let events = owner.bot_events(&bot.id, 20).await.unwrap();
        assert!(events.iter().any(|event| event.kind == "bot.paused"));
        assert!(events.iter().any(|event| event.kind == "bot.resumed"));
        assert!(other.bot_events(&bot.id, 20).await.is_err());

        owner
            .set_kill_switch(true, Some("maintenance drill"), "operator")
            .await
            .unwrap();
        assert!(owner.get_kill_switch().await.unwrap().active);
        // The kill switch is intentionally fleet-wide, matching the existing SQLite API.
        assert!(other.get_kill_switch().await.unwrap().active);
        owner
            .set_kill_switch(false, None, "operator")
            .await
            .unwrap();
    }
