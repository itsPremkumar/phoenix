// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-letta\src\memfs.rs
// original inline module name: tests

    use super::*;

    fn block(label: &str, description: &str, value: &str) -> MemoryBlock {
        MemoryBlock {
            label: label.into(),
            value: value.into(),
            description: description.into(),
            limit: Some(1_000),
            read_only: false,
            version: 1,
            owner_id: "owner".into(),
            scope: "workspace".into(),
            metadata: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    #[test]
    fn a_block_projects_to_a_file_with_a_header() {
        let files = project(
            &[block("persona", "Who I am.", "I am Phoenix.")],
            Layout::RootMarker,
        );
        let persona = files
            .iter()
            .find(|file| file.path == "persona.md")
            .expect("the persona file exists");
        assert!(persona.content.starts_with("---\nname: persona\n"));
        assert!(persona.content.contains("I am Phoenix."));
    }

    #[test]
    fn the_index_is_always_present_and_never_has_a_header() {
        let files = project(
            &[block("persona", "Who I am.", "I am Phoenix.")],
            Layout::RootMarker,
        );
        let index = files
            .iter()
            .find(|file| file.path == INDEX_FILE)
            .expect("the index exists");
        assert!(!index.content.starts_with("---"));
        assert!(index.content.contains("persona"));
    }

    #[test]
    fn a_nested_block_gets_its_own_directory_index() {
        let files = project(
            &[block("reference/notes", "Project notes.", "Some notes.")],
            Layout::RootMarker,
        );
        assert!(files.iter().any(|file| file.path == "reference/MEMORY.md"));
        assert!(files.iter().any(|file| file.path == "reference/notes.md"));
    }

    #[test]
    fn a_tree_round_trips_through_the_projection() {
        let original = vec![
            block("persona", "Who I am.", "I am Phoenix."),
            block("human", "Who I work for.", "A person."),
        ];
        let files = project(&original, Layout::RootMarker);
        let (parsed, errors) = parse(&files, Layout::RootMarker);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(parsed.len(), 2);
        let persona = parsed
            .iter()
            .find(|entry| entry.label == "persona")
            .expect("the persona block survived");
        assert_eq!(persona.value, "I am Phoenix.");
        assert_eq!(persona.description, "Who I am.");
    }

    #[test]
    fn the_root_files_are_the_context_and_the_rest_is_not() {
        let files = project(
            &[
                block("persona", "Who I am.", "I am Phoenix."),
                block("reference/notes", "Project notes.", "Some notes."),
            ],
            Layout::RootMarker,
        );
        let context = context_files(&files, Layout::RootMarker);
        assert_eq!(context.len(), 1);
        assert_eq!(context[0].path, "persona.md");
    }

    #[test]
    fn a_tree_without_an_index_is_refused() {
        let files = vec![MemoryFile::new(
            "persona.md",
            "---\nname: persona\ndescription: d\n---\nbody",
        )];
        let report = validate_tree(
            &files,
            &MemoryConstraints::default(),
            Layout::RootMarker,
            true,
            None,
        );
        assert!(!report.is_ok());
        assert!(report.errors[0].contains("root memory index is required"));
    }

    #[test]
    fn a_file_over_its_limit_is_refused() {
        let mut constraints = MemoryConstraints::default();
        constraints.max_file_characters = Some(10);
        let files = vec![
            MemoryFile::new(INDEX_FILE, "# Memory\n"),
            MemoryFile::new("persona.md", "0123456789012345678901234567890"),
        ];
        let report = validate_tree(&files, &constraints, Layout::RootMarker, true, None);
        assert!(!report.is_ok());
        assert!(report.errors[0].contains("exceeds 10"));
    }

    #[test]
    fn a_read_only_file_may_not_change() {
        let mut constraints = MemoryConstraints::default();
        constraints.read_only_files = vec!["persona.md".to_string()];
        let accepted = vec![
            MemoryFile::new(INDEX_FILE, "# Memory\n"),
            MemoryFile::new("persona.md", "original"),
        ];
        let proposed = vec![
            MemoryFile::new(INDEX_FILE, "# Memory\n"),
            MemoryFile::new("persona.md", "changed"),
        ];
        let report = validate_tree(
            &proposed,
            &constraints,
            Layout::RootMarker,
            true,
            Some(&accepted),
        );
        assert!(!report.is_ok());
        assert!(report.errors[0].contains("read-only file cannot be created"));
    }

    #[test]
    fn a_read_only_file_may_not_be_removed() {
        let mut constraints = MemoryConstraints::default();
        constraints.read_only_files = vec!["persona.md".to_string()];
        let accepted = vec![
            MemoryFile::new(INDEX_FILE, "# Memory\n"),
            MemoryFile::new("persona.md", "original"),
        ];
        let proposed = vec![MemoryFile::new(INDEX_FILE, "# Memory\n")];
        let report = validate_tree(
            &proposed,
            &constraints,
            Layout::RootMarker,
            true,
            Some(&accepted),
        );
        assert!(!report.is_ok());
        assert!(report.errors[0].contains("cannot be created, changed or removed"));
    }
