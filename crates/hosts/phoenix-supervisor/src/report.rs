use serde::{Deserialize, Serialize};

use crate::health::{HealthReport, HealthState};
use crate::journal::{CrashLoop, SupervisorJournal};
use crate::state::{PidRecord, ServicePaths};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceState {
    Running,
    Stopped,
    Registered,
    CrashLooped,
    Unknown,
}

impl ServiceState {
    pub fn as_str(&self) -> &'static str {
        match self {
            ServiceState::Running => "running",
            ServiceState::Stopped => "stopped",
            ServiceState::Registered => "registered",
            ServiceState::CrashLooped => "crash_looped",
            ServiceState::Unknown => "unknown",
        }
    }

    pub fn needs_attention(&self) -> bool {
        matches!(self, ServiceState::CrashLooped | ServiceState::Unknown)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceReport {
    pub state: ServiceState,
    pub supervisor_pid: Option<u32>,
    pub server_pid: Option<u32>,
    pub started_at: Option<chrono::DateTime<chrono::Utc>>,
    pub uptime_seconds: Option<u64>,
    pub total_starts: u64,
    pub last_exit: Option<crate::journal::ExitRecord>,
    pub crash_loop: Option<CrashLoop>,
    pub health: Option<HealthReport>,
    #[serde(default)]
    pub heartbeat_age_seconds: Option<u64>,
    #[serde(default)]
    pub watchdog_registered: Option<bool>,
    /// AUTO-03: true while the fleet kill switch suppresses autopilot ticks.
    #[serde(default)]
    pub autopilot_suppressed: Option<bool>,
    pub autostart: bool,
    pub registration: Option<String>,
    pub journal_path: String,
    pub log_dir: String,
    pub notes: Vec<String>,
}

impl ServiceReport {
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
        let running = supervisor_pid.is_some_and(crate::state::process_is_alive);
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
            autopilot_suppressed: Some(loaded.journal.kill_switch.is_some()),
            autostart,
            registration: None,
            journal_path: paths.journal_file.display().to_string(),
            log_dir: paths.log_dir.display().to_string(),
            notes,
        }
    }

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
        if let Some(suppressed) = self.autopilot_suppressed {
            out.push_str(&format!(
                "autopilot: {}\n",
                if suppressed { "suppressed" } else { "active" }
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

pub fn health_is_healthy(report: &HealthReport) -> bool {
    report.state == HealthState::Healthy
}
