use chrono::{Duration, Utc};
use phoenix_storage_surrealdb::UsageRecord;
use phoenix_storage_surrealdb::{MessageRecord, SurrealRepositories, ThreadRecord};
use surrealdb::types::{Datetime, RecordId};

#[tokio::test]
async fn dashboard_aggregates_by_period_and_keeps_owner_scoping() {
    let repositories = SurrealRepositories::open_isolated("owner-a")
        .await
        .expect("open isolated SurrealDB");
    let now = Utc::now();
    let thread_id = "dashboard-thread";
    repositories
        .core
        .create_thread(&ThreadRecord {
            id: RecordId::new("thread", thread_id),
            record_id: thread_id.into(),
            owner_id: "owner-a".into(),
            title: Some("Usage dashboard".into()),
            workspace: Some("default".into()),
            mode: "chat".into(),
            session_name: None,
            forked_from: None,
            forked_at_message_id: None,
            created_at: Datetime::from(now),
            updated_at: Datetime::from(now),
            history_seq: 0,
        })
        .await
        .expect("create thread");
    repositories
        .core
        .append_message(&MessageRecord {
            id: RecordId::new("message", "dashboard-message"),
            record_id: "dashboard-message".into(),
            owner_id: "owner-a".into(),
            thread_id: RecordId::new("thread", thread_id),
            run_id: None,
            role: "user".into(),
            parts: "Summarize my local usage".into(),
            name: None,
            tool_call_id: None,
            tool_calls: None,
            created_at: Datetime::from(now),
        })
        .await
        .expect("append user message");

    repositories
        .usage
        .apply_provider_usage(
            &UsageRecord {
                id: "usage-owner-a".into(),
                ts: now.to_rfc3339(),
                provider: "local-provider".into(),
                model: "local-model".into(),
                run_id: None,
                input_tokens: 120,
                output_tokens: 30,
                cached: Some(20),
                reasoning: None,
                cost_micros: Some(7),
                cost_unknown: false,
                latency_ms: 45,
                ok: true,
                error_kind: None,
            },
            1,
        )
        .await
        .expect("write owner-a usage");

    repositories
        .usage
        .apply_provider_usage(
            &UsageRecord {
                id: "usage-owner-a-old".into(),
                ts: (now - Duration::days(3)).to_rfc3339(),
                provider: "old-provider".into(),
                model: "old-model".into(),
                run_id: None,
                input_tokens: 500,
                output_tokens: 200,
                cached: None,
                reasoning: None,
                cost_micros: Some(25),
                cost_unknown: false,
                latency_ms: 80,
                ok: true,
                error_kind: None,
            },
            1,
        )
        .await
        .expect("write older owner-a usage");

    repositories
        .usage
        .scoped_to("owner-b")
        .apply_provider_usage(
            &UsageRecord {
                id: "usage-owner-b".into(),
                ts: now.to_rfc3339(),
                provider: "other-provider".into(),
                model: "other-model".into(),
                run_id: None,
                input_tokens: 999,
                output_tokens: 999,
                cached: None,
                reasoning: None,
                cost_micros: Some(999),
                cost_unknown: false,
                latency_ms: 1,
                ok: true,
                error_kind: None,
            },
            1,
        )
        .await
        .expect("write owner-b usage");

    let dashboard = repositories
        .usage
        .dashboard(Some(now - Duration::days(1)), 50)
        .await
        .expect("read owner-a dashboard");

    assert_eq!(dashboard.by_model.len(), 1);
    assert_eq!(dashboard.by_model[0].provider, "local-provider");
    assert_eq!(dashboard.by_model[0].requests, 1);
    assert_eq!(dashboard.by_model[0].input_tokens, 120);
    assert_eq!(dashboard.by_model[0].cached_input_tokens, 20);
    assert_eq!(dashboard.by_day.len(), 1);
    assert_eq!(dashboard.by_day[0].requests, 1);
    assert_eq!(dashboard.sessions.len(), 1);
    assert_eq!(dashboard.sessions[0].thread_id, thread_id);
    assert_eq!(dashboard.sessions[0].input_tokens, 0);
    assert_eq!(dashboard.sessions[0].text, "Summarize my local usage");
}
