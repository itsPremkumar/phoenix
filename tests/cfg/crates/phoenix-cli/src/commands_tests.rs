// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cli\src\commands.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn every_command_is_in_exactly_one_category() {
        let mut seen = std::collections::BTreeSet::new();
        for command in COMMANDS {
            assert!(
                seen.insert(command.name),
                "{} is listed twice",
                command.name
            );
        }
        assert_eq!(seen.len(), COMMANDS.len());
