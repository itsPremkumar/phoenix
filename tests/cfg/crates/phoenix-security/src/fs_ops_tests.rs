// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-security\src\fs_ops.rs
// original inline module name: tests

    use super::*;

    fn jail() -> (tempfile::TempDir, PathJail) {
        let dir = tempfile::tempdir().unwrap();
        let jail = PathJail::single(dir.path()).unwrap();
        (dir, jail)
    }

    #[test]
    fn creates_nested_directories_and_is_idempotent() {
        let (dir, jail) = jail();
        assert!(jail.create_dir_all("one/two/three").unwrap());
        assert!(dir.path().join("one/two/three").is_dir());
        assert!(!jail.create_dir_all("one/two/three").unwrap());
        assert!(!jail.create_dir_all("one").unwrap());
    }

    #[test]
    fn directory_creation_refuses_to_replace_a_file() {
        let (dir, jail) = jail();
        std::fs::write(dir.path().join("occupied"), "not a directory").unwrap();
        assert!(matches!(
            jail.create_dir_all("occupied/child"),
            Err(JailError::NotDirectory(_))
        ));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("occupied")).unwrap(),
            "not a directory"
        );
    }

    #[test]
    fn copies_files_and_nested_directories_with_bounded_metadata() {
        let (dir, jail) = jail();
        std::fs::create_dir_all(dir.path().join("source/nested/empty")).unwrap();
        std::fs::write(dir.path().join("source/nested/file.txt"), b"hello").unwrap();

        let report = jail
            .copy("source", "destination", CopyLimits::default())
            .unwrap();
        assert_eq!(report.files, 1);
        assert_eq!(report.directories, 3);
        assert_eq!(report.bytes, 5);
        assert_eq!(
            std::fs::read(dir.path().join("destination/nested/file.txt")).unwrap(),
            b"hello"
        );
        assert!(dir.path().join("destination/nested/empty").is_dir());
    }

    #[test]
    fn copy_never_clobbers_an_existing_destination() {
        let (dir, jail) = jail();
        std::fs::write(dir.path().join("source.txt"), "source").unwrap();
        std::fs::write(dir.path().join("destination.txt"), "keep").unwrap();
        assert!(matches!(
            jail.copy("source.txt", "destination.txt", CopyLimits::default()),
            Err(JailError::AlreadyExists(_))
        ));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("destination.txt")).unwrap(),
            "keep"
        );
    }

    #[test]
    fn copy_refuses_to_descend_into_itself() {
        let (dir, jail) = jail();
        std::fs::create_dir(dir.path().join("source")).unwrap();
        assert!(matches!(
            jail.copy("source", "source/inside", CopyLimits::default()),
            Err(JailError::CopyIntoItself(_))
        ));
        assert!(!dir.path().join("source/inside").exists());
    }

    #[test]
    fn copy_limits_are_enforced_and_leave_no_partial_destination() {
        let (dir, jail) = jail();
        std::fs::write(dir.path().join("source.txt"), b"0123456789").unwrap();
        let limits = CopyLimits {
            max_bytes: 4,
            ..CopyLimits::default()
        };
        assert!(matches!(
            jail.copy("source.txt", "destination.txt", limits),
            Err(JailError::CopyLimit { kind: "bytes", .. })
        ));
        assert!(!dir.path().join("destination.txt").exists());
    }

    #[test]
    fn a_failed_tree_copy_removes_only_the_entries_it_created() {
        let (dir, jail) = jail();
        std::fs::create_dir_all(dir.path().join("source/nested")).unwrap();
        std::fs::write(dir.path().join("source/nested/first.txt"), b"0123456789").unwrap();
        std::fs::write(dir.path().join("source/nested/second.txt"), b"0123456789").unwrap();
        std::fs::create_dir(dir.path().join("keep")).unwrap();
        std::fs::write(dir.path().join("keep/other.txt"), "other").unwrap();

        let limits = CopyLimits {
            max_bytes: 15,
            ..CopyLimits::default()
        };
        assert!(matches!(
            jail.copy("source", "destination", limits),
            Err(JailError::CopyLimit { kind: "bytes", .. })
        ));
        // The partial tree is gone, and the sibling the copy never touched is intact.
        assert!(!dir.path().join("destination").exists());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("keep/other.txt")).unwrap(),
            "other"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_carries_the_source_mode_to_the_copy() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, jail) = jail();
        std::fs::write(dir.path().join("source.txt"), "content").unwrap();
        std::fs::set_permissions(
            dir.path().join("source.txt"),
            std::fs::Permissions::from_mode(0o640),
        )
        .unwrap();
        jail.copy("source.txt", "destination.txt", CopyLimits::default())
            .unwrap();
        assert_eq!(
            std::fs::metadata(dir.path().join("destination.txt"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o640
        );
    }

    #[test]
    fn copy_requires_the_destination_parent_to_exist() {
        let (dir, jail) = jail();
        std::fs::write(dir.path().join("source.txt"), "source").unwrap();
        assert!(jail
            .copy(
                "source.txt",
                "missing/destination.txt",
                CopyLimits::default()
            )
            .is_err());
        assert!(!dir.path().join("missing").exists());
    }

    #[cfg(unix)]
    #[test]
    fn copy_rejects_symlinks_and_hard_links() {
        let (dir, jail) = jail();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "outside").unwrap();
        std::fs::create_dir(dir.path().join("source")).unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("secret.txt"),
            dir.path().join("source/link.txt"),
        )
        .unwrap();
        assert!(matches!(
            jail.copy("source", "destination", CopyLimits::default()),
            Err(JailError::FinalSymlink(_))
        ));
        assert!(!dir.path().join("destination").exists());

        std::fs::remove_file(dir.path().join("source/link.txt")).unwrap();
        std::fs::hard_link(
            outside.path().join("secret.txt"),
            dir.path().join("source/hard.txt"),
        )
        .unwrap();
        assert!(matches!(
            jail.copy("source", "destination", CopyLimits::default()),
            Err(JailError::HardLinkedFile(_))
        ));
        assert!(!dir.path().join("destination").exists());
    }

    #[test]
    fn copy_rejects_a_root_or_an_absolute_escape() {
        let (_dir, jail) = jail();
        assert!(jail
            .copy(".", "destination", CopyLimits::default())
            .is_err());
        let outside = if cfg!(windows) {
            "C:/Windows/win.ini"
        } else {
            "/etc/passwd"
        };
        assert!(jail
            .copy(outside, "destination", CopyLimits::default())
            .is_err());
    }
