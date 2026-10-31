// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-brain\src\commands.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_builtin_catalog_has_unique_names() {
        let catalog = CommandCatalog::builtin();
        let mut names: Vec<String> = catalog
            .commands
            .iter()
            .map(|command| command.name.to_ascii_lowercase())
            .collect();
        names.sort();
        let count = names.len();
        names.dedup();
        assert_eq!(names.len(), count, "built-in command names must be unique");
    }

    #[test]
    fn a_user_command_replaces_a_builtin_of_the_same_name() {
        let merged = CommandCatalog::builtin().merge(
            CommandCatalog::parse(
                "[[commands]]\nname = \"help\"\ndescription = \"my help\"\nprompt = \"do the thing\"\n",
            )
            .unwrap(),
        );
        let help = merged.find("help").expect("help");
        assert_eq!(help.description, "my help");
        assert!(!help.built_in);
    }

    #[test]
    fn a_command_is_found_by_alias() {
        let catalog = CommandCatalog::parse(
            "[[commands]]\nname = \"audit\"\ndescription = \"d\"\nprompt = \"p\"\naliases = [\"sec\"]\n",
        )
        .unwrap();
        assert!(catalog.find("sec").is_some());
        assert!(catalog.find("/audit").is_some());
        assert!(catalog.find("missing").is_none());
    }

    #[test]
    fn a_command_without_a_prompt_is_rejected() {
        let error = CommandCatalog::parse("[[commands]]\nname = \"x\"\n").unwrap_err();
        assert!(matches!(error, CommandError::MissingPrompt(_)));
    }

    #[test]
    fn a_command_with_a_path_in_its_name_is_rejected() {
        let error = CommandCatalog::parse("[[commands]]\nname = \"../evil\"\nprompt = \"p\"\n")
            .unwrap_err();
        assert!(matches!(error, CommandError::InvalidName(_)));
    }

    #[test]
    fn the_index_lists_names_and_descriptions_only() {
        let catalog = CommandCatalog::builtin();
        let index = catalog.render_index(8192);
        assert!(index.contains("/help"));
        assert!(index.contains("List the available commands"));
        assert!(!index.contains("Forget the current conversation history"));
    }

    #[test]
    fn the_index_respects_its_byte_budget() {
        let catalog = CommandCatalog::builtin();
        let index = catalog.render_index(200);
        assert!(index.len() <= 400, "the index must stay near its budget");
    }
