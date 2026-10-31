// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-automations\src\job.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_new_job_is_enabled_and_owned() {
        let job = AutomationJob::new(
            "Morning brief",
            Schedule::cron("0 7 * * *"),
            Payload::AgentMessage {
                message: "Summarize the night".into(),
                model: None,
                timeout_seconds: None,
            },
            SessionTarget::Isolated,
            Some("user-1".into()),
        );
        assert!(job.enabled);
        assert!(!job.keep_after_run);
        assert_eq!(job.id.starts_with("auto_"), true);
        assert_eq!(job.owner_id.as_deref(), Some("user-1"));
    }

    #[test]
    fn payload_descriptions_stay_on_one_line() {
        let payload = Payload::SystemEvent {
            text: "first line\nsecond line".into(),
        };
        assert_eq!(payload.describe(), "system event: first line");
        assert_eq!(payload.kind(), "system_event");
    }
