use chrono::{Duration, Utc};
use phoenix_storage::{CronJobUpdate, CronRepository, NewCronJob};
use phoenix_storage_surrealdb::{SurrealCronRepository, SurrealEngine};

fn new_job(name: &str) -> NewCronJob {
    NewCronJob {
        name: name.into(),
        expression: "* * * * *".into(),
        timezone: "UTC".into(),
        prompt: "perform the scheduled work".into(),
        session_mode: "new".into(),
        next_run_at: Some((Utc::now() - Duration::minutes(1)).to_rfc3339()),
        ..NewCronJob::default()
    }
}

#[tokio::test]
async fn cron_repository_crud_due_runs_and_owner_isolation() {
    let engine = SurrealEngine::open_in_memory().await.unwrap();
    let owner_a = SurrealCronRepository::new(engine, "owner-a");
    let job = owner_a.create_cron_job(new_job("nightly")).await.unwrap();

    assert_eq!(owner_a.list_cron_jobs(10).await.unwrap().len(), 1);
    assert_eq!(
        owner_a
            .get_cron_job(&job.id)
            .await
            .unwrap()
            .as_ref()
            .unwrap()
            .owner_id
            .as_deref(),
        Some("owner-a")
    );
    assert_eq!(
        owner_a.due_cron_jobs(Utc::now(), 10).await.unwrap().len(),
        1
    );
    let updated = owner_a
        .update_cron_job(
            &job.id,
            CronJobUpdate {
                enabled: Some(false),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(!updated.enabled);
    assert!(
        owner_a
            .due_cron_jobs(Utc::now(), 10)
            .await
            .unwrap()
            .is_empty()
    );
    owner_a
        .update_cron_job(
            &job.id,
            CronJobUpdate {
                enabled: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap();

    let run = owner_a
        .record_cron_run(
            &job.id,
            None,
            Some("run-1".into()),
            "failed",
            Some("no provider"),
            None,
        )
        .await
        .unwrap();
    assert_eq!(run.status, "failed");
    let history = owner_a.list_cron_runs(&job.id, 10).await.unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].run_id.as_deref(), Some("run-1"));
    let loaded = owner_a.get_cron_job(&job.id).await.unwrap().unwrap();
    assert_eq!(loaded.run_count, 1);
    assert_eq!(loaded.last_status.as_deref(), Some("failed"));

    let owner_b = owner_a.scoped_to("owner-b");
    assert!(owner_b.list_cron_jobs(10).await.unwrap().is_empty());
    assert!(owner_b.get_cron_job(&job.id).await.unwrap().is_none());
    assert!(
        owner_b
            .list_cron_runs(&job.id, 10)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(!owner_b.delete_cron_job(&job.id).await.unwrap());
    assert!(owner_a.get_cron_job(&job.id).await.unwrap().is_some());

    assert!(owner_a.delete_cron_job(&job.id).await.unwrap());
    assert!(owner_a.get_cron_job(&job.id).await.unwrap().is_none());
    assert!(
        owner_a
            .list_cron_runs(&job.id, 10)
            .await
            .unwrap()
            .is_empty()
    );
}
