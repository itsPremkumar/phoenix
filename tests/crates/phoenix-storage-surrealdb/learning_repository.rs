use phoenix_storage_surrealdb::{FeedbackKind, StoredBelief, StoredDecision};
use phoenix_storage_surrealdb::SurrealRepositories;

#[tokio::test]
async fn learning_feedback_decisions_and_beliefs_persist_and_update() {
    let repositories = SurrealRepositories::open_isolated("learning-test")
        .await
        .unwrap();

    let first = repositories
        .learning
        .record_feedback(phoenix_storage_surrealdb::FeedbackSubmission {
            kind: FeedbackKind::ToolExec,
            tool: Some("search"),
            success: Some(false),
            error_kind: Some("timeout"),
            message: Some("request timed out"),
            run_id: None,
            thread_id: None,
            digest: None,
        })
        .await
        .unwrap();
    assert_eq!(first.kind, "tool_exec");
    assert_eq!(
        repositories
            .learning
            .list_feedback(Some("tool_exec"), 10)
            .await
            .unwrap()
            .len(),
        1
    );
    let stats = repositories.learning.feedback_stats(30).await.unwrap();
    assert_eq!(stats.tool_executions, 1);
    assert_eq!(stats.tool_failures, 1);
    for _ in 0..4 {
        repositories
            .learning
            .record_feedback(phoenix_storage_surrealdb::FeedbackSubmission {
                kind: FeedbackKind::ToolExec,
                tool: Some("search"),
                success: Some(false),
                error_kind: None,
                message: None,
                run_id: None,
                thread_id: None,
                digest: None,
            })
            .await
            .unwrap();
    }
    let opportunities = repositories
        .learning
        .feedback_opportunities(30)
        .await
        .unwrap();
    assert!(opportunities
        .iter()
        .any(|item| item.kind == "tool_failure_rate" && item.subject == "search"));

    let decision = StoredDecision {
        digest: "digest-a".into(),
        tool: "search".into(),
        canonical: "query".into(),
        output: "cached".into(),
        is_error: false,
        saved_tokens: 12,
        recorded_at: "2026-10-24T00:00:00Z".into(),
    };
    repositories
        .learning
        .store_decision(&decision)
        .await
        .unwrap();
    repositories
        .learning
        .store_decision(&StoredDecision {
            output: "updated".into(),
            ..decision
        })
        .await
        .unwrap();
    let decisions = repositories.learning.list_decisions(10).await.unwrap();
    assert_eq!(decisions.len(), 1);
    assert_eq!(decisions[0].output, "updated");
    assert_eq!(repositories.learning.clear_decisions().await.unwrap(), 1);

    let belief = StoredBelief {
        key: "preferred_editor".into(),
        value: "vim".into(),
        confidence: "verified".into(),
        origin: "user".into(),
        recorded_at: "2026-10-24T00:00:00Z".into(),
        last_verified: "2026-10-24T00:00:00Z".into(),
        hits: 0,
        last_used: None,
        notes: None,
    };
    repositories.learning.store_belief(&belief).await.unwrap();
    repositories
        .learning
        .store_belief(&StoredBelief {
            value: "neovim".into(),
            origin: "later-write".into(),
            recorded_at: "2026-10-25T00:00:00Z".into(),
            ..belief
        })
        .await
        .unwrap();
    assert!(repositories
        .learning
        .touch_belief("preferred_editor")
        .await
        .unwrap());
    assert!(!repositories.learning.touch_belief("absent").await.unwrap());
    let beliefs = repositories
        .learning
        .list_stored_beliefs(Some("verified"), 10)
        .await
        .unwrap();
    assert_eq!(beliefs.len(), 1);
    assert_eq!(beliefs[0].hits, 1);
    assert_eq!(beliefs[0].value, "neovim");
    assert_eq!(beliefs[0].origin, "user");
    assert_eq!(beliefs[0].recorded_at, "2026-10-24T00:00:00Z");
    assert!(beliefs[0].last_used.is_some());
}
