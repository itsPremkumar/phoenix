// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cron\src\lib.rs
// original inline module name: tests

    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .expect("valid timestamp")
            .with_timezone(&Utc)
    }

    fn sched(expr: &str, tz: &str) -> CronSchedule {
        CronSchedule::parse(expr, tz).unwrap_or_else(|e| panic!("parse {expr:?}: {e}"))
    }

    #[test]
    fn a_daily_schedule_fires_at_the_same_local_time_across_a_dst_change() {
        // 2026-03-08 is the US spring-forward. 09:00 America/New_York is 14:00 UTC in
        // winter and 13:00 UTC in summer; the local time must not drift.
        let schedule = sched("0 9 * * *", "America/New_York");
        let before = at("2026-03-07T12:00:00Z");
        let after = at("2026-03-09T12:00:00Z");
        let first = schedule.next_after(before).expect("a fire time");
        let second = schedule.next_after(after).expect("a fire time");

        assert_eq!(first, at("2026-03-07T14:00:00Z"));
        assert_eq!(second, at("2026-03-09T13:00:00Z"));

        // Both are 09:00 in the job's own timezone.
        for instant in [first, second] {
            let local = instant.with_timezone(&schedule.timezone());
            assert_eq!(local.hour(), 9);
            assert_eq!(local.minute(), 0);
        }
    }

    #[test]
    fn a_schedule_fires_once_across_the_fall_back_overlap() {
        // 2026-11-01 is the US fall-back. 01:30 local happens twice; the schedule must
        // fire once, at the earlier instant.
        let schedule = sched("30 1 * * *", "America/New_York");
        let next = schedule
            .next_after(at("2026-11-01T00:00:00Z"))
            .expect("a fire time");
        assert_eq!(next, at("2026-11-01T05:30:00Z"));
        let following = schedule.next_after(next).expect("a later fire time");
        assert_eq!(following, at("2026-11-02T06:30:00Z"));
    }

    #[test]
    fn a_local_time_inside_the_spring_forward_gap_does_not_fire_that_day() {
        // 02:30 does not exist on 2026-03-08 in America/New_York.
        let schedule = sched("30 2 * * *", "America/New_York");
        let next = schedule
            .next_after(at("2026-03-07T12:00:00Z"))
            .expect("a fire time");
        assert_eq!(next, at("2026-03-09T06:30:00Z"));
    }

    #[test]
    fn day_of_week_one_is_sunday_and_seven_is_saturday() {
        let sunday = sched("0 3 * * 1", "UTC");
        let saturday = sched("0 3 * * 7", "UTC");
        // 2026-10-04 is a Sunday; 2026-10-03 is a Saturday.
        assert_eq!(
            sunday.next_after(at("2026-10-01T00:00:00Z")),
            Some(at("2026-10-04T03:00:00Z"))
        );
        assert_eq!(
            saturday.next_after(at("2026-10-01T00:00:00Z")),
            Some(at("2026-10-03T03:00:00Z"))
        );
    }

    #[test]
    fn day_of_week_zero_is_rejected_rather_than_aliased() {
        let error = CronSchedule::parse("0 3 * * 0", "UTC").expect_err("zero must be rejected");
        assert!(matches!(error, CronError::OutOfRange { .. }));
    }

    #[test]
    fn a_restricted_day_of_month_and_day_of_week_are_a_union() {
        // The 13th or any Friday.
        let schedule = sched("0 0 13 * 6", "UTC");
        let mut cursor = at("2026-10-01T00:00:00Z");
        let mut fires = Vec::new();
        for _ in 0..5 {
            let next = schedule.next_after(cursor).expect("a fire time");
            fires.push(next);
            cursor = next;
        }
        // October 2026: Fridays are the 2nd, 9th, 16th, 23rd, 30th; the 13th is a Tuesday.
        assert_eq!(fires[0], at("2026-10-02T00:00:00Z"));
        assert_eq!(fires[1], at("2026-10-09T00:00:00Z"));
        assert_eq!(fires[2], at("2026-10-13T00:00:00Z"));
        assert_eq!(fires[3], at("2026-10-16T00:00:00Z"));
    }

    #[test]
    fn only_a_restricted_day_of_month_decides_when_day_of_week_is_a_star() {
        let schedule = sched("0 0 13 * *", "UTC");
        let next = schedule
            .next_after(at("2026-10-01T00:00:00Z"))
            .expect("a fire time");
        assert_eq!(next, at("2026-10-13T00:00:00Z"));
    }

    #[test]
    fn a_step_produces_the_expected_cadence() {
        let schedule = sched("*/15 * * * *", "UTC");
        let fires = schedule.next_n(at("2026-10-01T00:00:00Z"), 5);
        assert_eq!(
            fires,
            vec![
                at("2026-10-01T00:15:00Z"),
                at("2026-10-01T00:30:00Z"),
                at("2026-10-01T00:45:00Z"),
                at("2026-10-01T01:00:00Z"),
                at("2026-10-01T01:15:00Z"),
            ]
        );
    }

    #[test]
    fn a_range_with_a_step_produces_the_expected_cadence() {
        let schedule = sched("0 9-17/4 * * *", "UTC");
        let fires = schedule.next_n(at("2026-10-01T00:00:00Z"), 4);
        assert_eq!(
            fires,
            vec![
                at("2026-10-01T09:00:00Z"),
                at("2026-10-01T13:00:00Z"),
                at("2026-10-01T17:00:00Z"),
                at("2026-10-02T09:00:00Z"),
            ]
        );
    }

    #[test]
    fn weekday_and_month_names_are_accepted() {
        let schedule = sched("0 3 * * mon-fri", "UTC");
        // 2026-10-03 is a Saturday, so the next fire is Monday the 5th.
        assert_eq!(
            schedule.next_after(at("2026-10-03T00:00:00Z")),
            Some(at("2026-10-05T03:00:00Z"))
        );
        let january = CronSchedule::parse("0 0 1 jan *", "UTC").unwrap();
        assert_eq!(
            january.next_after(at("2026-10-01T00:00:00Z")),
            Some(at("2027-01-01T00:00:00Z"))
        );
    }

    #[test]
    fn a_leap_day_schedule_fires_in_leap_years_only() {
        let schedule = sched("0 0 29 2 *", "UTC");
        let next = schedule
            .next_after(at("2026-03-01T00:00:00Z"))
            .expect("a fire time");
        assert_eq!(next, at("2028-02-29T00:00:00Z"));
    }

    #[test]
    fn an_unsatisfiable_schedule_reports_no_fire_time() {
        let schedule = sched("0 0 30 2 *", "UTC");
        assert_eq!(schedule.next_after(at("2026-01-01T00:00:00Z")), None);
        let summary = summarize("0 0 30 2 *", "UTC", at("2026-01-01T00:00:00Z"), 3).unwrap();
        assert!(!summary.satisfiable);
        assert!(summary.upcoming.is_empty());
    }

    #[test]
    fn malformed_expressions_are_rejected_with_a_typed_error() {
        assert_eq!(CronSchedule::parse("", "UTC"), Err(CronError::Empty));
        assert!(matches!(
            CronSchedule::parse("* * *", "UTC"),
            Err(CronError::WrongFieldCount { found: 3 })
        ));
        assert!(matches!(
            CronSchedule::parse("99 * * * *", "UTC"),
            Err(CronError::OutOfRange { .. })
        ));
        assert!(matches!(
            CronSchedule::parse("@daily", "UTC"),
            Err(CronError::UnsupportedMacro(_))
        ));
        assert!(matches!(
            CronSchedule::parse("0 3 * * *", "Mars/Olympus"),
            Err(CronError::UnknownTimezone(_))
        ));
        assert!(matches!(
            CronSchedule::parse("0 3 * * 8", "UTC"),
            Err(CronError::OutOfRange { .. })
        ));
        assert!(matches!(
            CronSchedule::parse("0 3 * * xyz", "UTC"),
            Err(CronError::UnknownName { .. })
        ));
        assert!(matches!(
            CronSchedule::parse("0 3 * * 5-1", "UTC"),
            Err(CronError::MalformedRange { .. })
        ));
        assert!(matches!(
            CronSchedule::parse("*/0 * * * *", "UTC"),
            Err(CronError::MalformedStep { .. })
        ));
    }

    #[test]
    fn a_too_long_expression_is_rejected() {
        let long = "0 ".repeat(MAX_EXPRESSION_BYTES);
        assert_eq!(CronSchedule::parse(&long, "UTC"), Err(CronError::TooLong));
    }

    #[test]
    fn matching_agrees_with_the_next_run_computation() {
        let schedule = sched("0 3 * * *", "UTC");
        let next = schedule.next_after(at("2026-10-01T00:00:00Z")).unwrap();
        assert!(schedule.matches(next));
        assert!(!schedule.matches(next + Duration::seconds(60)));
    }

    #[test]
    fn the_upcoming_rendering_names_the_local_time() {
        let schedule = sched("0 3 * * *", "America/New_York");
        let upcoming = schedule.upcoming_local(at("2026-10-01T00:00:00Z"), 2);
        assert_eq!(upcoming.len(), 2);
        assert!(upcoming[0].contains("03:00"));
        assert!(upcoming[0].contains("EDT"));
    }

    #[test]
    fn utc_is_accepted_as_a_timezone_spelling() {
        assert_eq!(parse_timezone("UTC").unwrap(), Tz::UTC);
        assert_eq!(parse_timezone("utc").unwrap(), Tz::UTC);
        assert_eq!(parse_timezone("").unwrap(), Tz::UTC);
    }

    #[test]
    fn the_next_run_is_strictly_after_the_reference_instant() {
        let schedule = sched("0 3 * * *", "UTC");
        let exact = at("2026-10-01T03:00:00Z");
        // Firing at the exact instant already consumed, so the next one is the following day.
        assert_eq!(schedule.next_after(exact), Some(at("2026-10-02T03:00:00Z")));
    }

    #[test]
    fn a_schedule_with_a_list_of_values_fires_on_each_of_them() {
        let schedule = sched("0 3,15 * * *", "UTC");
        let fires = schedule.next_n(at("2026-10-01T00:00:00Z"), 4);
        assert_eq!(
            fires,
            vec![
                at("2026-10-01T03:00:00Z"),
                at("2026-10-01T15:00:00Z"),
                at("2026-10-02T03:00:00Z"),
                at("2026-10-02T15:00:00Z"),
            ]
        );
    }
