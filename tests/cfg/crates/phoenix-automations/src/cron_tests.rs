// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-automations\src\cron.rs
// original inline module name: tests

    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .expect("a valid timestamp")
            .with_timezone(&Utc)
    }

    #[test]
    fn every_minute_matches_each_minute() {
        let expr = CronExpr::parse("* * * * *").unwrap();
        assert!(expr.matches(at("2026-03-01T00:00:00Z")));
        assert!(expr.matches(at("2026-03-01T13:37:00Z")));
        assert_eq!(
            expr.next_after(at("2026-03-01T00:00:00Z")),
            Some(at("2026-03-01T00:01:00Z"))
        );
    }

    #[test]
    fn daily_at_a_fixed_hour() {
        let expr = CronExpr::parse("0 7 * * *").unwrap();
        assert_eq!(
            expr.next_after(at("2026-03-01T00:00:00Z")),
            Some(at("2026-03-01T07:00:00Z"))
        );
        assert_eq!(
            expr.next_after(at("2026-03-01T07:00:00Z")),
            Some(at("2026-03-02T07:00:00Z"))
        );
    }

    #[test]
    fn step_values_restrict_the_field() {
        let expr = CronExpr::parse("*/15 * * * *").unwrap();
        assert_eq!(
            expr.next_after(at("2026-03-01T00:00:00Z")),
            Some(at("2026-03-01T00:15:00Z"))
        );
        assert_eq!(
            expr.next_after(at("2026-03-01T00:15:00Z")),
            Some(at("2026-03-01T00:30:00Z"))
        );
        assert!(!expr.matches(at("2026-03-01T00:07:00Z")));
    }

    #[test]
    fn ranges_and_lists_are_supported() {
        let expr = CronExpr::parse("0 9-11,14 * * *").unwrap();
        assert!(expr.matches(at("2026-03-01T09:00:00Z")));
        assert!(expr.matches(at("2026-03-01T11:00:00Z")));
        assert!(expr.matches(at("2026-03-01T14:00:00Z")));
        assert!(!expr.matches(at("2026-03-01T12:00:00Z")));
    }

    #[test]
    fn month_and_weekday_names_are_accepted() {
        let expr = CronExpr::parse("0 0 1 jan *").unwrap();
        assert_eq!(
            expr.next_after(at("2026-06-01T00:00:00Z")),
            Some(at("2027-01-01T00:00:00Z"))
        );
        let expr = CronExpr::parse("0 0 * * mon").unwrap();
        assert_eq!(
            expr.next_after(at("2026-03-01T00:00:00Z")),
            Some(at("2026-03-02T00:00:00Z"))
        );
    }

    #[test]
    fn day_of_month_and_day_of_week_use_or_semantics() {
        // The 15th of the month *or* any Monday.
        let expr = CronExpr::parse("0 9 15 * 1").unwrap();
        // 2026-03-02 is a Monday.
        assert_eq!(
            expr.next_after(at("2026-03-01T00:00:00Z")),
            Some(at("2026-03-02T09:00:00Z"))
        );
        // The next Monday after that is 2026-03-09, and it comes before the 15th.
        assert_eq!(
            expr.next_after(at("2026-03-02T09:00:00Z")),
            Some(at("2026-03-09T09:00:00Z"))
        );
        // The 15th matches too, even though it is a Sunday.
        assert!(expr.matches(at("2026-03-15T09:00:00Z")));
        // A Tuesday that is not the 15th matches neither field.
        assert!(!expr.matches(at("2026-03-17T09:00:00Z")));
    }

    #[test]
    fn the_plus_modifier_switches_to_and_semantics() {
        // Only Mondays that are also the 15th.
        let expr = CronExpr::parse("0 9 15 * +1").unwrap();
        // 2026-06-15 is a Monday.
        assert_eq!(
            expr.next_after(at("2026-06-01T00:00:00Z")),
            Some(at("2026-06-15T09:00:00Z"))
        );
    }

    #[test]
    fn sunday_is_accepted_as_zero_and_seven() {
        let zero = CronExpr::parse("0 0 * * 0").unwrap();
        let seven = CronExpr::parse("0 0 * * 7").unwrap();
        // 2026-03-01 is a Sunday.
        assert_eq!(
            zero.next_after(at("2026-02-28T00:00:00Z")),
            Some(at("2026-03-01T00:00:00Z"))
        );
        assert_eq!(
            seven.next_after(at("2026-02-28T00:00:00Z")),
            Some(at("2026-03-01T00:00:00Z"))
        );
    }

    #[test]
    fn a_six_field_expression_carries_seconds() {
        let expr = CronExpr::parse("30 * * * * *").unwrap();
        assert_eq!(
            expr.next_after(at("2026-03-01T00:00:00Z")),
            Some(at("2026-03-01T00:00:30Z"))
        );
        assert!(expr.matches(at("2026-03-01T05:06:30Z")));
        assert!(!expr.matches(at("2026-03-01T05:06:31Z")));
    }

    #[test]
    fn the_last_day_of_the_month_is_supported() {
        let expr = CronExpr::parse("0 0 L * *").unwrap();
        assert_eq!(
            expr.next_after(at("2026-02-01T00:00:00Z")),
            Some(at("2026-02-28T00:00:00Z"))
        );
    }

    #[test]
    fn invalid_expressions_are_refused() {
        assert!(matches!(
            CronExpr::parse("* * *").unwrap_err(),
            CronError::FieldCount(3)
        ));
        assert!(matches!(
            CronExpr::parse("60 * * * *").unwrap_err(),
            CronError::InvalidValue {
                field: "minute",
                ..
            }
        ));
        assert!(matches!(
            CronExpr::parse("5-1 * * * *").unwrap_err(),
            CronError::InvalidValue {
                field: "minute",
                ..
            }
        ));
        assert!(matches!(
            CronExpr::parse("*/0 * * * *").unwrap_err(),
            CronError::InvalidValue {
                field: "minute",
                ..
            }
        ));
        assert!(matches!(
            CronExpr::parse("nonsense * * * *").unwrap_err(),
            CronError::InvalidValue {
                field: "minute",
                ..
            }
        ));
    }

    #[test]
    fn an_unreachable_expression_returns_none() {
        // 30 February never happens.
        let expr = CronExpr::parse("0 0 30 2 *").unwrap();
        assert_eq!(expr.next_after(at("2026-01-01T00:00:00Z")), None);
    }

    #[test]
    fn previous_occurrence_is_the_mirror_of_next() {
        let expr = CronExpr::parse("0 7 * * *").unwrap();
        assert_eq!(
            expr.previous_at_or_before(at("2026-03-02T00:00:00Z")),
            Some(at("2026-03-01T07:00:00Z"))
        );
    }

    #[test]
    fn top_of_hour_expressions_are_recognized() {
        assert!(is_recurring_top_of_hour("0 * * * *"));
        assert!(is_recurring_top_of_hour("0 */2 * * *"));
        assert!(is_recurring_top_of_hour("0 0 * * * *"));
        assert!(!is_recurring_top_of_hour("30 * * * *"));
        assert!(!is_recurring_top_of_hour("0 9 * * *"));
        assert!(!is_recurring_top_of_hour("0 9-17 * * *"));
        assert!(!is_recurring_top_of_hour("0 * * *"));
        assert!(!is_recurring_top_of_hour("30 0 * * * *"));
    }
