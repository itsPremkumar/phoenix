// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-unified-exec\src\capture.rs
// original inline module name: tests

    use super::*;

    fn echo(output: &str) -> tokio::process::Command {
        if cfg!(windows) {
            let mut command = tokio::process::Command::new("cmd");
            command.args(["/C", "echo", output]);
            command
        } else {
            let mut command = tokio::process::Command::new("echo");
            command.arg(output);
            command
        }
    }

    fn flood() -> tokio::process::Command {
        if cfg!(windows) {
            let mut command = tokio::process::Command::new("cmd");
            command.args([
                "/C",
                "for /L %i in (1,1,20000) do @echo 012345678901234567890123456789",
            ]);
            command
        } else {
            let mut command = tokio::process::Command::new("sh");
            command.args(["-c", "head -c 200000 /dev/zero"]);
            command
        }
    }

    fn sleeper() -> tokio::process::Command {
        if cfg!(windows) {
            let mut command = tokio::process::Command::new("ping");
            command.args(["-n", "30", "127.0.0.1"]);
            command
        } else {
            let mut command = tokio::process::Command::new("sleep");
            command.arg("30");
            command
        }
    }

    #[tokio::test]
    async fn captures_both_streams_and_the_exit_code() {
        let captured = run(
            echo("capture-ok"),
            Duration::from_secs(10),
            Limits::shared(4096),
        )
        .await
        .unwrap();
        let stdout = String::from_utf8_lossy(&captured.stdout);
        assert!(stdout.contains("capture-ok"), "{stdout}");
        assert_eq!(captured.exit_code, Some(0));
        assert!(captured.success());
        assert!(!captured.timed_out);
        assert!(captured.duration < Duration::from_secs(10));
    }

    #[tokio::test]
    async fn caps_each_stream_and_reports_truncation_without_stalling() {
        let captured = run(
            flood(),
            Duration::from_secs(30),
            Limits {
                stdout: 1024,
                stderr: 512,
            },
        )
        .await
        .unwrap();
        assert_eq!(captured.stdout.len(), 1024);
        assert!(captured.stdout_truncated);
        assert!(captured.stderr.len() <= 512);
        assert_eq!(captured.exit_code, Some(0));
    }

    #[tokio::test]
    async fn a_timeout_kills_the_child_and_returns_partial_output() {
        let started = Instant::now();
        let captured = run(sleeper(), Duration::from_millis(250), Limits::shared(4096))
            .await
            .unwrap();
        assert!(captured.timed_out);
        assert_eq!(captured.exit_code, None);
        assert!(!captured.success());
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "returned after {:?}",
            started.elapsed()
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_backgrounded_grandchild_holding_the_pipes_does_not_pin_the_caller() {
        let mut command = tokio::process::Command::new("sh");
        command.args(["-c", "printf done; sleep 30 &"]);
        let started = Instant::now();
        let captured = run(command, Duration::from_secs(10), Limits::shared(4096))
            .await
            .unwrap();
        assert_eq!(captured.exit_code, Some(0));
        assert!(!captured.timed_out);
        assert_eq!(
            captured.stdout, b"done",
            "output written before exit is kept"
        );
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "returned after {:?}",
            started.elapsed()
        );
    }

    #[tokio::test]
    async fn spawn_failure_is_an_error() {
        let command = tokio::process::Command::new("/definitely/not/a/binary");
        assert!(run(command, Duration::from_secs(1), Limits::shared(1024))
            .await
            .is_err());
    }
