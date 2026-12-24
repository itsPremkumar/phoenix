use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};

use tokio::process::Command;

// A successful force-kill should be reaped quickly; keep a stubborn child
// from wedging the supervisor indefinitely.
const FORCE_KILL_WAIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Default)]
pub struct CommandSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub current_dir: Option<PathBuf>,
}

impl CommandSpec {
    pub fn new(program: PathBuf, args: Vec<String>) -> Self {
        Self {
            program,
            args,
            env: Vec::new(),
            current_dir: None,
        }
    }

    pub fn env(mut self, key: &str, value: &str) -> Self {
        self.env.push((key.to_string(), value.to_string()));
        self
    }

    pub fn current_dir(mut self, directory: PathBuf) -> Self {
        self.current_dir = Some(directory);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Exit {
    pub code: Option<i32>,
    pub signal: Option<i32>,
    pub ran: Duration,
}

impl Exit {
    pub fn is_clean(&self) -> bool {
        self.code == Some(0)
    }

    pub fn describe(&self) -> String {
        match (self.code, self.signal) {
            (Some(0), _) => "a clean exit".to_string(),
            (Some(code), _) => format!("exit code {code}"),
            (None, Some(signal)) => format!("signal {signal}"),
            (None, None) => "an unknown failure".to_string(),
        }
    }
}

#[derive(Debug)]
pub struct ManagedChild {
    child: tokio::process::Child,
    pid: Option<u32>,
    started_at: Instant,
}

impl ManagedChild {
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

    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    pub fn uptime(&self) -> Duration {
        self.started_at.elapsed()
    }

    pub async fn wait(&mut self) -> std::io::Result<Exit> {
        let status = self.child.wait().await?;
        Ok(Exit {
            code: status.code(),
            signal: exit_signal_of(&status),
            ran: self.started_at.elapsed(),
        })
    }

    pub fn try_wait(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
        self.child.try_wait()
    }

    pub async fn stop(&mut self, grace: Duration) -> std::io::Result<Exit> {
        let graceful_stop_requested = match self.pid {
            Some(pid) => match request_stop(pid) {
                Ok(()) => true,
                Err(error) => {
                    tracing::warn!(pid, %error, "the child did not accept a graceful stop signal");
                    false
                }
            },
            None => false,
        };
        let deadline = Instant::now()
            + if graceful_stop_requested {
                grace
            } else {
                Duration::ZERO
            };
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) => {
                    return Ok(Exit {
                        code: status.code(),
                        signal: exit_signal_of(&status),
                        ran: self.started_at.elapsed(),
                    });
                }
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(pid = ?self.pid, %error, "the child exit state could not be read; escalating to force kill");
                    break;
                }
            }
            if Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        if let Err(kill_error) = self.child.start_kill() {
            return match self.child.try_wait() {
                Ok(Some(status)) => Ok(Exit {
                    code: status.code(),
                    signal: exit_signal_of(&status),
                    ran: self.started_at.elapsed(),
                }),
                Ok(None) => Err(kill_error),
                Err(wait_error) => {
                    tracing::warn!(%kill_error, %wait_error, "the child kill failed and its exit state could not be read");
                    Err(wait_error)
                }
            };
        }
        let status = tokio::time::timeout(FORCE_KILL_WAIT, self.child.wait())
            .await
            .map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    format!(
                        "the child did not exit within {} seconds after force kill",
                        FORCE_KILL_WAIT.as_secs()
                    ),
                )
            })??;
        Ok(Exit {
            code: status.code(),
            signal: exit_signal_of(&status),
            ran: self.started_at.elapsed(),
        })
    }
}

#[cfg(unix)]
pub fn exit_signal_of(status: &std::process::ExitStatus) -> Option<i32> {
    use std::os::unix::process::ExitStatusExt;
    status.signal()
}

#[cfg(not(unix))]
pub fn exit_signal_of(_status: &std::process::ExitStatus) -> Option<i32> {
    None
}

#[cfg(unix)]
fn checked_pid(pid: u32) -> std::io::Result<rustix::process::Pid> {
    i32::try_from(pid)
        .ok()
        .and_then(rustix::process::Pid::from_raw)
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("{pid} is not a valid process id"),
            )
        })
}

#[cfg(unix)]
fn signal_pid(pid: u32, signal: rustix::process::Signal) -> std::io::Result<()> {
    rustix::process::kill_process(checked_pid(pid)?, signal).map_err(std::io::Error::from)
}

pub fn terminate_pid(pid: u32) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        signal_pid(pid, rustix::process::Signal::TERM)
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

pub fn force_kill_pid(pid: u32) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        signal_pid(pid, rustix::process::Signal::KILL)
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

#[cfg(unix)]
fn request_stop(pid: u32) -> std::io::Result<()> {
    terminate_pid(pid)
}

#[cfg(windows)]
fn request_stop(pid: u32) -> std::io::Result<()> {
    use windows_sys::Win32::System::Console::{GenerateConsoleCtrlEvent, CTRL_BREAK_EVENT};
    // SAFETY: `pid` is the process group created for the child by
    // `configure_process_group` (CREATE_NEW_PROCESS_GROUP); the call takes no pointers
    // and has no memory-safety preconditions, and its result is checked below.
    let result = unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, pid) };
    if result == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(unix)]
fn configure_process_group(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
}

#[cfg(windows)]
fn configure_process_group(command: &mut Command) {
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    command.creation_flags(CREATE_NEW_PROCESS_GROUP);
}

#[cfg(not(any(unix, windows)))]
fn configure_process_group(_command: &mut Command) {}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn spawn_sleeper() -> std::process::Child {
        std::process::Command::new("sleep")
            .arg("60")
            .spawn()
            .expect("spawn a sleeper")
    }

    #[test]
    fn terminate_pid_sends_the_graceful_signal() {
        let mut child = spawn_sleeper();
        terminate_pid(child.id()).expect("send SIGTERM");
        let status = child.wait().expect("wait for the child");
        assert_eq!(
            exit_signal_of(&status),
            Some(rustix::process::Signal::TERM.as_raw())
        );
    }

    #[test]
    fn force_kill_pid_sends_the_kill_signal() {
        let mut child = spawn_sleeper();
        force_kill_pid(child.id()).expect("send SIGKILL");
        let status = child.wait().expect("wait for the child");
        assert_eq!(
            exit_signal_of(&status),
            Some(rustix::process::Signal::KILL.as_raw())
        );
    }

    #[test]
    fn request_stop_routes_through_the_graceful_signal() {
        let mut child = spawn_sleeper();
        request_stop(child.id()).expect("request stop");
        let status = child.wait().expect("wait for the child");
        assert_eq!(
            exit_signal_of(&status),
            Some(rustix::process::Signal::TERM.as_raw())
        );
    }

    #[test]
    fn an_out_of_range_pid_is_rejected_before_signalling() {
        let error = terminate_pid(u32::MAX).expect_err("u32::MAX is not a pid_t");
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    }

    #[test]
    fn every_signal_entry_point_rejects_a_pid_wider_than_pid_t() {
        for result in [
            terminate_pid(u32::MAX),
            force_kill_pid(u32::MAX),
            request_stop(u32::MAX),
        ] {
            let error = result.expect_err("u32::MAX is not a pid_t");
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        }
    }

    #[test]
    #[cfg(unix)]
    fn pid_zero_and_out_of_range_are_rejected_before_signalling() {
        assert!(checked_pid(0).is_err());
        assert!(checked_pid(u32::MAX).is_err());
        assert!(checked_pid(1).is_ok());
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    #[test]
    fn the_console_signal_reports_an_error_for_an_invalid_process_group() {
        let error = request_stop(u32::MAX).expect_err("u32::MAX is not a process group");
        assert!(error.raw_os_error().is_some(), "{error}");
    }
}

#[cfg(test)]
mod stop_tests {
    use super::*;

    const CHILD_FIXTURE_ENV: &str = "PHOENIX_MANAGED_CHILD_FIXTURE";

    #[test]
    fn managed_child_fixture() -> Result<(), Box<dyn std::error::Error>> {
        if let Some(marker) = std::env::var_os(CHILD_FIXTURE_ENV) {
            std::fs::write(marker, b"ready")?;
            std::thread::sleep(Duration::from_secs(60));
        }
        Ok(())
    }

    #[tokio::test]
    async fn failed_graceful_signal_escalates_without_waiting_the_grace_period(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let marker = dir.path().join("child-ready");
        let stdout = std::fs::File::create(dir.path().join("child.stdout"))?;
        let stderr = std::fs::File::create(dir.path().join("child.stderr"))?;
        let current_exe = std::env::current_exe()?;
        let marker_text = marker.to_string_lossy().to_string();
        let spec = CommandSpec::new(
            current_exe,
            vec![
                "--exact".to_string(),
                "process::stop_tests::managed_child_fixture".to_string(),
                "--nocapture".to_string(),
            ],
        )
        .env(CHILD_FIXTURE_ENV, &marker_text);
        let mut child = ManagedChild::spawn(&spec, &stdout, &stderr)?;
        let ready_deadline = Instant::now() + Duration::from_secs(5);
        while !marker.is_file() {
            if Instant::now() >= ready_deadline {
                if let Err(error) = child.stop(Duration::ZERO).await {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        format!("the child fixture timed out and cleanup failed: {error}"),
                    )
                    .into());
                }
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "the child fixture did not publish its ready marker",
                )
                .into());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        child.pid = Some(u32::MAX);
        let started = Instant::now();
        let exit = child.stop(Duration::from_secs(60)).await?;

        assert!(started.elapsed() < FORCE_KILL_WAIT);
        assert!(exit.code.is_some() || exit.signal.is_some());
        Ok(())
    }
}
