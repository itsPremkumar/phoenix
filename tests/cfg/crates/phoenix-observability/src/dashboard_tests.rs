// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-observability\src\dashboard.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_bug_session_is_classified_as_a_bug_fix() {
        let classification = classify("there is a crash in the parser, the error is a panic");
        assert_eq!(classification.category, SessionCategory::BugFix);
        assert!(classification.confidence > 0.0);
        assert!(!classification.matched.is_empty());
    }

    #[test]
    fn a_test_session_is_classified_as_testing() {
        let classification = classify("add a unit test for the parser and check the coverage");
        assert_eq!(classification.category, SessionCategory::Testing);
    }

    #[test]
    fn a_session_with_no_signal_is_other() {
        let classification = classify("hello");
        assert_eq!(classification.category, SessionCategory::Other);
        assert_eq!(classification.confidence, 0.0);
    }

    #[test]
    fn the_classification_is_deterministic() {
        let text = "fix the bug and add a test";
        assert_eq!(classify(text), classify(text));
    }

    #[test]
    fn the_periods_parse_and_have_a_start() {
        assert_eq!(UsagePeriod::parse("week"), Some(UsagePeriod::Week));
        assert_eq!(UsagePeriod::parse("nonsense"), None);
        let now = Utc::now();
        assert!(UsagePeriod::AllTime.start(now).is_none());
        assert!(UsagePeriod::Today.start(now).is_some());
    }

    #[test]
    fn the_cache_efficiency_is_a_share() {
        assert!((cache_efficiency(100, 25) - 0.25).abs() < f64::EPSILON);
        assert_eq!(cache_efficiency(0, 0), 0.0);
        assert_eq!(cache_efficiency(100, 200), 1.0);
    }
