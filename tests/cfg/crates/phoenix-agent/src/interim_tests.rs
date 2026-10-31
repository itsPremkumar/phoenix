// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent\src\interim.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_plain_acknowledgement_is_recognized() {
        for text in [
            "on it",
            "On it.",
            "Sure — on it!",
            "Okay, got it.",
            "Give me a moment.",
            "pulling everything together",
            "Let me check.",
            "I'll look into it.",
        ] {
            assert!(
                is_interim_acknowledgement(text),
                "{text:?} was not recognised"
            );
        }
