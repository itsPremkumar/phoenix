// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-graphrag\src\temporal.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn years_are_found_with_boundaries() {
        assert_eq!(year_hint("released in 2024 and 2025"), Some(2024));
        assert_eq!(year_hint("v15000 is not a year"), None);
        assert_eq!(year_hint("between 1999 and 2001"), Some(1999));
        assert_eq!(year_hint("no years here"), None);
    }

    #[test]
    fn year_datetimes_parse() {
        let stamp = datetime_from_year(2024).expect("parses");
        assert!(stamp.to_string().starts_with("2024-01-01"));
    }
