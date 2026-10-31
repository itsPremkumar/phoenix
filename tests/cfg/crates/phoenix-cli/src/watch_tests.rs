// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cli\src\watch.rs
// original inline module name: tests

    use super::*;
    use std::fs;

    #[test]
    fn a_snapshot_reports_new_changed_and_removed_files() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        fs::write(&file, "one").unwrap();
        let first = Snapshot::capture(dir.path());
        assert_eq!(first.entries.len(), 1);

        // Nothing changed yet.
        assert!(first.changes_since(&first).is_empty());

        // A new file is a change.
        fs::write(dir.path().join("b.txt"), "two").unwrap();
        let second = Snapshot::capture(dir.path());
        let changes = second.changes_since(&first);
        assert_eq!(changes.len(), 1);
        assert!(changes[0].ends_with("b.txt"));

        // A removed file is a change too.
        fs::remove_file(&file).unwrap();
        let third = Snapshot::capture(dir.path());
        let changes = third.changes_since(&second);
        assert_eq!(changes.len(), 1);
        assert!(changes[0].ends_with("a.txt"));
    }

    #[test]
    fn the_watcher_skips_the_build_directories() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("target/debug")).unwrap();
        fs::write(dir.path().join("target/debug/artifact.bin"), "noise").unwrap();
        fs::write(dir.path().join("keep.txt"), "keep").unwrap();
        let snapshot = Snapshot::capture(dir.path());
        assert_eq!(snapshot.entries.len(), 1);
    }
