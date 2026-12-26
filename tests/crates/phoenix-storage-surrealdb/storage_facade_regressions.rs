use phoenix_core::{PhoenixError, ThreadId};
use phoenix_storage_surrealdb::{NewBrainProposal, Store, SurrealEngine, SurrealRepositories};
use phoenix_surreal_engine::config::DatabaseSettings;
use phoenix_surreal_engine::SurrealConfig;
use uuid::Uuid;

async fn owner_store() -> (Store, SurrealEngine, String) {
    let settings = DatabaseSettings {
        namespace: phoenix_surreal_engine::config::TEST_SURREAL_NAMESPACE.to_string(),
        database: format!("regressions_{}", Uuid::new_v4().simple()),
        ..DatabaseSettings::default()
    };
    let config = SurrealConfig::from_settings(&settings).expect("test SurrealDB config");
    let repositories = SurrealRepositories::open(&config, "storage-facade-regressions")
        .await
        .expect("open isolated remote repositories");
    let engine = repositories.engine.clone();
    let store = repositories.store_for_owner("owner-a");
    (store, engine, settings.database)
}

#[tokio::test]
async fn brain_files_and_proposals_are_persistent_and_owner_scoped() {
    let (store, engine, database) = owner_store().await;
    let other = store.scoped_to("owner-b");

    let file = store
        .upsert_brain_file(
            "SOUL.md",
            "identity",
            Some("voice and values"),
            "digest-1",
            42,
            Some("backups/soul.md"),
        )
        .await
        .expect("upsert brain file");
    let updated = store
        .upsert_brain_file("soul.md", "identity", None, "digest-2", 84, None)
        .await
        .expect("update brain file by normalized name");

    assert_eq!(updated.id, file.id);
    assert_eq!(updated.digest, "digest-2");
    assert_eq!(store.list_brain_files().await.unwrap().len(), 1);
    assert!(other.list_brain_files().await.unwrap().is_empty());
    assert!(!other.delete_brain_file("soul.md").await.unwrap());

    let proposal = store
        .create_brain_proposal(NewBrainProposal {
            owner_id: Some("owner-b".into()),
            target_kind: "brain_file".into(),
            target_name: "SOUL.md".into(),
            content: Some("updated content".into()),
            diff: None,
            rationale: "improve the agent identity".into(),
            evidence_refs: vec!["eval-1".into()],
            confidence: Some(0.9),
        })
        .await
        .expect("create brain proposal");

    assert_eq!(proposal.owner_id.as_deref(), Some("owner-a"));
    assert!(other
        .list_brain_proposals(None, 20)
        .await
        .unwrap()
        .is_empty());
    assert!(matches!(
        other
            .decide_brain_proposal(&proposal.id, "approved", Some("owner-b"))
            .await,
        Err(PhoenixError::NotFound {
            entity: "brain proposal",
            ..
        })
    ));
    let decided = store
        .decide_brain_proposal(&proposal.id, "approved", Some("owner-a"))
        .await
        .expect("owner decides proposal");
    assert_eq!(decided.status, "approved");
    assert!(decided.decided_at.is_some());

    assert!(store.delete_brain_file("soul.md").await.unwrap());
    assert!(store.list_brain_files().await.unwrap().is_empty());
    engine
        .remove_database(&database)
        .await
        .expect("remove isolated regression database");
}

#[tokio::test]
async fn channel_bindings_round_trip_without_cross_owner_access() {
    let (store, engine, database) = owner_store().await;
    let other = store.scoped_to("owner-b");
    let thread_id = ThreadId::new();
    store
        .create_thread(thread_id, Some("channel thread"), None)
        .await
        .expect("create channel thread");

    let binding = store
        .bind_channel(
            "telegram",
            "chat-1",
            thread_id,
            Some("principal-1"),
            Some("owner-b"),
            Some("Support"),
        )
        .await
        .expect("bind channel");
    assert!(binding.active);
    assert_eq!(binding.thread_id, thread_id.to_string());
    assert_eq!(binding.owner_id.as_deref(), Some("owner-a"));
    assert!(matches!(
        other
            .bind_channel("telegram", "foreign-thread", thread_id, None, None, None)
            .await,
        Err(PhoenixError::NotFound {
            entity: "thread",
            ..
        })
    ));
    assert_eq!(store.list_channel_bindings().await.unwrap().len(), 1);
    assert!(other.list_channel_bindings().await.unwrap().is_empty());
    assert!(other
        .channel_binding("telegram", "chat-1")
        .await
        .unwrap()
        .is_none());
    assert!(!other.unbind_channel("telegram", "chat-1").await.unwrap());

    let other_thread_id = ThreadId::new();
    other
        .create_thread(other_thread_id, Some("other channel thread"), None)
        .await
        .expect("create other owner's channel thread");
    let other_binding = other
        .bind_channel(
            "telegram",
            "chat-1",
            other_thread_id,
            None,
            Some("owner-a"),
            None,
        )
        .await
        .expect("tenants can reuse the same channel business key");
    assert_eq!(other_binding.owner_id.as_deref(), Some("owner-b"));
    assert_eq!(other_binding.thread_id, other_thread_id.to_string());
    assert_eq!(
        store
            .channel_binding("telegram", "chat-1")
            .await
            .unwrap()
            .unwrap()
            .thread_id,
        thread_id.to_string()
    );

    assert!(other.unbind_channel("telegram", "chat-1").await.unwrap());
    assert!(other.list_channel_bindings().await.unwrap().is_empty());
    assert_eq!(store.list_channel_bindings().await.unwrap().len(), 1);
    assert!(store.unbind_channel("telegram", "chat-1").await.unwrap());
    assert!(store.list_channel_bindings().await.unwrap().is_empty());
    engine
        .remove_database(&database)
        .await
        .expect("remove isolated regression database");
}

#[tokio::test]
async fn recipe_runs_are_resumable_idempotent_and_owner_scoped() {
    let (store, engine, database) = owner_store().await;
    let other = store.scoped_to("owner-b");
    let thread_id = ThreadId::new();
    store
        .create_thread(thread_id, Some("recipe thread"), None)
        .await
        .expect("create recipe thread");
    let thread_id = thread_id.to_string();

    assert!(matches!(
        store
            .create_recipe_run("", "release-check", &thread_id, r#"{"steps":[]}"#, 3)
            .await,
        Err(PhoenixError::Invalid(_))
    ));
    assert!(matches!(
        store
            .create_recipe_run(
                " recipe-run-1 ",
                "release-check",
                &thread_id,
                r#"{"steps":[]}"#,
                3
            )
            .await,
        Err(PhoenixError::Invalid(_))
    ));
    assert!(matches!(
        store
            .create_recipe_run("recipe-run-1", "", &thread_id, r#"{"steps":[]}"#, 3)
            .await,
        Err(PhoenixError::Invalid(_))
    ));
    assert!(matches!(
        store
            .create_recipe_run(
                "recipe-run-1",
                "release-check",
                &thread_id,
                r#"{"steps":[]}"#,
                0
            )
            .await,
        Err(PhoenixError::Invalid(_))
    ));
    assert!(matches!(
        other
            .create_recipe_run(
                "foreign-thread-run",
                "release-check",
                &thread_id,
                r#"{"steps":[]}"#,
                3
            )
            .await,
        Err(PhoenixError::NotFound {
            entity: "thread",
            ..
        })
    ));

    store
        .create_recipe_run(
            "recipe-run-1",
            "release-check",
            &thread_id,
            r#"{"steps":[]}"#,
            3,
        )
        .await
        .expect("create recipe run");
    let created = store
        .get_recipe_run("recipe-run-1")
        .await
        .unwrap()
        .expect("read recipe run");
    assert_eq!(created.state, "created");
    assert_eq!(created.max_attempts, 3);
    assert_eq!(store.list_resumable_recipe_runs(20).await.unwrap().len(), 1);
    assert!(other
        .list_resumable_recipe_runs(20)
        .await
        .unwrap()
        .is_empty());
    assert!(other
        .get_recipe_run("recipe-run-1")
        .await
        .unwrap()
        .is_none());

    store
        .update_recipe_run(
            "recipe-run-1",
            Some("running"),
            Some(r#"{"step-1":{"attempts":1}}"#),
            None,
            None,
            false,
        )
        .await
        .expect("mark recipe run running");
    store
        .create_recipe_run(
            "recipe-run-1",
            "release-check",
            &thread_id,
            r#"{"steps":[]}"#,
            3,
        )
        .await
        .expect("repeat creation is idempotent for the owner");
    assert_eq!(
        store
            .get_recipe_run("recipe-run-1")
            .await
            .unwrap()
            .unwrap()
            .state,
        "running"
    );

    let other_thread_id = ThreadId::new();
    other
        .create_thread(other_thread_id, Some("other recipe thread"), None)
        .await
        .expect("create other owner's thread");
    assert!(matches!(
        other
            .create_recipe_run(
                "recipe-run-1",
                "release-check",
                &other_thread_id.to_string(),
                r#"{"steps":[]}"#,
                3,
            )
            .await,
        Err(PhoenixError::Storage(_))
    ));
    assert_eq!(
        store
            .get_recipe_run("recipe-run-1")
            .await
            .unwrap()
            .unwrap()
            .recipe_name,
        "release-check"
    );
    assert!(!other
        .update_recipe_run("recipe-run-1", Some("completed"), None, None, None, true)
        .await
        .unwrap());

    store
        .update_recipe_run(
            "recipe-run-1",
            Some("completed"),
            None,
            Some("all checks passed"),
            None,
            true,
        )
        .await
        .expect("complete recipe run");
    let completed = store.get_recipe_run("recipe-run-1").await.unwrap().unwrap();
    assert_eq!(completed.output.as_deref(), Some("all checks passed"));
    assert!(completed.ended_at.is_some());
    assert!(store
        .list_resumable_recipe_runs(20)
        .await
        .unwrap()
        .is_empty());
    engine
        .remove_database(&database)
        .await
        .expect("remove isolated regression database");
}

#[cfg(test)]
mod tests {
    use phoenix_core::{MessageId, RunId, ThreadId};
    use phoenix_storage_surrealdb::{SessionMessageRow, SessionPeerRow};

    async fn isolated_repositories(
        owner: &str,
    ) -> (phoenix_storage_surrealdb::SurrealRepositories, String) {
        use phoenix_surreal_engine::{config::DatabaseSettings, SurrealConfig};
        let settings = DatabaseSettings {
            namespace: phoenix_surreal_engine::config::TEST_SURREAL_NAMESPACE.into(),
            database: format!("cross_session_{}", uuid::Uuid::new_v4().simple()),
            ..DatabaseSettings::default()
        };
        let config =
            SurrealConfig::from_settings(&settings).expect("configured external SurrealDB");
        let repositories = phoenix_storage_surrealdb::SurrealRepositories::open(&config, owner)
            .await
            .expect("open isolated external test database");
        (repositories, settings.database)
    }

    fn peer() -> SessionPeerRow {
        SessionPeerRow {
            id: "peer-worker".into(),
            session_id: "session-worker".into(),
            name: "worker".into(),
            working_directory: None,
            machine_id: "local".into(),
            mode: "default".into(),
            status: "idle".into(),
            inbox_bound: true,
            last_seen_at: String::new(),
            created_at: String::new(),
        }
    }

    fn input(thread: &str, body: &str) -> SessionMessageRow {
        SessionMessageRow {
            id: "input-one".into(),
            from_session_id: "source".into(),
            to_session_id: thread.into(),
            from_name: "source".into(),
            to_name: "worker".into(),
            body: body.into(),
            status: "delivered".into(),
            reason: None,
            sender_machine: "local".into(),
            created_at: chrono::Utc::now().to_rfc3339(),
            expires_at: None,
            read_at: None,
        }
    }

    fn transcript(thread: ThreadId, run: RunId) -> phoenix_storage_surrealdb::MessageRow {
        phoenix_storage_surrealdb::MessageRow {
            id: MessageId::new().to_string(),
            thread_id: thread.to_string(),
            run_id: Some(run.to_string()),
            role: "user".into(),
            parts: serde_json::json!([{"type":"text","text":"quoted input"}]).to_string(),
            name: Some("session_input".into()),
            tool_calls: None,
            tool_call_id: None,
            created_at: chrono::Utc::now().to_rfc3339(),
        }
    }

    async fn session(
        repositories: &phoenix_storage_surrealdb::SurrealRepositories,
    ) -> (ThreadId, RunId) {
        let thread = ThreadId::new();
        let run = RunId::new();
        repositories
            .conversations
            .create_thread(thread, None, None)
            .await
            .unwrap();
        repositories
            .runs
            .create_run_with_parent(run, thread, "request", None)
            .await
            .unwrap();
        (thread, run)
    }

    #[tokio::test]
    async fn peer_and_inbox_names_are_isolated_between_owners() {
        let (repositories, database) = isolated_repositories("alice").await;
        let alice = repositories.cross_session.clone();
        let bob = alice.scoped_to("bob");
        alice.register_session_peer(&peer()).await.unwrap();
        bob.register_session_peer(&peer()).await.unwrap();
        assert_eq!(alice.list_session_peers(false).await.unwrap().len(), 1);
        assert_eq!(bob.list_session_peers(false).await.unwrap().len(), 1);
        alice
            .insert_session_message(&input("same-session", "alice-only"))
            .await
            .unwrap();
        bob.insert_session_message(&input("same-session", "bob-only"))
            .await
            .unwrap();
        assert_eq!(
            alice
                .list_unread_session_messages("same-session")
                .await
                .unwrap()[0]
                .body,
            "alice-only"
        );
        assert_eq!(
            bob.list_unread_session_messages("same-session")
                .await
                .unwrap()[0]
                .body,
            "bob-only"
        );
        alice.unregister_session_peer("worker").await.unwrap();
        assert!(alice.list_session_peers(false).await.unwrap().is_empty());
        assert_eq!(bob.list_session_peers(false).await.unwrap().len(), 1);
        repositories
            .engine
            .remove_database(&database)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn a_transport_read_flag_is_not_a_transcript_receipt() {
        let (repositories, database) =
            isolated_repositories(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE).await;
        let inbox = repositories.cross_session;
        inbox
            .insert_session_message(&input("worker", "context"))
            .await
            .unwrap();
        assert!(inbox.mark_session_message_read("input-one").await.unwrap());
        assert!(inbox
            .session_input_receipt("input-one")
            .await
            .unwrap()
            .is_none());
        repositories
            .engine
            .remove_database(&database)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn transcript_and_consumption_commit_once_as_one_transaction() {
        let (repositories, database) =
            isolated_repositories(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE).await;
        let (thread, run) = session(&repositories).await;
        let row = transcript(thread, run);
        let inbox = repositories.cross_session.clone();
        inbox
            .insert_session_message(&input(&thread.to_string(), "context"))
            .await
            .unwrap();
        assert!(inbox
            .consume_session_message_into_history("input-one", &row)
            .await
            .unwrap());
        let receipt = inbox
            .session_input_receipt("input-one")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(receipt.message_id, row.id);
        assert_eq!(receipt.run_id, run.to_string());
        assert!(inbox
            .list_unread_session_messages(&thread.to_string())
            .await
            .unwrap()
            .is_empty());
        assert!(!inbox
            .consume_session_message_into_history("input-one", &transcript(thread, run))
            .await
            .unwrap());
        assert_eq!(
            repositories
                .conversations
                .list_messages(thread, 10)
                .await
                .unwrap()
                .len(),
            1
        );
        repositories
            .engine
            .remove_database(&database)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn a_failed_transcript_insert_never_marks_an_input_taken() {
        let (repositories, database) =
            isolated_repositories(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE).await;
        let (thread, run) = session(&repositories).await;
        let row = transcript(thread, run);
        repositories
            .conversations
            .insert_message(&row)
            .await
            .unwrap();
        let inbox = repositories.cross_session.clone();
        inbox
            .insert_session_message(&input(&thread.to_string(), "context"))
            .await
            .unwrap();
        assert!(inbox
            .consume_session_message_into_history("input-one", &row)
            .await
            .is_err());
        assert_eq!(
            inbox
                .list_unread_session_messages(&thread.to_string())
                .await
                .unwrap()
                .len(),
            1
        );
        assert!(inbox
            .session_input_receipt("input-one")
            .await
            .unwrap()
            .is_none());
        assert!(inbox
            .consume_session_message_into_history("input-one", &transcript(thread, run))
            .await
            .unwrap());
        repositories
            .engine
            .remove_database(&database)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn foreign_run_or_invalid_transcript_cannot_consume_an_input() {
        let (repositories, database) = isolated_repositories("alice").await;
        let (alice_thread, _) = session(&repositories).await;
        let bob_repositories = repositories.scoped_to("bob");
        let (_, bob_run) = session(&bob_repositories).await;
        let inbox = repositories.cross_session.clone();
        inbox
            .insert_session_message(&input(&alice_thread.to_string(), "context"))
            .await
            .unwrap();
        assert!(inbox
            .consume_session_message_into_history("input-one", &transcript(alice_thread, bob_run))
            .await
            .is_err());
        assert_eq!(
            inbox
                .list_unread_session_messages(&alice_thread.to_string())
                .await
                .unwrap()
                .len(),
            1
        );
        let (_, own_run) = session(&repositories).await;
        let mut malformed = transcript(alice_thread, own_run);
        malformed.name = None;
        assert!(inbox
            .consume_session_message_into_history("input-one", &malformed)
            .await
            .is_err());
        assert!(inbox
            .session_input_receipt("input-one")
            .await
            .unwrap()
            .is_none());
        repositories
            .engine
            .remove_database(&database)
            .await
            .unwrap();
    }
}
