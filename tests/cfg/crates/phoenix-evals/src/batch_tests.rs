// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evals\src\batch.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_dataset_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prompts.jsonl");
        std::fs::write(
            &path,
            "{\"prompt\":\"one\"}\n{\"prompt\":\"two\",\"id\":\"b\"}\n",
        )
        .unwrap();
        let prompts = read_dataset(&path).unwrap();
        assert_eq!(prompts.len(), 2);
        assert_eq!(prompts[0].prompt, "one");
        assert_eq!(prompts[1].id.as_deref(), Some("b"));
    }

    #[test]
    fn a_broken_line_is_reported_with_its_number() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prompts.jsonl");
        std::fs::write(&path, "{\"prompt\":\"one\"}\nnot json\n").unwrap();
        let error = read_dataset(&path).unwrap_err();
        assert!(matches!(error, BatchError::Malformed(2, _)));
    }

    #[test]
    fn a_blank_line_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prompts.jsonl");
        std::fs::write(&path, "{\"prompt\":\"one\"}\n\n{\"prompt\":\"two\"}\n").unwrap();
        assert_eq!(read_dataset(&path).unwrap().len(), 2);
    }

    #[test]
    fn a_batch_is_written_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out").join("batch_0.jsonl");
        let trajectories = vec![build_trajectory(
            "a",
            "do it",
            vec![Turn {
                role: "assistant".into(),
                content: "done".into(),
                tool: None,
                failed: None,
            }],
            &[],
            None,
        )];
        write_batch(&path, &trajectories).unwrap();
        let contents = std::fs::read_to_string(&path).unwrap();
        assert_eq!(contents.lines().count(), 1);
        let parsed: Trajectory = serde_json::from_str(contents.lines().next().unwrap()).unwrap();
        assert_eq!(parsed.id, "a");
        assert!(parsed.ok);
    }

    #[test]
    fn the_tool_statistics_count_successes_and_failures() {
        let turns = vec![
            Turn {
                role: "assistant".into(),
                content: String::new(),
                tool: Some("fs_read".into()),
                failed: Some(false),
            },
            Turn {
                role: "assistant".into(),
                content: String::new(),
                tool: Some("fs_read".into()),
                failed: Some(true),
            },
            Turn {
                role: "assistant".into(),
                content: String::new(),
                tool: Some("fs_write".into()),
                failed: Some(false),
            },
        ];
        let stats = tool_stats(&turns, &["fs_read".into(), "fs_write".into()]);
        assert_eq!(stats["fs_read"].count, 2);
        assert_eq!(stats["fs_read"].success, 1);
        assert_eq!(stats["fs_read"].failure, 1);
        assert_eq!(stats["fs_write"].count, 1);
    }

    #[test]
    fn a_tool_the_agent_does_not_have_is_left_out() {
        // A trajectory that names a tool the agent does not have teaches the model to
        // hallucinate, so it is filtered out.
        let turns = vec![Turn {
            role: "assistant".into(),
            content: String::new(),
            tool: Some("imaginary_tool".into()),
            failed: None,
        }];
        let stats = tool_stats(&turns, &["fs_read".into()]);
        assert!(stats.is_empty());
    }

    #[test]
    fn a_failed_run_is_recorded_as_such() {
        let trajectory = build_trajectory("a", "do it", Vec::new(), &[], Some("it broke".into()));
        assert!(!trajectory.ok);
        assert_eq!(trajectory.error.as_deref(), Some("it broke"));
    }

    #[test]
    fn the_batch_path_is_derived_from_the_index() {
        let path = batch_path(Path::new("out"), 3);
        assert!(path.to_string_lossy().ends_with("batch_3.jsonl"));
    }
