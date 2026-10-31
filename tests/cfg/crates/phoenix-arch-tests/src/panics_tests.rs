// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-arch-tests\src\panics.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_file_with_a_panic_is_counted() {
        let directory = tempfile::TempDir::new().unwrap();
        let path = directory.path().join("sample.rs");
        std::fs::write(
            &path,
            "fn one() { let x = None; x.unwrap(); }\nfn two() { panic!(\"no\"); }\n",
        )
        .unwrap();
        let sites = scan_file(&path, "crates/x/src/sample.rs");
        assert_eq!(sites.len(), 2);
        assert_eq!(sites[0].line, 1);
    }

    #[test]
    fn a_panic_in_a_comment_is_not_counted() {
        let directory = tempfile::TempDir::new().unwrap();
        let path = directory.path().join("sample.rs");
        std::fs::write(&path, "// x.unwrap() is fine here\nfn one() {}\n").unwrap();
        assert!(scan_file(&path, "crates/x/src/sample.rs").is_empty());
    }

    #[test]
    fn a_test_file_is_exempt() {
        assert!(is_exempt("crates/x/tests/gates.rs"));
        assert!(is_exempt("crates/x/src/foo_test.rs"));
        assert!(!is_exempt("crates/x/src/lib.rs"));
    }

    #[test]
    fn a_gained_panic_is_worse_and_a_fixed_one_is_better() {
        let baseline = PanicBaseline {
            files: BTreeMap::from([("a.rs".to_string(), 1u64), ("b.rs".to_string(), 2u64)]),
        };
        let measured = BTreeMap::from([("a.rs".to_string(), 3u64), ("b.rs".to_string(), 1u64)]);
        let found = findings(&baseline, &measured);
        assert_eq!(found.len(), 2);
        let a = found.iter().find(|entry| entry.file == "a.rs").unwrap();
        assert!(a.is_worse());
        let b = found.iter().find(|entry| entry.file == "b.rs").unwrap();
        assert!(!b.is_worse());
    }
