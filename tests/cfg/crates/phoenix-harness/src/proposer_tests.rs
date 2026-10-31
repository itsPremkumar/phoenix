// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-harness\src\proposer.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_fingerprint_is_stable_and_content_addressed() {
        let dir = tempfile::tempdir().unwrap();
        let first = call_fingerprint("a", "mission", "system", Some(dir.path()));
        let second = call_fingerprint("a", "mission", "system", Some(dir.path()));
        assert_eq!(first, second);
        let different = call_fingerprint("a", "mission", "system", None);
        assert_ne!(first, different);
    }

    #[test]
    fn notes_are_extracted_from_a_reply() {
        let reply = "some prose\n<notes>\nkept -> x -> because\n</notes>\nmore";
        assert_eq!(
            extract_notes(reply).as_deref(),
            Some("kept -> x -> because")
        );
        assert!(extract_notes("no notes here").is_none());
    }

    #[tokio::test]
    async fn the_offline_proposer_writes_its_tree() {
        let dir = tempfile::tempdir().unwrap();
        let context = dir.path().join("context");
        std::fs::create_dir_all(&context).unwrap();
        let proposer = OfflineProposer {
            trees: BTreeMap::from([(
                "inv".to_string(),
                HarnessTree::from([(
                    "systemprompt.md".to_string(),
                    "You are Phoenix.".to_string(),
                )]),
            )]),
            replies: BTreeMap::new(),
            default_reply: "<notes>done</notes>".to_string(),
        };
        let reply = proposer
            .call(
                "mission",
                Some(&context),
                "inv1",
                CallOptions {
                    harvest: Some("harness".to_string()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert!(reply.ok);
        let workspace = reply.workspace.unwrap();
        assert!(workspace.join("systemprompt.md").is_file());
    }
