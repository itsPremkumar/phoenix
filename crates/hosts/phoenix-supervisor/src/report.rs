//! What the service reports about itself.
//!
//! The report is the answer to the question an operator asks when the service is not
//! behaving: *is it running, and if not, what stopped it?* It is read from the files
//! the service writes, so it works when the service is down — which is exactly when it
//! is needed.

use serde::{Deserialize, Serialize};

use crate::health::{HealthReport, HealthState};
use crate::journal::{CrashLoop, SupervisorJournal};
use crate::state::{PidRecord, ServicePaths};

/// What the service is doing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceState {
    /// The supervisor is running.
    Running,
    /// The supervisor is not running, and nothing says it should be.
    Stopped,
    /// The supervisor is not running, but it is registered to start by itself.
    Registered,
    /// The supervisor is not running because it refused to restart a broken server.
    CrashLooped,
    /// The state could not be determined.
    Unknown,
}

impl ServiceState {
    /// The stable label used in reports.
    pub fn as_str(&self) -> &'static str {
        match self {
            ServiceState::Running => "running",
            ServiceState::Stopped => "stopped",
            ServiceState::Registered => "registered",
            ServiceState::CrashLooped => "crash_looped",
            ServiceState::Unknown => "unknown",
        }
    }

    /// Whether the service is in a state an operator has to look at.
    pub fn needs_attention(&self) -> bool {
        matches!(self, ServiceState::CrashLooped | ServiceState::Unknown)
    }
}

/// The report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceReport {
    /// What the service is doing.
    pub state: ServiceState,
    /// The supervisor's process identifier, when it is running.
    pub supervisor_pid: Option<u32>,
    /// The supervised server's process identifier, when it is running.
    pub server_pid: Option<u32>,
    /// When the supervisor started.
    pub started_at: Option<chrono::DateTime<chrono::Utc>>,
    /// How long the supervisor has been running, in seconds.
    pub uptime_seconds: Option<u64>,
    /// How many times the server has been started, in total.
    pub total_starts: u64,
    /// The last exit of the server.
    pub last_exit: Option<crate::journal::ExitRecord>,
    /// The crash loop, when one was detected.
    pub crash_loop: Option<CrashLoop>,
    /// What the health probe found, when it was run.
    pub health: Option<HealthReport>,
    /// How long ago the supervisor last refreshed its heartbeat, in seconds.
    ///
    /// `None` means the heartbeat is missing or unreadable. The watchdog treats that as
    /// unknown rather than as a failure, so the report says so instead of implying one.
    #[serde(default)]
    pub heartbeat_age_seconds: Option<u64>,
    /// Whether the operating system watchdog is registered, when that applies.
    #[serde(default)]
    pub watchdog_registered: Option<bool>,
    /// Whether the service is registered to start by itself.
    pub autostart: bool,
    /// The registration the service uses, when there is one.
    pub registration: Option<String>,
    /// Where the journal is.
    pub journal_path: String,
    /// Where the logs are.
    pub log_dir: String,
    /// The notes about anything that needed attention.
    pub notes: Vec<String>,
}

impl ServiceReport {
    /// Read the report from the files the service writes.
    ///
    /// The report is read, not computed from a running process, so it says something
    /// useful when the service is down.
    pub fn read(paths: &ServicePaths, autostart: bool) -> Self {
        let mut notes = Vec::new();
        let loaded = SupervisorJournal::load(&paths.journal_file);
        if let Some(note) = loaded.note {
            notes.push(note);
        }
        let (record, note) = PidRecord::load(&paths.pid_file);
        if let Some(note) = note {
            notes.push(note);
        }
        let supervisor_pid = record.as_ref().map(|record| record.pid);
        let server_pid = record.as_ref().and_then(|record| record.server_pid);
        let started_at = record.as_ref().map(|record| record.started_at);
        let running = supervisor_pid.is_some_and(crate::state::process_is_phoenix);
        let state = if running {
            ServiceState::Running
        } else if loaded.journal.crash_loop.is_some() {
            ServiceState::CrashLooped
        } else if autostart {
            ServiceState::Registered
        } else {
            ServiceState::Stopped
        };
        let uptime_seconds = started_at.and_then(|started| {
            let elapsed = chrono::Utc::now().signed_duration_since(started);
            elapsed.num_seconds().try_into().ok()
        });
        Self {
            state,
            supervisor_pid: running.then_some(supervisor_pid.unwrap_or_default()),
            server_pid: running.then_some(server_pid.unwrap_or_default()),
            started_at,
            uptime_seconds,
            total_starts: loaded.journal.total_starts,
            last_exit: loaded.journal.last_exit.clone(),
            crash_loop: loaded.journal.crash_loop.clone(),
            health: None,
            heartbeat_age_seconds: crate::state::heartbeat_age(paths).map(|age| age.as_secs()),
            watchdog_registered: None,
            autostart,
            registration: None,
            journal_path: paths.journal_file.display().to_string(),
            log_dir: paths.log_dir.display().to_string(),
            notes,
        }
    }

    /// The report as a human-readable block of text.
    pub fn render(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("state:     {}\n", self.state.as_str()));
        if let Some(pid) = self.supervisor_pid {
            out.push_str(&format!("supervisor: pid {pid}\n"));
        }
        if let Some(pid) = self.server_pid {
            out.push_str(&format!("server:    pid {pid}\n"));
        }
        if let Some(uptime) = self.uptime_seconds {
            out.push_str(&format!("uptime:    {uptime}s\n"));
        }
        match self.heartbeat_age_seconds {
            Some(age) => out.push_str(&format!("heartbeat: {age}s ago\n")),
            None => out.push_str("heartbeat: unknown\n"),
        }
        if let Some(registered) = self.watchdog_registered {
            out.push_str(&format!(
                "watchdog:  {}\n",
                if registered {
                    "registered"
                } else {
                    "not registered"
                }
            ));
        }
        out.push_str(&format!("starts:    {}\n", self.total_starts));
        if let Some(health) = &self.health {
            out.push_str(&format!(
                "health:    {} ({})\n",
                health.state.as_str(),
                health.detail
            ));
        }
        if let Some(exit) = &self.last_exit {
            out.push_str(&format!(
                "last exit: {} after {}s\n",
                exit.describe(),
                exit.ran_seconds
            ));
        }
        if let Some(crash_loop) = &self.crash_loop {
            out.push_str(&format!("crash loop: {}\n", crash_loop.summary));
        }
        out.push_str(&format!("journal:   {}\n", self.journal_path));
        out.push_str(&format!("logs:      {}\n", self.log_dir));
        for note in &self.notes {
            out.push_str(&format!("note:      {note}\n"));
        }
        out
    }
}

/// The health of a server, as a probe saw it.
pub fn health_is_healthy(report: &HealthReport) -> bool {
    report.state == HealthState::Healthy
}
