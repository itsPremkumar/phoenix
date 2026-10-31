// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cli\src\automation_runtime.rs
// original inline module name: tests

    use super::*;
    use chrono::{Duration, Utc};
    use phoenix_automations::{AutomationJob, Payload, Schedule, SessionTarget};

    #[tokio::test]
    async fn injected_conversation_repository_owns_automation_thread_and_messages() {
        let directory = tempfile::tempdir().unwrap();
        let sqlite = Store::new(&directory.path().join("sentinel.sqlite")).unwrap();
        let surreal = phoenix_storage_surrealdb::SurrealRepositories::open_in_memory("owner-a")
            .await
            .unwrap();

        let config = phoenix_config::Config::default();
        let models = phoenix_models::build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], false, &[]).unwrap();
        let agent = phoenix_agent::AgentRunner::new(sqlite.clone(), config, models, tools.clone());
        let executor = RuntimeExecutor::new(sqlite.clone(), agent, tools, None)
            .with_conversation_repository(surreal.conversations.clone());
        let job = AutomationJob::new(
            "repository-test",
            Schedule::at(Utc::now() + Duration::hours(1)),
            Payload::SystemEvent {
                text: "persist through the injected repository".to_string(),
            },
            SessionTarget::Custom {
                name: "repository-test".to_string(),
            },
            Some("owner-a".to_string()),
        );

        let thread_id = executor.resolve_thread(&job).await.unwrap();
        executor
            .enqueue_system_event(thread_id, "persist through the injected repository")
            .await
            .unwrap();

        assert!(surreal
            .conversations
            .get_thread(thread_id)
            .await
            .unwrap()
            .is_some());
        let messages = surreal
            .conversations
            .list_messages(thread_id, 10)
            .await
            .unwrap();
        assert_eq!(messages.len(), 1);
        assert!(messages[0]
            .parts
            .contains("persist through the injected repository"));

        // A SQLite row here would prove the injected adapter was bypassed.
        assert!(sqlite.get_thread(thread_id).await.unwrap().is_none());
        assert!(sqlite
            .list_messages(thread_id, 10)
            .await
            .unwrap()
            .is_empty());
    }
