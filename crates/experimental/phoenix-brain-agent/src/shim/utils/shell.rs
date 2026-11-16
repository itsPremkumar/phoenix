#[cfg(not(windows))]
use std::sync::OnceLock;

#[cfg(not(windows))]
pub(crate) const BASH_CANDIDATES: [&str; 4] = [
    "/bin/bash",
    "/usr/bin/bash",
    "/usr/local/bin/bash",
    "/opt/homebrew/bin/bash",
];

#[cfg(not(windows))]
const BASH_PROBE: &str = "test -n \"$BASH_VERSION\" && printf '%s' $'\\t'";

#[cfg(not(windows))]
pub(crate) static BASH: OnceLock<Option<&'static str>> = OnceLock::new();

#[cfg(not(windows))]
pub(crate) fn probes_as_bash(candidate: &str) -> bool {
    match std::process::Command::new(candidate)
        .arg("-c")
        .arg(BASH_PROBE)
        .output()
    {
        Ok(out) => out.status.success() && out.stdout == *b"\t",
        Err(_) => false,
    }
}

#[cfg(not(windows))]
fn resolve_bash() -> Option<&'static str> {
    match BASH_CANDIDATES.into_iter().find(|c| probes_as_bash(c)) {
        Some(program) => {
            tracing::debug!("running command strings under {program}");
            Some(program)
        }
        None => {
            tracing::warn!(
                "no usable bash found on this host (checked {}); command strings fall back \
                 to POSIX sh, where bash-only syntax ($'…', [[ ]], arrays, <<<, PIPESTATUS) \
                 is NOT supported (#1704)",
                BASH_CANDIDATES.join(", ")
            );
            None
        }
    }
}

pub fn shell_pair() -> (&'static str, &'static str) {
    if cfg!(target_os = "windows") {
        ("cmd", "/C")
    } else {
        unix_shell_pair()
    }
}

#[cfg(not(windows))]
fn unix_shell_pair() -> (&'static str, &'static str) {
    match BASH.get_or_init(resolve_bash) {
        Some(program) => (*program, "-c"),
        None => ("sh", "-c"),
    }
}

#[cfg(windows)]
fn unix_shell_pair() -> (&'static str, &'static str) {
    ("sh", "-c")
}

pub trait PushShellCommand {
    fn push_shell_command(&mut self, shell_arg: &str, command: &str) -> &mut Self;
}

#[cfg(windows)]
impl PushShellCommand for std::process::Command {
    fn push_shell_command(&mut self, shell_arg: &str, command: &str) -> &mut Self {
        use std::os::windows::process::CommandExt;
        self.raw_arg(shell_arg).raw_arg(command)
    }
}

#[cfg(not(windows))]
impl PushShellCommand for std::process::Command {
    fn push_shell_command(&mut self, shell_arg: &str, command: &str) -> &mut Self {
        self.arg(shell_arg).arg(command)
    }
}

#[cfg(windows)]
impl PushShellCommand for tokio::process::Command {
    fn push_shell_command(&mut self, shell_arg: &str, command: &str) -> &mut Self {
        self.raw_arg(shell_arg).raw_arg(command)
    }
}

#[cfg(not(windows))]
impl PushShellCommand for tokio::process::Command {
    fn push_shell_command(&mut self, shell_arg: &str, command: &str) -> &mut Self {
        self.arg(shell_arg).arg(command)
    }
}

#[cfg(windows)]
pub fn kill_process_tree(pid: u32) {
    if pid == 0 {
        return;
    }
    log_sweep(
        pid,
        "taskkill",
        std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .output(),
    );
}

#[cfg(not(windows))]
pub fn kill_process_tree(pid: u32) {
    if pid == 0 {
        return;
    }
    log_sweep(
        pid,
        "pkill",
        std::process::Command::new("pkill")
            .args(["-TERM", "-P", &pid.to_string()])
            .output(),
    );
}

fn log_sweep(pid: u32, helper: &str, result: std::io::Result<std::process::Output>) {
    match result {
        Ok(out) if out.status.success() => {
            tracing::debug!("{helper} swept the process tree under pid {pid}");
        }
        Ok(out) => {
            tracing::debug!(
                "{helper} found nothing to sweep under pid {pid} ({}): {}",
                out.status,
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Err(e) => {
            tracing::warn!(
                "could not run {helper} to sweep the process tree under pid {pid}: {e}. \
                 A timed-out command's work process may survive as an orphan still \
                 holding its locks."
            );
        }
    }
}
