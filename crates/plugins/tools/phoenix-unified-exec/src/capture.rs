//! Bounded one-shot process capture.
//!
//! [`run`] spawns a command, drains stdout and stderr concurrently, and enforces a wall-clock
//! timeout. Unlike a plain `child.wait()` joined with unbounded readers, it returns promptly
//! after the direct child exits even when a backgrounded grandchild still holds the pipes open:
//! output is drained for a short grace period and then the pipe handles are dropped.
//!
//! Portions of this module are adapted from Terax AI
//! (`src-tauri/src/modules/proc/capture.rs`), commit
//! `5502f826a6476556182ddbe1466ec2ba94c0fd47`, licensed under Apache-2.0. See
//! `THIRD_PARTY_NOTICES.md`.

use std::io;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncReadExt};

use crate::process::ProcessTree;

/// How long output may keep arriving after the direct child exited normally.
pub const EXITED_DRAIN_GRACE: Duration = Duration::from_millis(750);
/// How long output may keep arriving after the child was killed on timeout.
pub const KILLED_DRAIN_GRACE: Duration = Duration::from_millis(500);
/// How long to wait for the direct child to be reaped after a timeout kill.
const KILLED_WAIT: Duration = Duration::from_secs(2);
const READ_BUFFER: usize = 16 * 1024;

/// Per-stream byte caps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub stdout: usize,
    pub stderr: usize,
}

impl Limits {
    /// Split one combined budget between the two streams.
    pub fn shared(total: usize) -> Self {
        let stdout = total / 2;
        Self {
            stdout,
            stderr: total - stdout,
        }
    }
}

/// The result of a bounded one-shot run.
#[derive(Debug, Default)]
pub struct Captured {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub duration: Duration,
}

impl Captured {
    /// Whether the direct child exited successfully. A signal termination has no code and is
    /// therefore a failure.
    pub fn success(&self) -> bool {
        !self.timed_out && self.exit_code == Some(0)
    }
}

#[derive(Default)]
struct Sink {
    bytes: Vec<u8>,
    truncated: bool,
}

/// Run `command`, capture up to `limits` bytes per stream, and wait at most `timeout`.
///
/// The caller configures program, arguments, working directory and environment. This function
/// owns stdin/stdout/stderr, process-group creation, timeout handling and process-tree cleanup.
/// A backgrounded grandchild that inherits the pipes cannot pin the caller past the drain grace.
pub async fn run(
    mut command: tokio::process::Command,
    timeout: Duration,
    limits: Limits,
) -> io::Result<Captured> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    {
        // A pipe child is not a session leader, so make it the leader of a fresh group. The
        // group lets a timeout kill every descendant rather than only the direct child.
        command.process_group(0);
    }

    let started = Instant::now();
    let mut child = command.spawn()?;
    let tree = match child.id() {
        Some(pid) => match ProcessTree::attach(pid) {
            Ok(tree) => Some(tree),
            Err(error) => {
                tracing::warn!(pid, %error, "one-shot process-tree containment is unavailable");
                None
            }
        },
        None => None,
    };

    let stdout_sink = Arc::new(Mutex::new(Sink::default()));
    let stderr_sink = Arc::new(Mutex::new(Sink::default()));
    let mut stdout_task = tokio::spawn(drain(
        child.stdout.take(),
        limits.stdout,
        Arc::clone(&stdout_sink),
    ));
    let mut stderr_task = tokio::spawn(drain(
        child.stderr.take(),
        limits.stderr,
        Arc::clone(&stderr_sink),
    ));

    let mut timed_out = false;
    let status = match tokio::time::timeout(timeout, child.wait()).await {
        Ok(Ok(status)) => Some(status),
        Ok(Err(error)) => {
            if let Some(tree) = &tree {
                tree.terminate();
            }
            let _ = child.start_kill();
            stdout_task.abort();
            stderr_task.abort();
            return Err(error);
        }
        Err(_) => {
            timed_out = true;
            if let Some(tree) = &tree {
                tree.terminate();
            }
            let _ = child.start_kill();
            // Reap the direct child so the session does not leave a zombie behind. The tree
            // kill has already signalled the descendants; the wait is bounded anyway.
            let _ = tokio::time::timeout(KILLED_WAIT, child.wait()).await;
            None
        }
    };

    // The direct child is gone, but a grandchild may still inherit the pipe. Drain what is
    // already in flight for a short, bounded window, then drop the readers.
    let grace = if timed_out {
        KILLED_DRAIN_GRACE
    } else {
        EXITED_DRAIN_GRACE
    };
    let drained = tokio::time::timeout(grace, async {
        let _ = (&mut stdout_task).await;
        let _ = (&mut stderr_task).await;
    })
    .await
    .is_ok();
    if !drained {
        stdout_task.abort();
        stderr_task.abort();
    }
    // On Windows dropping the job handle now kills any background descendant that kept the
    // pipes alive. On Unix the group is left alone after a normal exit by design.
    drop(tree);

    let (stdout, stdout_truncated) = take_sink(&stdout_sink);
    let (stderr, stderr_truncated) = take_sink(&stderr_sink);
    Ok(Captured {
        stdout,
        stderr,
        stdout_truncated,
        stderr_truncated,
        exit_code: status.and_then(|status| status.code()),
        timed_out,
        duration: started.elapsed(),
    })
}

async fn drain<R>(stream: Option<R>, limit: usize, sink: Arc<Mutex<Sink>>)
where
    R: AsyncRead + Unpin,
{
    let Some(mut stream) = stream else {
        return;
    };
    let mut buffer = [0u8; READ_BUFFER];
    loop {
        match stream.read(&mut buffer).await {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                let mut sink = sink.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                let remaining = limit.saturating_sub(sink.bytes.len());
                let take = remaining.min(read);
                sink.bytes.extend_from_slice(&buffer[..take]);
                if take < read {
                    sink.truncated = true;
                }
            }
        }
    }
}

fn take_sink(sink: &Arc<Mutex<Sink>>) -> (Vec<u8>, bool) {
    let mut sink = sink.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    (std::mem::take(&mut sink.bytes), sink.truncated)
}

#[cfg(test)]
mod tests {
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
}
