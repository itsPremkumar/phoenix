use std::time::Duration;

pub const FOREGROUND_SHELL_MAX_DURATION: Duration = Duration::from_secs(5);

pub const BACKGROUND_JOB_HARD_TIMEOUT: Duration = Duration::from_secs(30 * 60);

pub const PREPARE_WORKTREE_TIMEOUT: Duration = Duration::from_secs(10 * 60);

pub const PASS_INTERVAL: Duration = Duration::from_secs(2);

pub const DEFAULT_WORKER_CONCURRENCY: usize = 4;

pub const RESERVED_HUMAN_SLOT_COUNT: usize = 1;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SuperagentLimits {
    pub max_worker_slots: usize,
    pub reserved_human_slots: usize,
    pub foreground_shell_seconds: u64,
    pub background_job_timeout_seconds: u64,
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
