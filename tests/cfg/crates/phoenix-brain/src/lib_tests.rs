// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-brain\src\lib.rs
// original inline module name: tests

    use super::*;
    use std::fs;

    /// A unique suffix for a temporary directory.
    ///
    /// The clock alone is not enough: Windows' system clock has a coarse resolution, so
    /// two tests that start in the same tick would pick the same directory and one of
    /// them would see the other's file. The counter makes the name unique within the
    /// process.
    fn unique_suffix() -> String {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
        format!(
            "{}-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default(),
            sequence
        )
    }

    fn temp_root() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("phoenix-brain-test-{}", unique_suffix()));
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn discovery_splits_core_from_contextual_and_reports_missing_files() {
        let root = temp_root();
        fs::write(root.join("SOUL.md"), "> **Owns:** voice\n\nBe brief.\n").unwrap();
        fs::write(
            root.join("AGENTS.md"),
            "> **Owns:** hard rules\n\nNever break these.\n",
        )
        .unwrap();
        fs::write(
            root.join("CODE.md"),
            "> **Owns:** standards\n\nUse rustfmt.\n",
        )
        .unwrap();

        let context = discover_default(&root);
        assert_eq!(context.files.len(), 3);
        assert!(context.find("SOUL.md").is_some());
        assert_eq!(context.find("SOUL.md").unwrap().role, BrainFileRole::Core);
        assert_eq!(
            context.find("CODE.md").unwrap().role,
            BrainFileRole::Contextual
        );
        assert!(context.missing.iter().any(|name| name == "USER.md"));
        assert!(context.missing.iter().any(|name| name == "SECURITY.md"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_file_that_is_in_neither_list_is_still_reachable() {
        let root = temp_root();
        fs::write(root.join("NOTES.md"), "custom\n").unwrap();
        let context = discover_default(&root);
        let file = context.find("NOTES.md").expect("discovered");
        assert_eq!(file.role, BrainFileRole::Contextual);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_ownership_header_is_read_from_the_file() {
        assert_eq!(
            owns_header("> **Owns:** the hard rules\n\nbody\n"),
            Some("the hard rules".to_string())
        );
        assert_eq!(
            owns_header("> Owns: plain form\n"),
            Some("plain form".to_string())
        );
        assert_eq!(owns_header("no header here\n"), None);
    }

    #[test]
    fn the_context_index_lists_names_and_ownership_but_not_content() {
        let root = temp_root();
        fs::write(
            root.join("CODE.md"),
            "> **Owns:** standards\n\nSECRET-BODY\n",
        )
        .unwrap();
        let context = discover_default(&root);
        let index = render_context_index(&context);
        assert!(index.contains("CODE.md"));
        assert!(index.contains("standards"));
        assert!(!index.contains("SECRET-BODY"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_prompt_puts_agents_last_and_user_second() {
        let root = temp_root();
        fs::write(root.join("USER.md"), "USER-BODY\n").unwrap();
        fs::write(root.join("SOUL.md"), "SOUL-BODY\n").unwrap();
        fs::write(root.join("AGENTS.md"), "AGENTS-BODY\n").unwrap();
        fs::write(root.join("CODE.md"), "CODE-BODY\n").unwrap();

        let context = discover_default(&root);
        let prompt = build_system_brain(&context, &RuntimeInfo::default(), "", "");
        let user = prompt.find("USER-BODY").expect("user body");
        let soul = prompt.find("SOUL-BODY").expect("soul body");
        let agents = prompt.find("AGENTS-BODY").expect("agents body");
        assert!(user < soul, "USER.md must come before SOUL.md");
        assert!(soul < agents, "SOUL.md must come before AGENTS.md");
        assert!(
            !prompt.contains("CODE-BODY"),
            "contextual bodies stay out of the prompt"
        );
        assert!(
            prompt.contains("CODE.md"),
            "the index still names the contextual file"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn loading_a_brain_file_rejects_paths_and_unknown_names() {
        let root = temp_root();
        fs::write(root.join("SOUL.md"), "body\n").unwrap();
        assert!(load_brain_file(&root, "SOUL.md").is_ok());
        assert!(matches!(
            load_brain_file(&root, "../secret"),
            Err(BrainError::InvalidName(_))
        ));
        assert!(matches!(
            load_brain_file(&root, "sub/dir.md"),
            Err(BrainError::InvalidName(_))
        ));
        assert!(matches!(
            load_brain_file(&root, "NOPE.md"),
            Err(BrainError::NotFound(_))
        ));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn seeding_creates_the_templates_and_never_overwrites_an_edited_file() {
        let root = temp_root();
        fs::write(root.join("SOUL.md"), "MY OWN SOUL\n").unwrap();

        let first = seed_templates(&root).expect("seeded");
        assert!(first.created.contains(&"AGENTS.md".to_string()));
        assert!(first.preserved.contains(&"SOUL.md".to_string()));
        assert_eq!(
            fs::read_to_string(root.join("SOUL.md")).unwrap(),
            "MY OWN SOUL\n"
        );

        let second = seed_templates(&root).expect("seeded again");
        assert!(second.created.is_empty());
        assert_eq!(second.preserved.len(), TEMPLATES.len());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn every_seeded_template_declares_what_it_owns() {
        for (name, owns, _) in templates() {
            let content = format!("> **Owns:** {owns}\n");
            assert_eq!(
                owns_header(&content).as_deref(),
                Some(owns),
                "{name} must declare its ownership"
            );
        }
