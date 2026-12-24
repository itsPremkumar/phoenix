use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub const SCHEMA_VERSION: u32 = 1;

pub const MAX_RECORDS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExitRecord {
    pub at: DateTime<Utc>,
    pub attempt: u32,
    pub reason: String,
    pub exit_code: Option<i32>,
    pub signal: Option<i32>,
    pub ran_seconds: u64,
}

impl ExitRecord {
    pub fn describe(&self) -> String {
        match (self.exit_code, self.signal) {
            (Some(code), _) => format!("exit code {code}"),
            (None, Some(signal)) => format!("signal {signal}"),
            (None, None) => "an unknown failure".to_string(),
        }
    }
}

/// A persisted crash-loop marker. `detected_at` is immutable for the life of
/// an engagement so the watchdog's cooldown cannot be reset by a supervisor
/// that briefly looks healthy (SL-04/05).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrashLoop {
    pub detected_at: DateTime<Utc>,
    pub restarts_in_window: u32,
    pub window_seconds: u64,
    pub summary: String,
    /// The single persisted cooldown deadline shared by the supervisor and the
    /// watchdog. Older journals do not have it; callers fall back to deriving
    /// the deadline from `detected_at`.
    #[serde(default)]
    pub cooldown_until: Option<DateTime<Utc>>,
    /// A healthy probe is recorded here, but the marker itself is retained
    /// until `cooldown_until`, so the watchdog keeps standing down.
    #[serde(default)]
    pub recovered_at: Option<DateTime<Utc>>,
}

impl CrashLoop {
    pub fn cooldown_deadline(&self, cooldown_seconds: u64) -> DateTime<Utc> {
        self.cooldown_until.unwrap_or_else(|| {
            self.detected_at + chrono::Duration::seconds(cooldown_seconds as i64)
        })
    }
}

/// The supervisor's own fleet kill-switch engagement (AUTO-03).
///
/// An operator-pinned switch has no supervisor record, so it is never
/// auto-released. A switch we engaged carries a TTL and a healthy-heartbeat
/// streak; only we may release it, and only after both gates are satisfied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KillSwitchEngagement {
    pub engaged_at: DateTime<Utc>,
    pub reason: String,
    pub release_after: DateTime<Utc>,
    #[serde(default)]
    pub operator_pinned: bool,
    #[serde(default)]
    pub healthy_streak: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SupervisorJournal {
    pub schema_version: u32,
    pub supervisor_started_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
    pub total_starts: u64,
    pub restarts: VecDeque<ExitRecord>,
    pub last_exit: Option<ExitRecord>,
    pub crash_loop: Option<CrashLoop>,
    #[serde(default)]
    pub kill_switch: Option<KillSwitchEngagement>,
}

impl Default for SupervisorJournal {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            supervisor_started_at: None,
            updated_at: None,
            total_starts: 0,
            restarts: VecDeque::new(),
            last_exit: None,
            crash_loop: None,
            kill_switch: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct LoadedJournal {
    pub journal: SupervisorJournal,
    pub note: Option<String>,
}

impl SupervisorJournal {
    pub fn load(path: &Path) -> LoadedJournal {
        match std::fs::read_to_string(path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => LoadedJournal {
                journal: SupervisorJournal::default(),
                note: None,
            },
            Err(error) => {
                let note = format!(
                    "the journal at {} could not be read: {error}",
                    path.display()
                );
                let _ = preserve(path);
                LoadedJournal {
                    journal: SupervisorJournal::default(),
                    note: Some(note),
                }
            }
            Ok(contents) => match serde_json::from_str::<SupervisorJournal>(&contents) {
                Ok(journal) if journal.schema_version > SCHEMA_VERSION => {
                    let note = format!(
                        "the journal at {} was written by a newer Phoenix (version {}); it was set aside",
                        path.display(),
                        journal.schema_version
                    );
                    let _ = preserve(path);
                    LoadedJournal {
                        journal: SupervisorJournal::default(),
                        note: Some(note),
                    }
                }
                Ok(journal) => LoadedJournal {
                    journal,
                    note: None,
                },
                Err(error) => {
                    let note = format!(
                        "the journal at {} was damaged and has been set aside: {error}",
                        path.display()
                    );
                    let _ = preserve(path);
                    LoadedJournal {
                        journal: SupervisorJournal::default(),
                        note: Some(note),
                    }
                }
            },
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let serialized = serde_json::to_vec_pretty(self)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
        let temporary = temporary_path(path);
        {
            let mut file = std::fs::File::create(&temporary)?;
            file.write_all(&serialized)?;
            file.sync_all()?;
        }
        std::fs::rename(&temporary, path)?;
        sync_directory(path);
        Ok(())
    }

    pub fn record_start(&mut self, at: DateTime<Utc>) {
        self.total_starts = self.total_starts.saturating_add(1);
        self.supervisor_started_at = Some(at);
        self.updated_at = Some(at);
    }

    pub fn record_exit(&mut self, record: ExitRecord) {
        self.updated_at = Some(record.at);
        self.last_exit = Some(record.clone());
        self.restarts.push_back(record);
        while self.restarts.len() > MAX_RECORDS {
            self.restarts.pop_front();
        }
    }

    pub fn exits_in_window(&self, now: DateTime<Utc>, window_seconds: u64) -> u32 {
        let cutoff = now - chrono::Duration::seconds(window_seconds as i64);
        self.restarts
            .iter()
            .filter(|record| record.at >= cutoff)
            .count() as u32
    }

    /// The marker is only removed explicitly (by an operator or after its
    /// persisted cooldown has elapsed), never on a single healthy probe.
    pub fn clear_crash_loop(&mut self) -> bool {
        let cleared = self.crash_loop.take().is_some();
        if cleared {
            self.updated_at = Some(Utc::now());
        }
        cleared
    }

    /// Record that the server is answering again, while keeping the cooldown
    /// deadline owned by this persisted record.
    pub fn mark_crash_loop_recovered(&mut self, now: DateTime<Utc>) -> bool {
        let Some(crash_loop) = self.crash_loop.as_mut() else {
            return false;
        };
        if crash_loop.recovered_at.is_some() {
            return false;
        }
        crash_loop.recovered_at = Some(now);
        self.updated_at = Some(now);
        true
    }

    pub fn clear_crash_loop_if_expired(
        &mut self,
        now: DateTime<Utc>,
        cooldown_seconds: u64,
    ) -> bool {
        let expired = self
            .crash_loop
            .as_ref()
            .is_some_and(|crash_loop| now >= crash_loop.cooldown_deadline(cooldown_seconds));
        if expired {
            self.crash_loop = None;
            self.updated_at = Some(now);
        }
        expired
    }

    /// Detect (or keep) a crash loop. An existing marker inside its persisted
    /// cooldown is returned unchanged: a fresh burst of exits must not slide
    /// the deadline that the watchdog is already honoring.
    pub fn detect_crash_loop(
        &mut self,
        now: DateTime<Utc>,
        max_restarts: u32,
        window_seconds: u64,
        cooldown_seconds: u64,
    ) -> Option<CrashLoop> {
        if let Some(existing) = &self.crash_loop {
            if now < existing.cooldown_deadline(cooldown_seconds) {
                return Some(existing.clone());
            }
        }
        let count = self.exits_in_window(now, window_seconds);
        if count <= max_restarts {
            self.crash_loop = None;
            return None;
        }
        let last = self
            .last_exit
            .as_ref()
            .map(|record| record.describe())
            .unwrap_or_else(|| "an unknown failure".to_string());
        let summary = format!(
            "the server failed {count} times in {window_seconds}s and was last seen failing with {last}; \
             the supervisor stopped restarting it so the cause is visible"
        );
        let crash_loop = CrashLoop {
            detected_at: now,
            restarts_in_window: count,
            window_seconds,
            summary,
            cooldown_until: Some(now + chrono::Duration::seconds(cooldown_seconds as i64)),
            recovered_at: None,
        };
        self.crash_loop = Some(crash_loop.clone());
        self.updated_at = Some(now);
        Some(crash_loop)
    }

    /// Persist a crash-loop marker for a terminal decision that did not come
    /// from the time window (the consecutive-failure bound). It behaves like
    /// a window-detected marker: status reports `crash_looped` and the
    /// watchdog stands down until the cooldown has elapsed.
    pub fn record_crash_loop(
        &mut self,
        now: DateTime<Utc>,
        failures: u32,
        window_seconds: u64,
        cooldown_seconds: u64,
        summary: String,
    ) -> CrashLoop {
        let crash_loop = CrashLoop {
            detected_at: now,
            restarts_in_window: failures,
            window_seconds,
            summary,
            cooldown_until: Some(now + chrono::Duration::seconds(cooldown_seconds as i64)),
            recovered_at: None,
        };
        self.crash_loop = Some(crash_loop.clone());
        self.updated_at = Some(now);
        crash_loop
    }

    /// Record a supervisor-owned kill-switch engagement with its TTL.
    pub fn engage_kill_switch(
        &mut self,
        now: DateTime<Utc>,
        reason: impl Into<String>,
        ttl: chrono::Duration,
        operator_pinned: bool,
    ) {
        self.kill_switch = Some(KillSwitchEngagement {
            engaged_at: now,
            reason: reason.into(),
            release_after: now + ttl,
            operator_pinned,
            healthy_streak: 0,
        });
        self.updated_at = Some(now);
    }

    pub fn clear_kill_switch(&mut self, now: DateTime<Utc>) -> bool {
        let cleared = self.kill_switch.take().is_some();
        if cleared {
            self.updated_at = Some(now);
        }
        cleared
    }

    pub fn record_kill_switch_health(&mut self, now: DateTime<Utc>, streak: u32) {
        if let Some(engagement) = self.kill_switch.as_mut() {
            engagement.healthy_streak = streak;
            self.updated_at = Some(now);
        }
    }
}

fn temporary_path(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_default();
    name.push(".tmp");
    path.with_file_name(name)
}

fn preserve(path: &Path) -> std::io::Result<PathBuf> {
    let mut name = path
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_default();
    name.push(format!(".damaged-{}", Utc::now().timestamp()));
    let target = path.with_file_name(name);
    std::fs::rename(path, &target)?;
    Ok(target)
}

#[cfg(unix)]
fn sync_directory(path: &Path) {
    if let Some(parent) = path.parent() {
        if let Ok(directory) = std::fs::File::open(parent) {
            let _ = directory.sync_all();
        }
    }
}

#[cfg(not(unix))]
fn sync_directory(_path: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn journal() -> SupervisorJournal {
        SupervisorJournal::default()
    }

    /// Seed the exit window the way the supervisor does: `detect_crash_loop`
    /// only fires when the recorded exits exceed the restart budget.
    fn record_failures(journal: &mut SupervisorJournal, at: DateTime<Utc>, count: usize) {
        for attempt in 1..=count {
            journal.record_exit(ExitRecord {
                at,
                attempt: attempt as u32,
                reason: "the server crashed in the test".to_string(),
                exit_code: Some(1),
                signal: None,
                ran_seconds: 1,
            });
        }
    }

    #[test]
    fn a_healthy_probe_keeps_the_crash_loop_marker_until_the_deadline() {
        let mut journal = journal();
        let now = Utc::now();
        record_failures(&mut journal, now, 3);
        journal
            .detect_crash_loop(now, 2, 300, 600)
            .expect("a crash loop");
        assert!(journal.mark_crash_loop_recovered(now));
        assert!(
            journal.crash_loop.is_some(),
            "a healthy probe must not clear the persisted cooldown"
        );
        assert!(!journal.clear_crash_loop_if_expired(now, 600));
        let after = now + chrono::Duration::seconds(601);
        assert!(journal.clear_crash_loop_if_expired(after, 600));
        assert!(journal.crash_loop.is_none());
    }

    #[test]
    fn a_new_burst_does_not_slide_an_active_cooldown() {
        let mut journal = journal();
        let now = Utc::now();
        record_failures(&mut journal, now, 3);
        let first = journal
            .detect_crash_loop(now, 2, 300, 600)
            .expect("a crash loop");
        record_failures(&mut journal, now + chrono::Duration::seconds(30), 3);
        let second = journal
            .detect_crash_loop(now + chrono::Duration::seconds(30), 2, 300, 600)
            .expect("the existing crash loop");
        assert_eq!(first.cooldown_until, second.cooldown_until);
    }

    #[test]
    fn a_terminal_failure_streak_records_a_cooldown_marker() {
        let mut journal = journal();
        let now = Utc::now();
        let crash_loop =
            journal.record_crash_loop(now, 11, 300, 600, "eleven identical failures".into());
        assert_eq!(journal.crash_loop.as_ref(), Some(&crash_loop));
        assert_eq!(crash_loop.restarts_in_window, 11);
        assert_eq!(
            crash_loop.cooldown_until,
            Some(now + chrono::Duration::seconds(600))
        );
        // The marker is independent of the exit records the window counts.
        assert_eq!(journal.exits_in_window(now, 300), 0);
    }

    #[test]
    fn a_kill_switch_engagement_carries_ttl_and_reason() {
        let mut journal = journal();
        let now = Utc::now();
        journal.engage_kill_switch(now, "crash loop", chrono::Duration::seconds(600), false);
        let engagement = journal.kill_switch.as_ref().expect("an engagement");
        assert_eq!(engagement.reason, "crash loop");
        assert_eq!(
            engagement.release_after,
            now + chrono::Duration::seconds(600)
        );
        assert!(!engagement.operator_pinned);
        journal.record_kill_switch_health(now, 3);
        assert_eq!(journal.kill_switch.as_ref().unwrap().healthy_streak, 3);
        assert!(journal.clear_kill_switch(now));
        assert!(journal.kill_switch.is_none());
    }

    #[test]
    fn a_journal_round_trip_keeps_the_new_fields() {
        let mut journal = journal();
        let now = Utc::now();
        journal.detect_crash_loop(now, 2, 300, 600);
        journal.engage_kill_switch(now, "crash loop", chrono::Duration::seconds(600), false);
        let dir = tempfile::tempdir().expect("a temporary directory");
        let path = dir.path().join("journal.json");
        journal.save(&path).expect("save");
        let loaded = SupervisorJournal::load(&path).journal;
        assert_eq!(loaded.crash_loop, journal.crash_loop);
        assert_eq!(loaded.kill_switch, journal.kill_switch);
    }
}
