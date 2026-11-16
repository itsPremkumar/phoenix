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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrashLoop {
    pub detected_at: DateTime<Utc>,
    pub restarts_in_window: u32,
    pub window_seconds: u64,
    pub summary: String,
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

    pub fn clear_crash_loop(&mut self) -> bool {
        let cleared = self.crash_loop.take().is_some();
        if cleared {
            self.updated_at = Some(Utc::now());
        }
        cleared
    }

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
