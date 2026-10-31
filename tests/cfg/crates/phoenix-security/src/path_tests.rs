// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-security\src\path.rs
// original inline module name: tests

    use super::*;

    fn jail() -> (tempfile::TempDir, PathJail) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub/file.txt"), "hello").unwrap();
        let jail = PathJail::single(dir.path()).unwrap();
        (dir, jail)
    }

    #[test]
    fn resolves_relative_inside_root() {
        let (_dir, jail) = jail();
        let path = jail.resolve_existing("sub/file.txt").unwrap();
        assert!(path.ends_with("file.txt"));
    }

    #[test]
    fn rejects_parent_traversal() {
        let (_dir, jail) = jail();
        let err = jail.resolve_existing("../../etc/passwd").unwrap_err();
        assert!(matches!(err, JailError::Escape(_)));
    }

    #[test]
    fn rejects_absolute_outside_root() {
        let (_dir, jail) = jail();
        let outside = if cfg!(windows) {
            "C:/Windows/win.ini"
        } else {
            "/etc/passwd"
        };
        let err = jail.resolve_existing(outside).unwrap_err();
        assert!(matches!(
            err,
            JailError::Escape(_) | JailError::Canonicalize { .. }
        ));
    }

    #[test]
    fn allows_new_file_inside_root() {
        let (dir, jail) = jail();
        let target = jail.resolve_for_write("sub/new.txt").unwrap();
        assert_eq!(
            target,
            std::fs::canonicalize(dir.path())
                .unwrap()
                .join("sub")
                .join("new.txt")
        );
    }

    #[test]
    fn rejects_write_outside_root() {
        let (_dir, jail) = jail();
        assert!(jail.resolve_for_write("../escape.txt").is_err());
    }

    #[test]
    fn rejects_nul_bytes() {
        let (_dir, jail) = jail();
        assert_eq!(
            jail.resolve_for_write("bad\0name").unwrap_err(),
            JailError::NulByte
        );
    }

    #[test]
    fn dot_segments_are_normalised() {
        let (_dir, jail) = jail();
        assert!(jail.resolve_existing("./sub/./file.txt").is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escape() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "nope").unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("link")).unwrap();
        let jail = PathJail::single(dir.path()).unwrap();
        assert!(jail.resolve_existing("link/secret.txt").is_err());
    }

    #[test]
    fn capability_reads_are_bounded_and_accept_absolute_paths_inside_a_root() {
        let (dir, jail) = jail();
        let absolute = dir.path().join("sub/file.txt");
        assert_eq!(jail.read_file(&absolute, 5).unwrap(), b"hello");
        assert!(matches!(
            jail.read_file("sub/file.txt", 4),
            Err(JailError::TooLarge { limit: 4, .. })
        ));
    }

    #[test]
    fn atomic_write_creates_replaces_and_cleans_up_its_temporary_file() {
        let (dir, jail) = jail();
        assert!(jail.write_file("sub/new.txt", b"first").unwrap());
        assert_eq!(
            std::fs::read(dir.path().join("sub/new.txt")).unwrap(),
            b"first"
        );
        assert!(!jail.write_file("sub/new.txt", b"second").unwrap());
        assert_eq!(
            std::fs::read(dir.path().join("sub/new.txt")).unwrap(),
            b"second"
        );
        let leftovers: Vec<_> = std::fs::read_dir(dir.path().join("sub"))
            .unwrap()
            .flatten()
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".phoenix-write-")
            })
            .collect();
        assert!(leftovers.is_empty(), "temporary files were left behind");
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_carries_the_existing_mode_to_the_replacement() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, jail) = jail();
        let target = dir.path().join("sub/file.txt");
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o640)).unwrap();
        assert!(!jail.write_file("sub/file.txt", b"replacement").unwrap());
        assert_eq!(
            std::fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o640
        );
    }

    #[test]
    fn a_write_with_a_missing_parent_leaves_no_temporary_file() {
        let (dir, jail) = jail();
        assert!(jail.write_file("missing/file.txt", b"data").is_err());
        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".phoenix-write-")
            })
            .collect();
        assert!(leftovers.is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn verbatim_and_surface_forms_of_a_root_are_interchangeable() {
        let (dir, jail) = jail();
        let canonical = std::fs::canonicalize(dir.path()).unwrap();
        for root in [dir.path().to_path_buf(), canonical.clone()] {
            assert_eq!(
                jail.read_file(root.join("sub/file.txt"), 5).unwrap(),
                b"hello"
            );
            assert!(jail.list_dir_bounded(&root, 8).is_ok());
        }
        assert!(jail
            .write_file(dir.path().join("sub/new.txt"), b"new")
            .unwrap());
        assert!(!jail
            .write_file(canonical.join("sub/new.txt"), b"newer")
            .unwrap());
        assert_eq!(
            jail.read_file(canonical.join("sub/new.txt"), 5).unwrap(),
            b"newer"
        );
        assert_eq!(
            jail.display_relative(&dir.path().join("sub/file.txt")),
            "sub/file.txt"
        );
    }

    #[test]
    fn capability_directory_listing_is_bounded() {
        let (dir, jail) = jail();
        std::fs::write(dir.path().join("sub/second.txt"), "second").unwrap();
        let (entries, truncated) = jail.list_dir_bounded("sub", 1).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(truncated);
    }

    #[test]
    fn directory_listing_is_naturally_sorted_with_directories_first() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("listing/folder")).unwrap();
        std::fs::write(dir.path().join("listing/file2.txt"), "").unwrap();
        std::fs::write(dir.path().join("listing/file10.txt"), "").unwrap();
        std::fs::write(dir.path().join("listing/file1.txt"), "").unwrap();
        let jail = PathJail::single(dir.path()).unwrap();
        let (entries, truncated) = jail.list_dir_bounded("listing", 10).unwrap();
        let names = entries
            .iter()
            .map(|(name, _)| name.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert_eq!(names, ["folder", "file1.txt", "file2.txt", "file10.txt"]);
        assert!(!truncated);
    }

    #[test]
    fn natural_comparison_orders_numbers_by_value() {
        let mut names = vec!["17", "170", "18", "3", "20", "171", "9"];
        names.sort_by(|left, right| natural_cmp(left, right));
        assert_eq!(names, ["3", "9", "17", "18", "20", "170", "171"]);
    }

    #[cfg(unix)]
    #[test]
    fn capability_operations_reject_final_symlinks_and_external_symlink_escapes() {
        let (dir, jail) = jail();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "do not expose").unwrap();
        std::os::unix::fs::symlink("sub/file.txt", dir.path().join("inside-link.txt")).unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("outside-link")).unwrap();

        assert!(matches!(
            jail.read_file("inside-link.txt", 128),
            Err(JailError::FinalSymlink(_))
        ));
        assert!(matches!(
            jail.write_file("inside-link.txt", b"overwritten"),
            Err(JailError::FinalSymlink(_))
        ));
        assert!(jail.read_file("outside-link/secret.txt", 128).is_err());
        assert_eq!(
            std::fs::read_to_string(outside.path().join("secret.txt")).unwrap(),
            "do not expose"
        );
    }

    #[cfg(unix)]
    #[test]
    fn capability_operations_reject_hard_links_without_mutating_the_target() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "private outside data").unwrap();
        std::fs::hard_link(
            outside.path().join("secret.txt"),
            dir.path().join("linked.txt"),
        )
        .unwrap();
        let jail = PathJail::single(dir.path()).unwrap();

        assert!(matches!(
            jail.read_file("linked.txt", 128),
            Err(JailError::HardLinkedFile(_))
        ));
        assert!(matches!(
            jail.write_file("linked.txt", b"overwrite"),
            Err(JailError::HardLinkedFile(_))
        ));
        assert_eq!(
            std::fs::read_to_string(outside.path().join("secret.txt")).unwrap(),
            "private outside data"
        );
    }

    #[test]
    fn requires_at_least_one_root() {
        assert!(matches!(PathJail::new(Vec::new()), Err(JailError::NoRoot)));
    }
