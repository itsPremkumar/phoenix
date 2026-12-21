use regex::{Captures, Regex};
use std::sync::LazyLock;

/// A lazily compiled log-line regex.
///
/// The patterns are fixed literals, but `Regex::new` is fallible; keeping the
/// compiled form in an `Option` means a pattern that failed to compile would
/// simply never match instead of panicking at first use.
pub(super) struct Pattern(Option<Regex>);

impl Pattern {
    pub(super) fn new(pattern: &str) -> Self {
        Self(Regex::new(pattern).ok())
    }

    pub(super) fn is_match(&self, text: &str) -> bool {
        self.0.as_ref().is_some_and(|regex| regex.is_match(text))
    }

    pub(super) fn captures<'t>(&self, text: &'t str) -> Option<Captures<'t>> {
        self.0.as_ref().and_then(|regex| regex.captures(text))
    }
}

pub(super) static WORKER_SOCKET: LazyLock<Pattern> = LazyLock::new(|| {
    Pattern::new(r"^(?:phoenix-agent-)?worker-[0-9a-f]+-([0-9a-f]{12})(?:\.sock)?$")
});

pub(super) static STDERR_FORWARD: LazyLock<Pattern> = LazyLock::new(|| {
    Pattern::new(r"^Session worker ([0-9a-f]{12}) stderr: ?([\s\S]*)$")
});

pub(super) static SUPERVISOR_LISTENING: LazyLock<Pattern> = LazyLock::new(|| {
    Pattern::new(r"^Phoenix daemon supervisor \S+ listening on \S+$")
});

pub(super) static WORKER_LISTENING: LazyLock<Pattern> =
    LazyLock::new(|| Pattern::new(r"^Phoenix daemon listening on \S+$"));

pub(super) static CRASH_LINE: LazyLock<Pattern> = LazyLock::new(|| {
    Pattern::new(r"^(?:uncaught exception|unhandled rejection): (.+)$")
});

pub(super) static CRASH_PREFIX: LazyLock<Pattern> = LazyLock::new(|| {
    Pattern::new(r"^(?:uncaught exception|unhandled rejection): ")
});

pub(super) static SHUTDOWN_EXIT: LazyLock<Pattern> = LazyLock::new(|| {
    Pattern::new(r"^shutting down \(exit (\d+)\); closing (\d+) active session\(s\)$")
});

pub(super) static SIGNAL_SHUTDOWN: LazyLock<Pattern> =
    LazyLock::new(|| Pattern::new(r"^received (\S+); shutting down$"));

pub(super) static STOP_REQUESTED: LazyLock<Pattern> = LazyLock::new(|| {
    Pattern::new(r"^shutdown command received over socket; (\d+) active session\(s\) will be closed$")
});

pub(super) static PASSIVATED: LazyLock<Pattern> = LazyLock::new(|| {
    Pattern::new(r#"^Passivated idle child sessionId=(\S+) name=("[^"]*"|\S+) idleMinutes=(\d+)$"#)
});

pub(super) static STARTUP_FAILED: LazyLock<Pattern> =
    LazyLock::new(|| Pattern::new(r"^Daemon supervisor startup failed: (.+)$"));

pub(super) static SUPERVISOR_COMMAND: LazyLock<Pattern> =
    LazyLock::new(|| Pattern::new(r"^Supervisor command (\S+) failed: (.+)$"));

pub(super) static DAEMON_COMMAND: LazyLock<Pattern> =
    LazyLock::new(|| Pattern::new(r#"^daemon command "([^"]+)" failed: (.+)$"#));

pub(super) static CATCH_UP: LazyLock<Pattern> = LazyLock::new(|| {
    Pattern::new(
        r"^(?:Failed|could not)(?: to)? catch up (?:snapshot )?client \S+(?: for (\S+))?: (.+)$",
    )
});

pub(super) static HEARTBEATS_LIST: LazyLock<Pattern> =
    LazyLock::new(|| Pattern::new(r"^Could not list heartbeats from a worker: (.+)$"));

pub(super) static RECOVERED: LazyLock<Pattern> = LazyLock::new(|| {
    Pattern::new(r"^Recovered worker (\S+) without replaying uncertain operations: (.+)$")
});

pub(super) static RECOVERED_PLAIN: LazyLock<Pattern> =
    LazyLock::new(|| Pattern::new(r"^Recovered worker (\S+)$"));

pub(super) static ADOPT_FAILED: LazyLock<Pattern> =
    LazyLock::new(|| Pattern::new(r"^Could not adopt worker (\S+): (.+)$"));

pub(super) static RECOVER_FAILED: LazyLock<Pattern> =
    LazyLock::new(|| Pattern::new(r"^Could not recover worker (\S+): (.+)$"));

pub(super) static FAILED_AFTER_RETRIES: LazyLock<Pattern> =
    LazyLock::new(|| Pattern::new(r"^Worker (\S+) failed after three recovery attempts$"));

pub(super) static UNRESPONSIVE: LazyLock<Pattern> = LazyLock::new(|| {
    Pattern::new(r"^Worker (\S+) is unresponsive; parked failed after \d+ probe rounds$")
});

pub(super) static RECLAIMED: LazyLock<Pattern> =
    LazyLock::new(|| Pattern::new(r"^Reclaimed stale registration for stopped worker (\S+)$"));

pub(super) static MIGRATED: LazyLock<Pattern> =
    LazyLock::new(|| Pattern::new(r"^Migrated (\d+) scheduled jobs into session artifacts$"));

pub(super) static REPLACEMENT: LazyLock<Pattern> =
    LazyLock::new(|| Pattern::new(r"^launched replacement supervisor on \S+$"));

pub(super) static WOKE: LazyLock<Pattern> =
    LazyLock::new(|| Pattern::new(r"^Woke session worker for a due scheduled job: \S+$"));

pub(super) static EVICTED_IDLE: LazyLock<Pattern> = LazyLock::new(|| {
    Pattern::new(r"^Evicted idle worker (\S+) root=\S* idleMinutes=(\d+) sessions=(\d+)$")
});

pub(super) static EVICTED_EMPTY: LazyLock<Pattern> = LazyLock::new(|| {
    Pattern::new(r"^Evicted empty session worker (\S+) root=\S+ on last client detach$")
});

pub(super) static AUTH_FAILED: LazyLock<Pattern> =
    LazyLock::new(|| Pattern::new(r"(?i)authentication failed"));

pub(super) static UNKNOWN_SESSION: LazyLock<Pattern> =
    LazyLock::new(|| Pattern::new(r"Unknown active session: (\S+)"));

pub(super) static STACK_FRAME: LazyLock<Pattern> = LazyLock::new(|| Pattern::new(r"^\s*at\s"));

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daemon_status_lines_are_matched() {
        assert!(SUPERVISOR_LISTENING.is_match("Phoenix daemon supervisor gen-1 listening on /s"));
        assert!(WORKER_LISTENING.is_match("Phoenix daemon listening on /s"));
    }

    #[test]
    fn worker_socket_names_are_matched() {
        for name in [
            "phoenix-agent-worker-1-0123456789ab.sock",
            "worker-1-0123456789ab",
        ] {
            assert!(WORKER_SOCKET.is_match(name), "{name} should be recognized");
        }
    }
}
