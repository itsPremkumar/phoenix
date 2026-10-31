// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\scheduler.rs
// original inline module name: tests

    use super::*;
    use phoenix_storage::NewCronJob;
    use tempfile::tempdir;

    fn settings() -> SchedulerSettings {
        SchedulerSettings {
            tick: Duration::from_millis(50),
            max_concurrency: 2,
            run_timeout: Duration::from_secs(30),
            catch_up: false,
            max_catch_up_age: Duration::from_secs(3600),
        }
    }

    #[test]
    fn the_default_settings_are_bounded() {
        let defaults = SchedulerSettings::default();
        assert!(defaults.max_concurrency >= 1);
        assert!(defaults.tick.as_secs() >= 1);
    }

    #[tokio::test]
    async fn a_job_is_due_only_after_its_next_run_time() {
        let dir = tempdir().unwrap();
        let store = Store::new(&dir.path().join("cron.db")).unwrap();
        let schedule = CronSchedule::parse("0 3 * * *", "UTC").unwrap();
        let next = schedule.next_after(Utc::now()).unwrap();
        store
            .create_cron_job(NewCronJob {
                name: "nightly".into(),
                expression: "0 3 * * *".into(),
                timezone: "UTC".into(),
                prompt: "summarise".into(),
                session_mode: "new".into(),
                next_run_at: Some(next.to_rfc3339()),
                ..NewCronJob::default()
            })
            .await
            .unwrap();

        let not_due = store.due_cron_jobs(Utc::now(), 10).await.unwrap();
        assert!(not_due.is_empty(), "the job is not due yet");
    }

    #[tokio::test]
    async fn a_past_job_is_due() {
        let dir = tempdir().unwrap();
        let store = Store::new(&dir.path().join("cron.db")).unwrap();
        store
            .create_cron_job(NewCronJob {
                name: "nightly".into(),
                expression: "0 3 * * *".into(),
                timezone: "UTC".into(),
                prompt: "summarise".into(),
                session_mode: "new".into(),
                next_run_at: Some((Utc::now() - chrono::Duration::minutes(1)).to_rfc3339()),
                ..NewCronJob::default()
            })
            .await
            .unwrap();

        let due = store.due_cron_jobs(Utc::now(), 10).await.unwrap();
        assert_eq!(due.len(), 1);
    }
