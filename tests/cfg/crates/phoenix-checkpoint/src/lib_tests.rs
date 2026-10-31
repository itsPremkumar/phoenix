// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-checkpoint\src\lib.rs
// original inline module name: tests

    use super::*;
    use std::process::Command as StdCommand;

    fn repository() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let run = |args: &[&str]| {
            let status = StdCommand::new("git")
                .current_dir(dir.path())
                .args(args)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(status.success(), "git {args:?} failed");
        };
        run(&["init", "--quiet"]);
        run(&["config", "user.email", "phoenix@example.test"]);
        run(&["config", "user.name", "Phoenix"]);
        std::fs::write(dir.path().join("note.txt"), "first").unwrap();
        run(&["add", "."]);
        run(&["commit", "--quiet", "-m", "initial"]);
        dir
