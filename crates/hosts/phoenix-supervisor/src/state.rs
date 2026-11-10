//! Where the always-on service keeps its state, and how it proves it is the only one.
//!
//! Three files live in the service directory:
//!
//! * the **pid file**, which says which process is the supervisor;
//! * the **lock file**, which stops a second supervisor from starting;
//! * the **journal**, which says what happened.
//!
//! The lock is the important one. Two supervisors watching the same server would fight:
//! both would see the server die and both would start it, and the operator would be
//! looking at a port that is bound by whichever process won the race, with two
//! journals disagreeing about what happened.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// The name of the service, used for the pid file and the generated unit.
pub const SERVICE_NAME: &str = "phoenix";

/// Where the service keeps its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServicePaths {
    /// The Phoenix state directory.
    pub home: PathBuf,
    /// The directory the service state lives in.
    pub service_dir: PathBuf,
    /// The file that names the running supervisor.
    pub pid_file: PathBuf,
    /// The file the supervisor locks while it runs.
    pub lock_file: PathBuf,
    /// The file that asks the supervisor to stop.
    pub stop_request_file: PathBuf,
    /// The supervisor's journal.
    pub journal_file: PathBuf,
    /// The file the supervisor refreshes while it is alive.
    ///
    /// A live process and a responsive process are different questions. The heartbeat
    /// is what lets the watchdog tell a supervisor that is working from one that is
    /// present but stuck, without asking the process itself.
    pub heartbeat_file: PathBuf,
    /// The directory the service logs are written to.
    pub log_dir: PathBuf,
    /// The file the supervisor writes its own log to.
    pub supervisor_log: PathBuf,
    /// The file the supervised server writes its output to.
    pub server_log: PathBuf,
}

impl ServicePaths {
    /// Build the paths for a state directory.
    pub fn new(home: PathBuf) -> Self {
        let service_dir = home.join("service");
        let log_dir = home.join("logs");
        Self {
            pid_file: service_dir.join("supervisor.pid"),
            lock_file: service_dir.join("supervisor.lock"),
            stop_request_file: service_dir.join("stop.request"),
            journal_file: service_dir.join("journal.json"),
            heartbeat_file: service_dir.join("supervisor.heartbeat"),
            supervisor_log: log_dir.join("supervisor.log"),
            server_log: log_dir.join("server.log"),
            service_dir,
            log_dir,
            home,
        }
    }

    /// Build the paths for a state directory, with the log directory overridden.
    pub fn with_log_dir(home: PathBuf, log_dir: PathBuf) -> Self {
        let mut paths = Self::new(home);
        paths.supervisor_log = log_dir.join("supervisor.log");
        paths.server_log = log_dir.join("server.log");
        paths.log_dir = log_dir;
        paths
    }

    /// Create the directories the service writes into.
    pub fn ensure_directories(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.service_dir)?;
        std::fs::create_dir_all(&self.log_dir)?;
        Ok(())
    }
}

/// The Phoenix state directory.
///
/// The environment variable wins, so a test or a second installation can be pointed at
/// its own directory. Otherwise the platform convention applies.
pub fn state_home() -> PathBuf {
    if let Ok(home) = std::env::var("PHOENIX_HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home);
        }
    }
    if cfg!(windows) {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return PathBuf::from(appdata).join("phoenix");
        }
    }
    if let Ok(state) = std::env::var("XDG_STATE_HOME") {
        if !state.trim().is_empty() {
            return PathBuf::from(state).join("phoenix");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home)
            .join(".local")
            .join("state")
            .join("phoenix");
    }
    PathBuf::from(".phoenix")
}

/// The record the pid file holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PidRecord {
    /// The supervisor's process identifier.
    pub pid: u32,
    /// When the supervisor started.
    pub started_at: chrono::DateTime<chrono::Utc>,
    /// The Phoenix version that wrote the record.
    pub version: String,
    /// The pid of the supervised server, when one is running.
    #[serde(default)]
    pub server_pid: Option<u32>,
}

impl PidRecord {
    /// Write the record to the pid file, atomically.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let serialized = serde_json::to_vec_pretty(self)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
        let temporary = path.with_extension("pid.tmp");
        std::fs::write(&temporary, serialized)?;
        std::fs::rename(&temporary, path)?;
        Ok(())
    }

    /// Read the pid file.
    ///
    /// A pid file that is missing, unreadable or damaged is reported as absent, and the
    /// reason is returned with it. A damaged pid file must not stop the service from
    /// starting.
    pub fn load(path: &Path) -> (Option<PidRecord>, Option<String>) {
        match std::fs::read_to_string(path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (None, None),
            Err(error) => (
                None,
                Some(format!(
                    "the pid file at {} could not be read: {error}",
                    path.display()
                )),
            ),
            Ok(contents) => match serde_json::from_str::<PidRecord>(&contents) {
                Ok(record) => (Some(record), None),
                Err(error) => (
                    None,
                    Some(format!(
                        "the pid file at {} was damaged: {error}",
                        path.display()
                    )),
                ),
            },
        }
    }

    /// Remove the pid file.
    pub fn remove(path: &Path) {
        let _ = std::fs::remove_file(path);
    }
}

/// The lock that stops a second supervisor from running.
#[derive(Debug)]
pub struct InstanceLock {
    path: PathBuf,
    /// The lock is held for as long as this value lives.
    _file: std::fs::File,
}

impl InstanceLock {
    /// Take the lock.
    ///
    /// The lock file is created with the exclusive-create flag, which is atomic on every
    /// platform Phoenix runs on. When another supervisor holds the lock this fails, and
    /// the caller reports the pid that holds it.
    pub fn acquire(path: &Path) -> std::io::Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        match options.open(path) {
            Ok(mut file) => {
                use std::io::Write;
                let _ = writeln!(file, "{}", std::process::id());
                let _ = file.sync_all();
                Ok(Self {
                    path: path.to_path_buf(),
                    _file: file,
                })
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                let holder_pid = std::fs::read_to_string(path)
                    .ok()
                    .and_then(|contents| contents.trim().parse::<u32>().ok());
                // A crash, a power loss or a forced kill leaves the file behind, and the
                // recorded pid may already be gone or may now name an unrelated process.
                // Treating the file's existence as proof of a running supervisor would
                // then lock Phoenix out forever, so the recorded pid decides: if it no
                // longer names Phoenix, the lock is stale and may be reclaimed once.
                if let Some(pid) = holder_pid {
                    if !process_is_phoenix(pid) {
                        let _ = std::fs::remove_file(path);
                        return Self::acquire(path);
                    }
                }
                let holder = holder_pid
                    .map(|pid| format!("the supervisor {pid} is already running"))
                    .unwrap_or_else(|| "another supervisor is already running".to_string());
                Err(std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    format!("{holder} (lock: {})", path.display()),
                ))
            }
            Err(error) => Err(error),
        }
    }

    /// The lock file's path.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        // The lock is a file that only this supervisor knows about. Removing it on the
        // way out means the next supervisor can take it without waiting for a stale
        // file to be noticed.
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Ask the running supervisor to stop.
///
/// A file is used rather than a signal because a signal is not always available: a
/// service manager on Windows has no way to send one, and an operator on a machine
/// without `kill` has no way to send one either. The supervisor looks for the file on
/// every tick, so the request is honoured within a fraction of a second.
pub fn request_stop(paths: &ServicePaths) -> std::io::Result<()> {
    if let Some(parent) = paths.stop_request_file.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(
        &paths.stop_request_file,
        format!("{}\n", chrono::Utc::now().to_rfc3339()),
    )
}

/// Clear a stop request, so a supervisor that starts later is not stopped by a request
/// that was made for the supervisor before it.
pub fn clear_stop_request(paths: &ServicePaths) {
    let _ = std::fs::remove_file(&paths.stop_request_file);
}

/// Whether the supervisor has been asked to stop.
pub fn stop_requested(paths: &ServicePaths) -> bool {
    paths.stop_request_file.is_file()
}

/// Record that the supervisor is alive.
///
/// The timestamp is written as text rather than read from the file's modification
/// time: modification times are coarse on some filesystems, can be copied with the
/// file, and cannot be asserted on in a unit test without changing the clock.
pub fn write_heartbeat(paths: &ServicePaths) -> std::io::Result<()> {
    if let Some(parent) = paths.heartbeat_file.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(
        &paths.heartbeat_file,
        format!("{}\n", chrono::Utc::now().timestamp_millis()),
    )
}

/// How long ago the supervisor last recorded a heartbeat.
///
/// A missing or damaged heartbeat returns `None`. The watchdog treats that as
/// "unknown", not as "hung": an older supervisor that predates the heartbeat, or a
/// file that was removed, must not be killed on the strength of a missing file.
pub fn heartbeat_age(paths: &ServicePaths) -> Option<Duration> {
    let raw = std::fs::read_to_string(&paths.heartbeat_file).ok()?;
    let stamp = raw.trim().parse::<i64>().ok()?;
    let now = chrono::Utc::now().timestamp_millis();
    let age_ms = now.saturating_sub(stamp);
    u64::try_from(age_ms).ok().map(Duration::from_millis)
}

/// Whether the supervisor has stopped refreshing its heartbeat.
pub fn heartbeat_is_stale(paths: &ServicePaths, stale_after: Duration) -> bool {
    heartbeat_age(paths).is_some_and(|age| age > stale_after)
}

/// Remove the heartbeat, for a caller that is about to replace the supervisor.
pub fn clear_heartbeat(paths: &ServicePaths) {
    let _ = std::fs::remove_file(&paths.heartbeat_file);
}

/// Whether a process is still running.
///
/// The check is a lookup in the operating system's process table, so it answers the
/// question the pid file is actually asking: is the number in the file still a live
/// process, or is it a number the operating system has since handed to something else?
pub fn process_is_alive(pid: u32) -> bool {
    phoenix_vitals::process_exists(pid)
}

/// Whether a recorded pid still names a Phoenix process.
///
/// A pid is not an identity: once a process exits the operating system may hand the
/// number to something else. The name is checked before a recorded pid is trusted to
/// hold the service lock, be killed as a hung supervisor, or be stopped as an orphaned
/// server. An unreadable name is treated as "not Phoenix", which fails safe: a process
/// Phoenix cannot identify is left alone rather than signalled.
///
/// The shipped binary is `phoenix` (`phoenix.exe` on Windows). Cargo adds a `-`/`_`
/// suffix to the workspace test binaries, which run the same code, so those names are
/// accepted as well.
pub fn process_is_phoenix(pid: u32) -> bool {
    phoenix_vitals::process_name(pid)
        .as_deref()
        .is_some_and(process_name_is_phoenix)
}

/// The name rule behind [`process_is_phoenix`], split out so it can be tested without
/// depending on the name the test harness gave this process.
fn process_name_is_phoenix(name: &str) -> bool {
    let name = name.trim().to_ascii_lowercase();
    let stem = name.strip_suffix(".exe").unwrap_or(&name);
    stem == "phoenix" || stem.starts_with("phoenix-") || stem.starts_with("phoenix_")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> (tempfile::TempDir, ServicePaths) {
        let dir = tempfile::tempdir().expect("temporary directory");
        let paths = ServicePaths::new(dir.path().to_path_buf());
        paths.ensure_directories().expect("service directories");
        (dir, paths)
    }

    #[test]
    fn a_written_heartbeat_is_fresh() {
        let (_dir, paths) = paths();
        write_heartbeat(&paths).expect("write");
        let age = heartbeat_age(&paths).expect("age");
        assert!(age < Duration::from_secs(5), "age was {age:?}");
        assert!(!heartbeat_is_stale(&paths, Duration::from_secs(60)));
    }

    #[test]
    fn an_old_heartbeat_is_stale() {
        let (_dir, paths) = paths();
        let old = chrono::Utc::now() - chrono::Duration::seconds(600);
        std::fs::write(
            &paths.heartbeat_file,
            format!("{}\n", old.timestamp_millis()),
        )
        .expect("write old heartbeat");
        let age = heartbeat_age(&paths).expect("age");
        assert!(age >= Duration::from_secs(590), "age was {age:?}");
        assert!(heartbeat_is_stale(&paths, Duration::from_secs(90)));
    }

    #[test]
    fn a_missing_heartbeat_is_unknown_rather_than_stale() {
        let (_dir, paths) = paths();
        assert_eq!(heartbeat_age(&paths), None);
        assert!(
            !heartbeat_is_stale(&paths, Duration::from_secs(1)),
            "a missing heartbeat must not be treated as a hang"
        );
    }

    #[test]
    fn a_damaged_heartbeat_is_unknown_rather_than_stale() {
        let (_dir, paths) = paths();
        std::fs::write(&paths.heartbeat_file, "not a timestamp").expect("write");
        assert_eq!(heartbeat_age(&paths), None);
        assert!(!heartbeat_is_stale(&paths, Duration::from_secs(1)));
    }

    #[test]
    fn clearing_the_heartbeat_makes_it_unknown() {
        let (_dir, paths) = paths();
        write_heartbeat(&paths).expect("write");
        assert!(heartbeat_age(&paths).is_some());
        clear_heartbeat(&paths);
        assert_eq!(heartbeat_age(&paths), None);
    }

    #[test]
    fn phoenix_process_names_are_recognized() {
        assert!(process_name_is_phoenix("phoenix"));
        assert!(process_name_is_phoenix("phoenix.exe"));
        assert!(process_name_is_phoenix("PHOENIX.EXE"));
        assert!(process_name_is_phoenix("phoenix_supervisor-1a2b3c"));
        assert!(process_name_is_phoenix("phoenix-1a2b3c"));
        assert!(!process_name_is_phoenix("notepad.exe"));
        assert!(!process_name_is_phoenix("chrome"));
        assert!(!process_name_is_phoenix(""));
    }

    #[test]
    fn a_lock_whose_pid_is_not_phoenix_is_reclaimed() {
        let (_dir, paths) = paths();
        // Zero is never a live process, so this is the "the pid was reused or is gone"
        // case without depending on any particular program being installed.
        std::fs::write(&paths.lock_file, "0\n").expect("write a stale lock");
        let lock = InstanceLock::acquire(&paths.lock_file).expect("a stale lock must be reclaimed");
        assert_eq!(
            std::fs::read_to_string(lock.path())
                .expect("read the new lock")
                .trim(),
            std::process::id().to_string()
        );
    }

    #[test]
    fn a_lock_held_by_this_process_is_not_reclaimed() {
        let (_dir, paths) = paths();
        let _held = InstanceLock::acquire(&paths.lock_file).expect("first lock");
        let error =
            InstanceLock::acquire(&paths.lock_file).expect_err("a second lock must be refused");
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
    }
}
