// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-learning\src\curator.rs
// original inline module name: tests

    use super::*;
    use std::fs;

    fn make_skill(root: &Path, name: &str, body: &str) {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: a test skill\n---\n{body}\n"),
        )
        .unwrap();
    }

    fn library(root: &Path) -> SkillLibrary {
        SkillLibrary::new(root.to_path_buf(), None)
    }

    #[test]
    fn an_agent_created_skill_is_archived_after_the_threshold() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("skills");
        fs::create_dir_all(&root).unwrap();
        let library = library(&root);
        library
            .create(
                "old",
                "---\nname: old\ndescription: a test skill\n---\nsteps\n",
                false,
            )
            .unwrap();
        // The archive threshold is already past, so the skill is eligible at once.
        let now = Utc::now();
        let curator = Curator::new(
            library,
            CuratorConfig {
                stale_after_days: 1,
                archive_after_days: 0,
                ..Default::default()
            },
        );
        let report = curator.run(now).unwrap();
        assert_eq!(report.archived.len(), 1);
        assert_eq!(report.archived[0].0, "old");
        assert!(report.changed);
    }

    #[test]
    fn a_pinned_skill_is_never_archived() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("skills");
        fs::create_dir_all(&root).unwrap();
        let library = library(&root);
        library
            .create(
                "pinned",
                "---\nname: pinned\ndescription: a test skill\n---\nsteps\n",
                false,
            )
            .unwrap();
        library.set_pinned("pinned", true).unwrap();
        let curator = Curator::new(
            library,
            CuratorConfig {
                archive_after_days: 0,
                ..Default::default()
            },
        );
        let report = curator.run(Utc::now()).unwrap();
        assert!(report.archived.is_empty());
        assert!(report.skipped_pinned.contains(&"pinned".to_string()));
    }

    #[test]
    fn a_hand_written_skill_is_never_archived() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("skills");
        fs::create_dir_all(&root).unwrap();
        make_skill(&root, "handwritten", "steps");
        let curator = Curator::new(
            library(&root),
            CuratorConfig {
                archive_after_days: 0,
                ..Default::default()
            },
        );
        let report = curator.run(Utc::now()).unwrap();
        assert!(report.archived.is_empty());
        assert!(report
            .skipped_not_agent_created
            .contains(&"handwritten".to_string()));
    }

    #[test]
    fn a_fresh_skill_is_stale_but_not_archived() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("skills");
        fs::create_dir_all(&root).unwrap();
        let library = library(&root);
        library
            .create(
                "fresh",
                "---\nname: fresh\ndescription: a test skill\n---\nsteps\n",
                false,
            )
            .unwrap();
        let curator = Curator::new(
            library,
            CuratorConfig {
                stale_after_days: 0,
                archive_after_days: 365,
                ..Default::default()
            },
        );
        let report = curator.run(Utc::now()).unwrap();
        assert!(report.archived.is_empty());
        assert!(report.staled.contains(&"fresh".to_string()));
    }

    #[test]
    fn a_run_records_its_time_and_is_not_due_again_immediately() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("skills");
        fs::create_dir_all(&root).unwrap();
        let curator = Curator::new(
            library(&root),
            CuratorConfig {
                interval_hours: 24,
                ..Default::default()
            },
        );
        assert!(curator.is_due(Utc::now()));
        curator.run(Utc::now()).unwrap();
        assert!(!curator.is_due(Utc::now()));
        assert!(curator.is_due(Utc::now() + Duration::hours(25)));
    }

    #[test]
    fn a_backup_is_taken_and_can_be_restored() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("skills");
        fs::create_dir_all(&root).unwrap();
        let library = library(&root);
        library
            .create(
                "kept",
                "---\nname: kept\ndescription: a test skill\n---\noriginal\n",
                false,
            )
            .unwrap();
        let curator = Curator::new(
            library,
            CuratorConfig {
                archive_after_days: 0,
                ..Default::default()
            },
        );
        let report = curator.run(Utc::now()).unwrap();
        let backup = report.backup.expect("a backup should have been taken");
        assert!(backup.is_dir());
        // The skill was archived, so it is not in the live library any more.
        let restored = curator.restore_from_backup(&backup, "kept").unwrap();
        assert!(restored);
        let content = fs::read_to_string(root.join("kept").join("SKILL.md")).unwrap();
        assert!(content.contains("original"));
    }

    #[test]
    fn the_ledger_records_the_archive() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("skills");
        fs::create_dir_all(&root).unwrap();
        let library = library(&root);
        library
            .create(
                "watched",
                "---\nname: watched\ndescription: a test skill\n---\nsteps\n",
                false,
            )
            .unwrap();
        let curator = Curator::new(
            library,
            CuratorConfig {
                archive_after_days: 0,
                ..Default::default()
            },
        );
        curator.run(Utc::now()).unwrap();
        let entries = SkillLedger::new(&root).entries().unwrap();
        assert!(entries
            .iter()
            .any(|entry| entry.name == "watched" && entry.action == "archive"));
    }
