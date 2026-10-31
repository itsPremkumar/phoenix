// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-skills\src\library.rs
// original inline module name: tests

    use super::*;

    fn skill(name: &str, body: &str) -> String {
        format!("---\nname: {name}\ndescription: Test skill\n---\n\n{body}\n")
    }

    #[test]
    fn create_update_checks_version_and_tracks_usage() {
        let temp = tempfile::tempdir().unwrap();
        let library = SkillLibrary::new(temp.path(), None);
        let created = library
            .create("sample", &skill("sample", "first"), false)
            .unwrap();
        assert!(created.agent_created);
        assert_eq!(created.use_count, 0);
        assert!(matches!(
            library.update("sample", &skill("sample", "second"), "wrong"),
            Err(LibraryError::StaleVersion)
        ));
        let updated = library
            .update("sample", &skill("sample", "second"), &created.sha256)
            .unwrap();
        assert_ne!(updated.sha256, created.sha256);
        library.record_use("sample").unwrap();
        let used = library.list().unwrap().remove(0);
        assert_eq!(used.use_count, 1);
        assert!(used.last_used.is_some());
    }

    #[test]
    fn pin_archive_restore_and_stale_curation_respect_ownership() {
        let temp = tempfile::tempdir().unwrap();
        let library = SkillLibrary::new(temp.path(), None);
        library
            .create("managed", &skill("managed", "instructions"), false)
            .unwrap();
        library.set_pinned("managed", true).unwrap();
        assert!(matches!(
            library.archive("managed"),
            Err(LibraryError::Pinned(_))
        ));
        library.set_pinned("managed", false).unwrap();

        // A manually installed skill is not eligible for curation until adopted.
        let manual = temp.path().join("manual");
        fs::create_dir_all(&manual).unwrap();
        fs::write(manual.join("SKILL.md"), skill("manual", "instructions")).unwrap();
        let future = Utc::now() + Duration::days(400);
        let archived = library.archive_stale(Duration::days(180), future).unwrap();
        assert_eq!(archived.len(), 1);
        assert_eq!(archived[0].0, "managed");
        assert_eq!(library.restore(&archived[0].1).unwrap(), "managed");
        assert!(library
            .list()
            .unwrap()
            .iter()
            .any(|s| s.name == "manual" && !s.agent_created));
        library.adopt("manual").unwrap();
        assert!(library.archive("manual").is_ok());
    }

    #[test]
    fn pending_skill_changes_require_explicit_approval_or_can_be_rejected() {
        let temp = tempfile::tempdir().unwrap();
        let library = SkillLibrary::new(temp.path(), None);
        let proposal = library
            .stage_create(
                "proposed",
                &skill("proposed", "safe instructions"),
                false,
                "observed repeated workflow",
            )
            .unwrap();
        assert_eq!(library.pending().unwrap().len(), 1);
        assert!(!temp.path().join("proposed/SKILL.md").exists());
        let approved = library.approve_pending(&proposal.id).unwrap();
        assert_eq!(approved.name, "proposed");
        assert!(library.pending().unwrap().is_empty());

        let rejected = library
            .stage_create(
                "discarded",
                &skill("discarded", "instructions"),
                false,
                "low confidence",
            )
            .unwrap();
        library.reject_pending(&rejected.id).unwrap();
        assert!(library.pending().unwrap().is_empty());
        assert!(!temp.path().join("discarded/SKILL.md").exists());
    }
