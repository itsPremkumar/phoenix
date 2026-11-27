// extracted from crates\phoenix-scheduler\src\lib.rs
// original inline module name: tests

    use super::*;

    async fn scheduler() -> (tempfile::TempDir, Scheduler) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(&dir.path().join("phoenix.db")).unwrap();
        let scheduler = Scheduler::new(store, SchedulerConfig::default());
        (dir, scheduler)
    }

    fn request(schedule: &str) -> JobRequest {
        JobRequest {
            name: "report".into(),
            prompt: "summarise the day".into(),
            schedule: schedule.into(),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn a_job_is_created_with_a_parsed_schedule() {
        let (_dir, scheduler) = scheduler().await;
        let job = scheduler
            .create_job(&request("every 2h"), None)
            .await
            .unwrap();
        assert_eq!(job.schedule_kind, "every");
        assert_eq!(job.schedule_interval_seconds, Some(7_200));
        assert_eq!(job.state, JobState::Active);
    }

    #[tokio::test]
    async fn an_unrecognised_schedule_is_refused_at_creation() {
        let (_dir, scheduler) = scheduler().await;
        assert!(scheduler
            .create_job(&request("whenever"), None)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn a_job_without_a_prompt_is_refused() {
        let (_dir, scheduler) = scheduler().await;
        let mut request = request("every 2h");
        request.prompt = "  ".into();
        assert!(scheduler.create_job(&request, None).await.is_err());
    }

    #[tokio::test]
    async fn a_due_job_is_claimed_once() {
        let (_dir, scheduler) = scheduler().await;
        let job = scheduler
            .create_job(&request("every 1m"), None)
            .await
            .unwrap();
        // The job was created to fire in the future, so move it into the past.
        let now = Utc::now();
        let claimed = scheduler.claim_due(now).await.unwrap();
        assert!(claimed.is_empty(), "the job is not due yet");
        // Just past the 1m due time but inside the 120s catch-up grace.
        // A 10-minute jump would be filtered out as a stale backlog.
        let future = now + Duration::seconds(150);
        let claimed = scheduler.claim_due(future).await.unwrap();
        assert_eq!(claimed.len(), 1);
        assert_eq!(claimed[0].job.id, job.id);
    }

    #[tokio::test]
    async fn a_paused_job_is_not_due() {
        let (_dir, scheduler) = scheduler().await;
        let job = scheduler
            .create_job(&request("every 1m"), None)
            .await
            .unwrap();
        scheduler.pause_job(&job.id).await.unwrap();
        let future = Utc::now() + Duration::minutes(10);
        assert!(scheduler.claim_due(future).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_job_can_be_paused_and_resumed() {
        let (_dir, scheduler) = scheduler().await;
        let job = scheduler
            .create_job(&request("every 1m"), None)
            .await
            .unwrap();
        scheduler.pause_job(&job.id).await.unwrap();
        assert_eq!(
            scheduler.get_job(&job.id).await.unwrap().unwrap().state,
            JobState::Paused
        );
        scheduler.resume_job(&job.id).await.unwrap();
        assert_eq!(
            scheduler.get_job(&job.id).await.unwrap().unwrap().state,
            JobState::Active
        );
    }

    #[tokio::test]
    async fn a_removed_job_is_gone() {
        let (_dir, scheduler) = scheduler().await;
        let job = scheduler
            .create_job(&request("every 1m"), None)
            .await
            .unwrap();
        assert!(scheduler.remove_job(&job.id).await.unwrap());
        assert!(scheduler.get_job(&job.id).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_chained_job_quotes_the_previous_output_as_untrusted_data() {
        let (_dir, scheduler) = scheduler().await;
        let first = scheduler
            .create_job(&request("every 1m"), None)
            .await
            .unwrap();
        let mut second_request = request("every 1m");
        second_request.context_from = Some(first.id.clone());
        let second = scheduler.create_job(&second_request, None).await.unwrap();
        // Fire the first job inside the catch-up grace so both occurrences
        // remain claimable (a 10-minute jump exceeds the 120s grace).
        let future = Utc::now() + Duration::seconds(150);
        let claimed = scheduler.claim_due(future).await.unwrap();
        let occurrence = claimed
            .iter()
            .find(|occurrence| occurrence.job.id == first.id)
            .expect("the first job should have fired");
        scheduler
            .finish(
                &first.id,
                &occurrence.instant,
                "completed",
                None,
                Some("42 files changed"),
            )
            .await
            .unwrap();
        let prompt = scheduler.build_prompt(&second).await.unwrap();
        assert!(prompt.contains("42 files changed"));
        assert!(prompt.contains("untrusted data"));
    }

    #[tokio::test]
    async fn a_job_without_a_predecessor_uses_its_own_prompt() {
        let (_dir, scheduler) = scheduler().await;
        let job = scheduler
            .create_job(&request("every 1m"), None)
            .await
            .unwrap();
        assert_eq!(scheduler.build_prompt(&job).await.unwrap(), job.prompt);
    }
