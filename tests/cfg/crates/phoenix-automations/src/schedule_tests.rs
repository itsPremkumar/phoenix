// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-automations\src\schedule.rs
// original inline module name: tests

    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn a_one_shot_schedule_fires_once() {
        let schedule = Schedule::at(at("2026-03-01T09:00:00Z"));
        assert_eq!(
            schedule.next_after(at("2026-03-01T08:00:00Z")).unwrap(),
            Some(at("2026-03-01T09:00:00Z"))
        );
        assert_eq!(
            schedule.next_after(at("2026-03-01T09:00:00Z")).unwrap(),
            None
        );
    }

    #[test]
    fn an_interval_schedule_is_measured_from_its_anchor() {
        let schedule = Schedule::every(Duration::minutes(30), at("2026-03-01T00:00:00Z"));
        assert_eq!(
            schedule.next_after(at("2026-03-01T00:00:00Z")).unwrap(),
            Some(at("2026-03-01T00:30:00Z"))
        );
        assert_eq!(
            schedule.next_after(at("2026-03-01T00:45:00Z")).unwrap(),
            Some(at("2026-03-01T01:00:00Z"))
        );
    }

    #[test]
    fn an_interval_before_its_anchor_waits_for_the_anchor() {
        let schedule = Schedule::every(Duration::minutes(5), at("2026-03-01T00:00:00Z"));
        assert_eq!(
            schedule.next_after(at("2026-02-28T23:00:00Z")).unwrap(),
            Some(at("2026-03-01T00:00:00Z"))
        );
    }

    #[test]
    fn a_cron_schedule_reports_its_next_occurrence() {
        let schedule = Schedule::cron("0 7 * * *");
        assert_eq!(
            schedule.next_after(at("2026-03-01T00:00:00Z")).unwrap(),
            Some(at("2026-03-01T07:00:00Z"))
        );
    }

    #[test]
    fn out_of_range_intervals_are_refused() {
        let schedule = Schedule::Every {
            every_seconds: 0,
            anchor: "2026-03-01T00:00:00Z".into(),
        };
        assert_eq!(
            schedule.validate().unwrap_err(),
            ScheduleError::IntervalOutOfRange
        );
    }

    #[test]
    fn an_invalid_cron_expression_is_refused() {
        let schedule = Schedule::cron("not a cron");
        assert!(matches!(
            schedule.validate().unwrap_err(),
            ScheduleError::Cron(CronError::FieldCount(_))
        ));
    }
