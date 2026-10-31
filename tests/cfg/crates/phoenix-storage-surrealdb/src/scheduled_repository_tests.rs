// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-storage-surrealdb\src\scheduled_repository.rs
// original inline module name: tests

    use super::*;

    fn job(id: &str, kind: &str, next_run_at: &str) -> NewScheduledJob {
        NewScheduledJob {
            id: id.to_string(),
            name: format!("job {id}"),
            prompt: "run the scheduled task".to_string(),
            schedule: if kind == "once" {
                "at 2026-01-01T09:00:00Z".to_string()
            } else {
                "every 60 seconds".to_string()
            },
            schedule_kind: kind.to_string(),
            schedule_interval_seconds: (kind == "every").then_some(60),
            schedule_instant: None,
            schedule_cron: None,
            next_run_at: next_run_at.to_string(),
            model: None,
            provider: None,
            workdir: None,
            context_from: None,
            owner_id: Some("owner-a".to_string()),
        }
