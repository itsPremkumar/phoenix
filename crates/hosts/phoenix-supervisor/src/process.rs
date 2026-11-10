//! The supervised process.
//!
//! The supervisor owns exactly one child process: the Phoenix server. Owning it means
//! three things — starting it, noticing when it ends, and ending it on request.
//!
//! The ending is the part that matters for durability. A server that is asked to stop
//! is given a signal it understands, a grace period to drain the work it has in flight,
//! and only then a kill. A service that is stopped with a kill loses the run it was in
//! the middle of; the recovery pass will find it and reconcile it, but the work is
//! still lost, and the operator should not have to pay for a routine restart.

use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};

use tokio::process::Command;

/// How the child is started.
#[derive(Debug, Clone, Default)]
pub struct CommandSpec {
    /// The program to run.
    pub program: PathBuf,
    /// The arguments.
    pub args: Vec<String>,
    /// The environment variables, added to the ones the supervisor inherited.
    pub env: Vec<(String, String)>,
    /// The working directory.
    pub current_dir: Option<PathBuf>,
}

impl CommandSpec {
    /// Build a command spec.
    pub fn new(program: PathBuf, args: Vec<String>) -> Self {
        Self {
            program,
            args,
            env: Vec::new(),
            current_dir: None,
        }
    }

    /// Add an environment variable.
    pub fn env(mut self, key: &str, value: &str) -> Self {
        self.env.push((key.to_string(), value.to_string()));
        self
    }

    /// Set the working directory.
    pub fn current_dir(mut self, directory: PathBuf) -> Self {
        self.current_dir = Some(directory);
        self
    }
}

/// How the child ended.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Exit {
    /// The exit code, when the process exited on its own.
    pub code: Option<i32>,
    /// The signal that ended the process, when a signal did.
    pub signal: Option<i32>,
    /// How long the process lived.
    pub ran: Duration,
}

impl Exit {
    /// Whether the process ended the way a deliberate stop ends.
    pub fn is_clean(&self) -> bool {
        self.code == Some(0)
    }

    /// A short description of how the process ended.
    pub fn describe(&self) -> String {
        match (self.code, self.signal) {
            (Some(0), _) => "a clean exit".to_string(),
            (Some(code), _) => format!("exit code {code}"),
            (None, Some(signal)) => format!("signal {signal}"),
            (None, None) => "an unknown failure".to_string(),
        }
    }
}

/// The running child.
#[derive(Debug)]
pub struct ManagedChild {
    child: tokio::process::Child,
    pid: Option<u32>,
    started_at: Instant,
}

impl ManagedChild {
    /// Start the child.
    ///
    /// The child's output goes to the two log files the caller names, so the server's
    /// output outlives the process that produced it and can be read after a crash.
    pub fn spawn(
        spec: &CommandSpec,
        stdout: &std::fs::File,
        stderr: &std::fs::File,
    ) -> std::io::Result<Self> {
        let mut command = Command::new(&spec.program);
        command
            .args(&spec.args)
            .stdin(Stdio::null())
            .stdout(Stdio::from(stdout.try_clone()?))
            .stderr(Stdio::from(stderr.try_clone()?))
            .kill_on_drop(false);
        for (key, value) in &spec.env {
            command.env(key, value);
        }
        if let Some(directory) = &spec.current_dir {
            command.current_dir(directory);
        }
        configure_process_group(&mut command);
        let child = command.spawn()?;
        let pid = child.id();
        Ok(Self {
            child,
            pid,
            started_at: Instant::now(),
        })
    }

    /// The child's process identifier.
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// How long the child has been running.
    pub fn uptime(&self) -> Duration {
        self.started_at.elapsed()
    }

    /// Wait for the child to end.
    pub async fn wait(&mut self) -> std::io::Result<Exit> {
        let status = self.child.wait().await?;
        Ok(Exit {
            code: status.code(),
            signal: exit_signal_of(&status),
            ran: self.started_at.elapsed(),
        })
    }

    /// Check whether the child has ended, without waiting for it.
    ///
    /// The check is a non-blocking wait, so the supervisor can poll for the end of the
    /// server as often as it likes without holding the child across an await.
    pub fn try_wait(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
        self.child.try_wait()
    }

    /// Stop the child, gently first.
    ///
    /// The child is asked to stop with the signal its platform uses for that, then given
    /// the grace period to drain. A child that is still alive when the grace period
    /// ends is killed: a supervisor that waits forever for a process that will never
    /// stop is a supervisor that never stops.
    pub async fn stop(&mut self, grace: Duration) -> std::io::Result<Exit> {
        if let Some(pid) = self.pid {
            let _ = request_stop(pid);
        }
        let deadline = Instant::now() + grace;
        loop {
            if let Some(status) = self.child.try_wait()? {
                return Ok(Exit {
                    code: status.code(),
                    signal: exit_signal_of(&status),
                    ran: self.started_at.elapsed(),
                });
            }
            if Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let _ = self.child.start_kill();
        let status = self.child.wait().await?;
        Ok(Exit {
            code: status.code(),
            signal: exit_signal_of(&status),
            ran: self.started_at.elapsed(),
        })
    }
}

/// The signal that ended a process, when a signal did.
#[cfg(unix)]
pub fn exit_signal_of(status: &std::process::ExitStatus) -> Option<i32> {
    use std::os::unix::process::ExitStatusExt;
    status.signal()
}

/// On Windows a process is ended by an exit code, never by a signal.
#[cfg(not(unix))]
pub fn exit_signal_of(_status: &std::process::ExitStatus) -> Option<i32> {
    None
}

/// Ask a running process to stop.
///
/// The process is asked the way the platform asks: with a termination signal on Unix,
/// and with the system task killer on Windows. The caller is responsible for deciding
/// whether the process is one it may stop.
pub fn terminate_pid(pid: u32) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        // SAFETY: `kill` is called with a pid and the signal that asks the process to
        // stop. The call does not touch memory the caller owns.
        let result = unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
        if result == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    }
    #[cfg(windows)]
    {
        let status = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()?;
        if status.success() {
            Ok(())
        } else {
            Err(std::io::Error::new(
                std::io::ErrorKind::Other,
                format!("taskkill could not stop the process {pid}"),
            ))
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "this platform has no way to ask a process to stop",
        ))
    }
}

/// Kill a running process without asking it to stop.
///
/// This is the second half of a bounded stop: a process that did not answer the
/// graceful request within its grace period has forfeited the chance to drain. It is
/// deliberately separate from [`terminate_pid`] so a caller can say which one it means
/// instead of relying on a platform difference (Windows has no portable signal, so its
/// `terminate_pid` is already a kill).
pub fn force_kill_pid(pid: u32) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        // SAFETY: `kill` is called with a pid the caller has already established it may
        // stop, and a signal. The call does not touch memory the caller owns.
        let result = unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
        if result == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    }
    #[cfg(windows)]
    {
        terminate_pid(pid)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "this platform has no way to kill a process",
        ))
    }
}

/// Ask a process to stop, using the signal the platform uses for that.
#[cfg(unix)]
fn request_stop(pid: u32) -> std::io::Result<()> {
    // SAFETY: `kill` is called with a pid this process started and the signal that
    // asks it to stop. The call does not touch memory the caller owns.
    let result = unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
    if result == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// Ask a process to stop on Windows.
///
/// A console program that was started in its own process group receives a console
/// control event, which is the Windows equivalent of a termination signal. When the
/// supervisor has no console of its own the call fails, and the caller escalates to a
/// kill.
#[cfg(windows)]
fn request_stop(pid: u32) -> std::io::Result<()> {
    use windows_sys::Win32::System::Console::{GenerateConsoleCtrlEvent, CTRL_BREAK_EVENT};
    // SAFETY: `GenerateConsoleCtrlEvent` takes an event code and a process group id.
    // The group was created by this supervisor when it started the child.
    let result = unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, pid) };
    if result == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Put the child in a process group of its own.
///
/// The group is what lets the supervisor ask the whole tree to stop, and what keeps a
/// terminal interrupt aimed at the supervisor from reaching the child behind its back.
#[cfg(unix)]
fn configure_process_group(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
}

/// On Windows the child is started with the flag that lets it receive a console
/// control event.
#[cfg(windows)]
fn configure_process_group(command: &mut Command) {
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    command.creation_flags(CREATE_NEW_PROCESS_GROUP);
}

/// The child needs no special configuration on the other platforms.
#[cfg(not(any(unix, windows)))]
fn configure_process_group(_command: &mut Command) {}
