// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent\src\selfheal\repetition.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn an_ordinary_answer_is_not_repetitive() {
        let text = "The configuration sets the port to 8181 and binds to 127.0.0.1. \
                    The database lives in phoenix.db next to the configuration file. \
                    Memory is pruned at startup according to the retention setting.";
        assert!(TextRepetitionDetector::repetition_ratio(text) < 0.6);
    }

    #[test]
    fn a_looping_answer_is_detected() {
        let text = "I will now read the file and report its contents. ".repeat(20);
        assert!(TextRepetitionDetector::repetition_ratio(&text) > 0.6);
        let detector = TextRepetitionDetector::default();
        let context = SelfHealContext::text_only(&text, 0);
        match detector.inspect(&context) {
            Some(SelfHealAction::Retry { reason, .. }) => {
                assert!(reason.contains("repeated"));
            }
            other => panic!("expected a retry, got {other:?}"),
        }
