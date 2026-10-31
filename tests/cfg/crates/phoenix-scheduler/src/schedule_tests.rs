// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-scheduler\src\schedule.rs
// original inline module name: tests

    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn a_duration_is_parsed() {
        assert_eq!(
            parse("30m").unwrap(),
            Schedule::Every(Duration::minutes(30))
        );
        assert_eq!(parse("2h").unwrap(), Schedule::Every(Duration::hours(2)));
        assert_eq!(parse("1d").unwrap(), Schedule::Every(Duration::days(1)));
    }

    #[test]
    fn an_every_phrase_with_an_interval_is_parsed() {
        assert_eq!(
            parse("every 2h").unwrap(),
            Schedule::Every(Duration::hours(2))
        );
    }

    #[test]
    fn an_every_phrase_with_a_weekday_and_a_time_is_parsed() {
        let schedule = parse("every monday 9am").unwrap();
        let Schedule::Cron(expr) = schedule else {
            panic!("a weekday phrase should be a cron schedule");
        };
        assert_eq!(expr.hours, vec![9]);
        assert_eq!(expr.minutes, vec![0]);
        assert_eq!(expr.days_of_week, vec![1]);
    }

    #[test]
    fn a_cron_expression_is_parsed() {
        let schedule = parse("0 9 * * *").unwrap();
        let Schedule::Cron(expr) = schedule else {
            panic!("a cron expression should be a cron schedule");
        };
        assert_eq!(expr.minutes, vec![0]);
        assert_eq!(expr.hours, vec![9]);
        assert_eq!(expr.days_of_month.len(), 31);
    }

    #[test]
    fn a_one_shot_instant_is_parsed() {
        let schedule = parse("2026-06-01T09:00:00Z").unwrap();
        assert_eq!(schedule.kind(), "once");
    }

    #[test]
    fn an_unrecognised_schedule_is_refused() {
        assert!(matches!(parse("whenever"), Err(ScheduleError::Unknown(_))));
        assert!(matches!(parse(""), Err(ScheduleError::Empty)));
    }

    #[test]
    fn a_cron_field_out_of_range_is_refused() {
        assert!(parse_cron("99 9 * * *").is_err());
        assert!(parse_cron("0 9 * *").is_err());
    }

    #[test]
    fn a_cron_list_is_parsed() {
        let expr = parse_cron("0,30 9 * * *").unwrap();
        assert_eq!(expr.minutes, vec![0, 30]);
    }

    #[test]
    fn a_duration_advances_by_its_interval() {
        let schedule = Schedule::Every(Duration::hours(2));
        let next = schedule.next_after(at("2026-01-01T00:00:00Z")).unwrap();
        assert_eq!(next, at("2026-01-01T02:00:00Z"));
    }

    #[test]
    fn a_one_shot_never_fires_twice() {
        let schedule = Schedule::Once(at("2026-01-01T00:00:00Z"));
        assert!(schedule.next_after(at("2025-12-31T00:00:00Z")).is_some());
        assert!(schedule.next_after(at("2026-01-02T00:00:00Z")).is_none());
    }

    #[test]
    fn a_daily_cron_fires_at_the_next_nine() {
        let schedule = parse("0 9 * * *").unwrap();
        let next = schedule.next_after(at("2026-01-01T10:00:00Z")).unwrap();
        assert_eq!(next, at("2026-01-02T09:00:00Z"));
    }

    #[test]
    fn a_cron_does_not_fire_in_the_same_minute() {
        let schedule = parse("0 9 * * *").unwrap();
        // 09:00:30 must not fire at 09:00 again.
        let next = schedule.next_after(at("2026-01-01T09:00:30Z")).unwrap();
        assert_eq!(next, at("2026-01-02T09:00:00Z"));
    }

    #[test]
    fn a_weekly_cron_fires_on_the_named_weekday() {
        let schedule = parse("0 9 * * 1").unwrap();
        // 2026-01-01 is a Thursday; the next Monday is the 5th.
        let next = schedule.next_after(at("2026-01-01T00:00:00Z")).unwrap();
        assert_eq!(next, at("2026-01-05T09:00:00Z"));
    }

    #[test]
    fn a_clock_time_is_parsed_in_several_shapes() {
        assert_eq!(
            parse_clock_time("9am"),
            Some(ClockTime { hour: 9, minute: 0 })
        );
        assert_eq!(
            parse_clock_time("09:30"),
            Some(ClockTime {
                hour: 9,
                minute: 30
            })
        );
        assert_eq!(
            parse_clock_time("9:30pm"),
            Some(ClockTime {
                hour: 21,
                minute: 30
            })
        );
        assert_eq!(
            parse_clock_time("12:00am"),
            Some(ClockTime { hour: 0, minute: 0 })
        );
        assert_eq!(parse_clock_time("25:00"), None);
    }

    #[test]
    fn the_stored_form_round_trips_the_interval() {
        let schedule = Schedule::Every(Duration::minutes(30));
        let stored = schedule.to_stored("30m");
        assert_eq!(stored.kind, "every");
        assert_eq!(stored.interval_seconds, Some(1_800));
    }
