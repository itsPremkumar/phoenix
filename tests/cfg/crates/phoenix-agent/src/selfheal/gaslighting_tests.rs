// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent\src\selfheal\gaslighting.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_leading_disclaimer_is_stripped() {
        let text = "I'm just an AI and I don't have access to your files.\n\nHere is what the \
                    configuration says: the port is 8181.";
        let stripped = GaslightingDetector::strip(text).expect("stripped");
        assert!(stripped.starts_with("Here is what the configuration says"));
        assert!(!stripped.contains("just an AI"));
    }

    #[test]
    fn a_disclaimer_in_the_middle_is_kept() {
        let text = "The policy says you cannot read secrets, and the tool refuses.\n\nThat is the \
                    expected behaviour.";
        assert!(GaslightingDetector::strip(text).is_none());
    }

    #[test]
    fn an_ordinary_answer_is_untouched() {
        let text = "The port is 8181.";
        assert!(GaslightingDetector::strip(text).is_none());
    }

    #[test]
    fn the_detector_reports_a_strip() {
        let detector = GaslightingDetector::new();
        let text = "I'm just an AI.\n\nThe answer is 42.";
        let context = SelfHealContext::text_only(text, 0);
        match detector.inspect(&context) {
            Some(SelfHealAction::Strip { reason }) => {
                assert!(reason.contains("disclaimer"));
            }
            other => panic!("expected a strip, got {other:?}"),
        }
