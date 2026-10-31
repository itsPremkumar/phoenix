// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-harness\src\benchmarks.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_jobbench_tasks_are_discovered() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("dataset").join("main");
        let task = root.join("office").join("writer").join("task_folder");
        std::fs::create_dir_all(&task).unwrap();
        std::fs::write(task.join("TASK_INSTRUCTIONS.txt"), "do the thing").unwrap();
        let tasks = discover_jobbench(root).unwrap();
        assert_eq!(
            tasks.get("office/writer").map(String::as_str),
            Some("office")
        );
    }

    #[test]
    fn the_lab_tasks_are_discovered() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tasks");
        let task = root.join("practice").join("case-1");
        std::fs::create_dir_all(&task).unwrap();
        std::fs::write(task.join("task.json"), "{}").unwrap();
        let tasks = discover_lab(root).unwrap();
        assert_eq!(
            tasks.get("practice/case-1").map(String::as_str),
            Some("practice")
        );
    }

    #[test]
    fn the_workbuddy_tasks_need_their_category_and_instructions() {
        let dir = tempfile::tempdir().unwrap();
        let tasks_root = dir
            .path()
            .join("datasets")
            .join("wb-bench-office-v1.0")
            .join("tasks")
            .join("case-1");
        std::fs::create_dir_all(&tasks_root).unwrap();
        std::fs::write(
            tasks_root.join("task.toml"),
            "[metadata]\ncategory = \"writer\"\n",
        )
        .unwrap();
        // The instructions are missing, so the task is refused.
        assert!(discover_workbuddy(dir.path().to_path_buf(), "office").is_err());
        std::fs::write(tasks_root.join("instruction.md"), "do the thing").unwrap();
        let tasks = discover_workbuddy(dir.path().to_path_buf(), "office").unwrap();
        assert_eq!(tasks.get("case-1").map(String::as_str), Some("writer"));
    }

    #[test]
    fn a_split_is_applied_and_checked() {
        let mut tasks = BTreeMap::new();
        tasks.insert("a/1".to_string(), "a".to_string());
        tasks.insert("a/2".to_string(), "a".to_string());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("split.json");
        std::fs::write(
            &path,
            r#"{"benchmark":"jb","train":["a/1"],"test":["a/2"]}"#,
        )
        .unwrap();
        assert_eq!(
            select(&tasks, "train", Some(&path), "jb").unwrap(),
            vec!["a/1".to_string()]
        );
        assert_eq!(
            select(&tasks, "all", Some(&path), "jb").unwrap(),
            vec!["a/1".to_string(), "a/2".to_string()]
        );
        // The wrong benchmark is refused.
        assert!(select(&tasks, "all", Some(&path), "lab").is_err());
        // An unknown split without a file is refused.
        assert!(select(&tasks, "train", None, "jb").is_err());
    }

    #[test]
    fn an_overlapping_split_is_refused() {
        let mut tasks = BTreeMap::new();
        tasks.insert("a/1".to_string(), "a".to_string());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("split.json");
        std::fs::write(
            &path,
            r#"{"benchmark":"jb","train":["a/1"],"test":["a/1"]}"#,
        )
        .unwrap();
        assert!(select(&tasks, "all", Some(&path), "jb").is_err());
    }

    #[test]
    fn an_unknown_benchmark_is_refused() {
        let roots = DatasetRoots::default();
        assert!(discover("nope", None, &roots).is_err());
    }

    #[test]
    fn a_discovered_benchmark_becomes_a_runnable_task_set() {
        let dir = tempfile::tempdir().unwrap();
        let roots = DatasetRoots {
            jobbench: dir.path().join("jb").join("dataset").join("main"),
            lab: dir.path().join("lab").join("tasks"),
            workbuddy: dir.path().join("wb"),
        };
        let task = roots
            .jobbench
            .join("office")
            .join("writer")
            .join("task_folder");
        std::fs::create_dir_all(&task).unwrap();
        std::fs::write(task.join("TASK_INSTRUCTIONS.txt"), "review the contract").unwrap();

        let set = to_task_set("jb", None, &roots).unwrap();
        assert_eq!(set.tasks.len(), 1);
        assert_eq!(set.tasks[0].id, "office/writer");
        assert_eq!(set.tasks[0].domain, "office");
        assert_eq!(set.tasks[0].prompt, "review the contract");
        assert!(set.tasks[0].source.is_some());
    }

    #[test]
    fn a_lab_task_becomes_a_runnable_task_set() {
        let dir = tempfile::tempdir().unwrap();
        let roots = DatasetRoots {
            jobbench: dir.path().join("jb"),
            lab: dir.path().join("lab").join("tasks"),
            workbuddy: dir.path().join("wb"),
        };
        let task = roots.lab.join("practice").join("case-1");
        std::fs::create_dir_all(&task).unwrap();
        std::fs::write(
            task.join("task.json"),
            r#"{"prompt":"write the memo","other":"ignored"}"#,
        )
        .unwrap();
        let set = to_task_set("lab", None, &roots).unwrap();
        assert_eq!(set.tasks.len(), 1);
        assert_eq!(set.tasks[0].prompt, "write the memo");
    }
