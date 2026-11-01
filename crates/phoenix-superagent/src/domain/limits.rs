//! Concurrency, execution, and timeout limits for Phoenix Superagent.

use std::time::Duration;

/// Maximum duration a foreground shell command may run before being transitioned
/// to a background job, freeing the agent turn loop to receive incoming events.
pub const FOREGROUND_SHELL_MAX_DURATION: Duration = Duration::from_secs(5);

/// Hard ceiling for background jobs before the watchdog terminates the process.
pub const BACKGROUND_JOB_HARD_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// Maximum duration for repository worktree preparation (e.g. `git worktree add`).
pub const PREPARE_WORKTREE_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// Periodic evaluation pass interval.
pub const PASS_INTERVAL: Duration = Duration::from_secs(2);

/// Default normal worker slot concurrency pool size.
pub const DEFAULT_WORKER_CONCURRENCY: usize = 4;

/// Reserved slot for human wakeups, ensuring humans are never blocked by background work.
pub const RESERVED_HUMAN_SLOT_COUNT: usize = 1;

/// Execution and concurrency configuration.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SuperagentLimits {
    /// Number of concurrent background worker slots.
    pub max_worker_slots: usize,
    /// One extra slot reserved exclusively for human messages or status queries.
    pub reserved_human_slots: usize,
    /// Shell command foreground timeout before offload (default 5s).
    pub foreground_shell_seconds: u64,
    /// Background job execution timeout before forced kill (default 1800s / 30m).
    pub background_job_timeout_seconds: u64,
    /// Worktree prepare timeout (default 600s / 10m).
    pub prepare_timeout_seconds: u64,
}

impl Default for SuperagentLimits {
    fn default() -> Self {
        Self {
            max_worker_slots: DEFAULT_WORKER_CONCURRENCY,
            reserved_human_slots: RESERVED_HUMAN_SLOT_COUNT,
            foreground_shell_seconds: FOREGROUND_SHELL_MAX_DURATION.as_secs(),
            background_job_timeout_seconds: BACKGROUND_JOB_HARD_TIMEOUT.as_secs(),
            prepare_timeout_seconds: PREPARE_WORKTREE_TIMEOUT.as_secs(),
        }
    }
}
