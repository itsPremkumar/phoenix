//! The supervisor's durable journal.
//!
//! The journal is the only thing that survives the supervisor itself. It answers the
//! question a service has to answer after an unexpected stop: *what happened before?*
//!
//! Two properties matter. The write is atomic, so a power cut never leaves a half
//! written journal that cannot be read. And the write is durable, so the record of a
//! crash is still there after the machine has been rebooted — which is the only moment
//! it is actually worth having.
//!
//! The journal is also how a crash loop is detected across supervisor restarts. A
//! supervisor that trips its own crash-loop bound and stops is useless if the operating
//! system starts it again and it starts the loop from scratch.

use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// The journal format version.
///
/// A journal written by a newer Phoenix is moved aside rather than guessed at.
pub const SCHEMA_VERSION: u32 = 1;

/// How many exit records the journal keeps.
pub const MAX_RECORDS: usize = 64;

/// One exit of the supervised process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExitRecord {
    /// When the process exited.
    pub at: DateTime<Utc>,
    /// How many times the process had been started when it exited.
    pub attempt: u32,
    /// Why the supervisor considers this exit notable.
    pub reason: String,
    /// The exit code, when the process exited on its own.
    pub exit_code: Option<i32>,
    /// The signal that ended the process, when a signal did.
    pub signal: Option<i32>,
    /// How long the process lived, in seconds.
    pub ran_seconds: u64,
}

impl ExitRecord {
    /// A short, human-readable description of how the process ended.
    pub fn describe(&self) -> String {
        match (self.exit_code, self.signal) {
            (Some(code), _) => format!("exit code {code}"),
            (None, Some(signal)) => format!("signal {signal}"),
            (None, None) => "an unknown failure".to_string(),
        }
    }
}

/// A crash loop: the process failed to stay up, repeatedly, inside the window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrashLoop {
    /// When the loop was detected.
    pub detected_at: DateTime<Utc>,
    /// How many exits happened inside the window.
    pub restarts_in_window: u32,
    /// The window the exits were counted in, in seconds.
    pub window_seconds: u64,
    /// What the operator should look at.
    pub summary: String,
}

/// The supervisor's durable state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SupervisorJournal {
    /// The journal format version.
    pub schema_version: u32,
    /// When the supervisor that wrote this journal started.
    pub supervisor_started_at: Option<DateTime<Utc>>,
    /// When the journal was last written.
    pub updated_at: Option<DateTime<Utc>>,
    /// How many times the supervised process has been started, in total.
    pub total_starts: u64,
    /// The recorded exits, oldest first.
    pub restarts: VecDeque<ExitRecord>,
    /// The last exit, for the report.
    pub last_exit: Option<ExitRecord>,
    /// The crash loop, when one was detected.
    pub crash_loop: Option<CrashLoop>,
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
        }
    }
}

/// The journal as it was found on disk, and what was done with it.
#[derive(Debug, Clone)]
pub struct LoadedJournal {
    /// The journal itself. A journal that could not be read is replaced by an empty one.
    pub journal: SupervisorJournal,
    /// A note about the journal that was found, for the operator.
    pub note: Option<String>,
}

impl SupervisorJournal {
    /// Read the journal from a file.
    ///
    /// A journal that is missing, unreadable or written by a newer version is replaced
    /// by an empty one, and the reason is reported. A supervisor that refuses to start
    /// because its own bookkeeping is damaged is a supervisor that cannot heal the
    /// thing it exists to heal.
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

    /// Write the journal to a file, atomically.
    ///
    /// The journal is written to a temporary file, flushed to the disk, and then moved
    /// into place. A reader therefore sees either the old journal or the new one, never
    /// half of each.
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

    /// Record that the supervised process was started.
    pub fn record_start(&mut self, at: DateTime<Utc>) {
        self.total_starts = self.total_starts.saturating_add(1);
        self.supervisor_started_at = Some(at);
        self.updated_at = Some(at);
    }

    /// Record that the supervised process exited.
    pub fn record_exit(&mut self, record: ExitRecord) {
        self.updated_at = Some(record.at);
        self.last_exit = Some(record.clone());
        self.restarts.push_back(record);
        while self.restarts.len() > MAX_RECORDS {
            self.restarts.pop_front();
        }
    }

    /// How many exits are recorded inside the window that ends at `now`.
    ///
    /// The window is measured from the record's own timestamp, so a supervisor that was
    /// stopped for an hour does not count the exits from before the stop.
    pub fn exits_in_window(&self, now: DateTime<Utc>, window_seconds: u64) -> u32 {
        let cutoff = now - chrono::Duration::seconds(window_seconds as i64);
        self.restarts
            .iter()
            .filter(|record| record.at >= cutoff)
            .count() as u32
    }

    /// Clear the crash-loop marker.
    ///
    /// A crash loop is a statement about the supervisor that stopped. Once a later
    /// supervisor has started the server and seen it answer a health probe, the
    /// statement is out of date: leaving it in place would make every report — and the
    /// watchdog's cooldown — talk about a failure that has already been repaired.
    /// Returns whether a marker was cleared.
    pub fn clear_crash_loop(&mut self) -> bool {
        let cleared = self.crash_loop.take().is_some();
        if cleared {
            self.updated_at = Some(Utc::now());
        }
        cleared
    }

    /// Detect a crash loop and record it.
    ///
    /// A crash loop is a bound, not a guess: the process failed to stay up, again and
    /// again, inside the window. `max_restarts` is how many restarts are allowed
    /// inside the window; the failure that exceeds it is the crash loop. When the
    /// bound is reached the supervisor stops restarting and says so, because a
    /// supervisor that restarts a broken process forever hides the break from the
    /// person who could fix it.
    pub fn detect_crash_loop(
        &mut self,
        now: DateTime<Utc>,
        max_restarts: u32,
        window_seconds: u64,
    ) -> Option<CrashLoop> {
        let count = self.exits_in_window(now, window_seconds);
        if count <= max_restarts {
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
        };
        self.crash_loop = Some(crash_loop.clone());
        self.updated_at = Some(now);
        Some(crash_loop)
    }
}

/// The temporary file the journal is written to before it is moved into place.
fn temporary_path(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_default();
    name.push(".tmp");
    path.with_file_name(name)
}

/// Move a damaged journal aside, so the evidence is not thrown away.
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

/// Flush the directory entry, so the rename survives a power cut.
#[cfg(unix)]
fn sync_directory(path: &Path) {
    if let Some(parent) = path.parent() {
        if let Ok(directory) = std::fs::File::open(parent) {
            let _ = directory.sync_all();
        }
    }
}

/// On Windows the directory entry is flushed by the rename itself.
#[cfg(not(unix))]
fn sync_directory(_path: &Path) {}
