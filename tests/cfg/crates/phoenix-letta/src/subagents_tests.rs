// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-letta\src\subagents.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn there_are_seven_built_ins() {
        assert_eq!(BUILT_INS.len(), 7);
        let names: Vec<&str> = BUILT_INS.iter().map(|entry| entry.name).collect();
        for expected in [
            "fork",
            "general-purpose",
            "history-analyzer",
            "init",
            "memory",
            "recall",
            "reflection",
        ] {
            assert!(names.contains(&expected), "{expected} is missing");
        }
