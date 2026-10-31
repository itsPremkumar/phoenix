// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-harness\src\benchmark.rs
// original inline module name: tests

    use super::*;
    #[test]
    fn a_task_file_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tasks.json");
        let set = FileTaskSet {
            tasks: vec![FileTask {
                id: "legal/task-1".to_string(),
                domain: "legal".to_string(),
                prompt: "Review the contract.".to_string(),
                source: None,
                criteria: Vec::new(),
            }],
        };
        set.save(&path).unwrap();
        let loaded = FileTaskSet::load(&path).unwrap();
        assert_eq!(loaded.tasks.len(), 1);
        assert_eq!(loaded.tasks[0].domain, "legal");
