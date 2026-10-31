// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cli\src\automations.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn durations_accept_the_usual_units() {
        assert_eq!(parse_duration("30s").unwrap(), Duration::seconds(30));
        assert_eq!(parse_duration("20m").unwrap(), Duration::minutes(20));
        assert_eq!(parse_duration("1h").unwrap(), Duration::hours(1));
        assert_eq!(parse_duration("2d").unwrap(), Duration::days(2));
    }

    #[test]
    fn a_duration_without_a_unit_is_refused() {
        assert!(parse_duration("30").is_err());
        assert!(parse_duration("0m").is_err());
        assert!(parse_duration("5y").is_err());
    }

    #[test]
    fn a_relative_instant_is_measured_from_now() {
        let instant = parse_instant("20m").unwrap();
        let delta = instant - Utc::now();
        assert!(delta.num_seconds() > 1100 && delta.num_seconds() <= 1200);
    }
