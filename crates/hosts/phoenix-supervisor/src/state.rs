use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub const SERVICE_NAME: &str = "phoenix";
pub const STOP_REQUEST_FILE: &str = "stop.request";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServicePaths {
    pub home: PathBuf,
    pub service_dir: PathBuf,
    pub pid_file: PathBuf,
    pub lock_file: PathBuf,
    pub stop_request_file: PathBuf,
    pub scope_file: PathBuf,
    pub journal_file: PathBuf,
    pub heartbeat_file: PathBuf,
    pub log_dir: PathBuf,
    pub supervisor_log: PathBuf,
    pub server_log: PathBuf,
}

impl ServicePaths {
    pub fn new(home: PathBuf) -> Self {
        let service_dir = home.join("service");
        let log_dir = home.join("logs");
        Self {
            pid_file: service_dir.join("supervisor.pid"),
            lock_file: service_dir.join("supervisor.lock"),
            stop_request_file: service_dir.join(STOP_REQUEST_FILE),
            scope_file: service_dir.join("scope"),
            journal_file: service_dir.join("journal.json"),
            heartbeat_file: service_dir.join("supervisor.heartbeat"),
            supervisor_log: log_dir.join("supervisor.log"),
            server_log: log_dir.join("server.log"),
            service_dir,
            log_dir,
            home,
        }
    }

    pub fn with_log_dir(home: PathBuf, log_dir: PathBuf) -> Self {
        let mut paths = Self::new(home);
        paths.supervisor_log = log_dir.join("supervisor.log");
        paths.server_log = log_dir.join("server.log");
        paths.log_dir = log_dir;
        paths
    }

    pub fn ensure_directories(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.service_dir)?;
        std::fs::create_dir_all(&self.log_dir)?;
        Ok(())
    }
}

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PidRecord {
    pub pid: u32,
    pub started_at: chrono::DateTime<chrono::Utc>,
    pub version: String,
    #[serde(default)]
    pub server_pid: Option<u32>,
}

impl PidRecord {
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

    pub fn remove(path: &Path) -> std::io::Result<()> {
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }
}

/// A takeover of a stale lock can be contended by many starters; each
/// attempt either claims the file or observes a fresh one, so a handful of
/// retries is plenty before giving up instead of spinning.
const LOCK_ACQUIRE_ATTEMPTS: u32 = 16;

#[derive(Debug)]
pub struct InstanceLock {
    path: PathBuf,
    pid: u32,
    pending_path: Option<PathBuf>,
    _file: std::fs::File,
}

fn pending_lock_path(path: &Path, pid: u32) -> PathBuf {
    path.with_extension(format!("lock.pending-{pid}-{}", uuid::Uuid::new_v4()))
}

fn cleanup_failed_lock_publication(
    temporary: &Path,
    destination: &Path,
    error: std::io::Error,
) -> std::io::Error {
    match std::fs::remove_file(temporary) {
        Ok(()) => error,
        Err(cleanup_error) if cleanup_error.kind() == std::io::ErrorKind::NotFound => error,
        Err(cleanup_error) => std::io::Error::new(
            error.kind(),
            format!(
                "the supervisor lock could not be published at {}: {error}; the pending lock file could not be removed at {}: {cleanup_error}",
                destination.display(),
                temporary.display()
            ),
        ),
    }
}

fn cleanup_failed_file_publication(
    temporary: &Path,
    destination: &Path,
    error: std::io::Error,
) -> std::io::Error {
    match std::fs::remove_file(temporary) {
        Ok(()) => error,
        Err(cleanup_error) if cleanup_error.kind() == std::io::ErrorKind::NotFound => error,
        Err(cleanup_error) => std::io::Error::new(
            error.kind(),
            format!(
                "the state file could not be published at {}: {error}; the temporary file could not be removed at {}: {cleanup_error}",
                destination.display(),
                temporary.display()
            ),
        ),
    }
}

/// Remove the lock at `path` only if it still holds exactly `expected`.
///
/// The file is first renamed to a unique claim name: a rename is atomic, so of
/// several contenders that judged the same lock stale exactly one can win, and
/// the contents of the claimed file prove whether it was still the stale lock
/// (and not a fresh lock published after the decision). Returns `true` when
/// the stale lock was claimed and removed.
fn reclaim_stale_lock(path: &Path, expected: &[u8]) -> std::io::Result<bool> {
    let claim = path.with_extension(format!(
        "lock.stale-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    match std::fs::rename(path, &claim) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    }
    let claimed = match std::fs::read(&claim) {
        Ok(claimed) => claimed,
        Err(error) => {
            return match std::fs::hard_link(&claim, path) {
                Ok(()) => Err(error),
                Err(restore_error) => Err(std::io::Error::new(
                    error.kind(),
                    format!(
                        "the lock at {} could not be inspected after claiming it: {error}; it could not be restored from {}: {restore_error}",
                        path.display(),
                        claim.display()
                    ),
                )),
            };
        }
    };
    if claimed == expected {
        match std::fs::remove_file(&claim) {
            Ok(()) => return Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(true),
            Err(error) => return Err(error),
        }
    }
    // A live acquirer replaced the stale lock between our read and the claim.
    // Restore its lock without clobbering anyone else's. A hard link fails if
    // another contender already published the canonical path; leaving the
    // claim intact is safer than deleting a potentially live owner's handle.
    std::fs::hard_link(&claim, path).map_err(|error| {
        std::io::Error::new(
            error.kind(),
            format!(
                "the lock at {} changed while it was being reclaimed and could not be restored from {}: {error}",
                path.display(),
                claim.display()
            ),
        )
    })?;
    match std::fs::remove_file(&claim) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    Ok(false)
}

impl InstanceLock {
    fn create_candidate(
        path: &Path,
        pid: u32,
        publish_owner: impl FnOnce(&mut std::fs::File, u32) -> std::io::Result<()>,
    ) -> std::io::Result<Self> {
        let temporary = pending_lock_path(path, pid);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        let mut file = options.open(&temporary)?;
        if let Err(error) = publish_owner(&mut file, pid) {
            drop(file);
            return Err(cleanup_failed_lock_publication(&temporary, path, error));
        }
        if let Err(error) = std::fs::hard_link(&temporary, path) {
            drop(file);
            return Err(cleanup_failed_lock_publication(&temporary, path, error));
        }
        let pending_path = match std::fs::remove_file(&temporary) {
            Ok(()) => None,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => {
                tracing::warn!(
                    path = %temporary.display(),
                    %error,
                    "the published supervisor lock's temporary hard link could not be removed yet"
                );
                Some(temporary)
            }
        };
        Ok(Self {
            path: path.to_path_buf(),
            pid,
            pending_path,
            _file: file,
        })
    }

    pub fn acquire(path: &Path) -> std::io::Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        for _ in 0..LOCK_ACQUIRE_ATTEMPTS {
            match Self::create_candidate(path, std::process::id(), publish_lock_owner) {
                Ok(lock) => return Ok(lock),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    let contents = match std::fs::read(path) {
                        Ok(contents) => contents,
                        // The holder released it between our create and read.
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                        Err(error) => return Err(error),
                    };
                    let holder_pid = std::str::from_utf8(&contents)
                        .ok()
                        .and_then(|text| text.trim().parse::<u32>().ok());
                    let stale = holder_pid.is_some_and(process_is_stale);
                    if stale {
                        // Only one contender can claim this exact file; losing
                        // the claim means the winner published a fresh lock.
                        reclaim_stale_lock(path, &contents)?;
                        continue;
                    }
                    let holder = holder_pid
                        .map(|pid| format!("the supervisor {pid} is already running"))
                        .unwrap_or_else(|| "another supervisor is already running".to_string());
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::AlreadyExists,
                        format!("{holder} (lock: {})", path.display()),
                    ));
                }
                Err(error) => return Err(error),
            }
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!(
                "the instance lock at {} kept changing hands; giving up",
                path.display()
            ),
        ))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn publish_lock_owner(file: &mut std::fs::File, pid: u32) -> std::io::Result<()> {
    use std::io::Write;
    writeln!(file, "{pid}")?;
    file.sync_all()
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        // Only remove the lock while it still names this process: a
        // contender that judged it stale may have taken it over, and
        // unlinking the new holder's lock would let two supervisors run.
        match std::fs::read(&self.path) {
            Ok(contents)
                if std::str::from_utf8(&contents)
                    .ok()
                    .and_then(|text| text.trim().parse::<u32>().ok())
                    == Some(self.pid) =>
            {
                if let Err(error) = reclaim_stale_lock(&self.path, &contents) {
                    tracing::warn!(
                        path = %self.path.display(),
                        %error,
                        "the supervisor lock could not be safely removed during shutdown"
                    );
                }
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::warn!(
                    path = %self.path.display(),
                    %error,
                    "the supervisor lock owner could not be checked during shutdown"
                );
            }
        }
        if let Some(path) = &self.pending_path {
            if let Err(error) = std::fs::remove_file(path) {
                if error.kind() != std::io::ErrorKind::NotFound {
                    tracing::warn!(
                        path = %path.display(),
                        %error,
                        "the temporary supervisor lock hard link could not be removed"
                    );
                }
            }
        }
    }
}

/// A stop request carries the PID that asked for it and the time it was
/// written, so a supervisor that died mid-stop cannot command a permanent
/// stand-down (SL-15).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StopRequest {
    pub pid: Option<u32>,
    pub at: DateTime<Utc>,
}

/// Write a complete temporary file first, then publish it by rename. The
/// destination is never truncated in place, so an interrupted write leaves
/// the previous complete state file in place.
///
/// Residual window: on Windows a rename over an existing file can be refused.
/// There we remove the old state file only after the replacement is fully
/// written and synced, then retry the rename. Between those calls readers may
/// briefly observe that no state file exists.
/// This is deliberately preferred over ever exposing a truncated file.
fn publish_complete_file(temp: &Path, destination: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;

    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(temp)?;
    if let Err(error) = file.write_all(bytes) {
        drop(file);
        return Err(cleanup_failed_file_publication(temp, destination, error));
    }
    if let Err(error) = file.sync_all() {
        drop(file);
        return Err(cleanup_failed_file_publication(temp, destination, error));
    }
    drop(file);

    match std::fs::rename(temp, destination) {
        Ok(()) => Ok(()),
        Err(error)
            if cfg!(windows)
                && destination.exists()
                && matches!(
                    error.kind(),
                    std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::AlreadyExists
                ) =>
        {
            if let Err(error) = std::fs::remove_file(destination) {
                return Err(cleanup_failed_file_publication(temp, destination, error));
            }
            match std::fs::rename(temp, destination) {
                Ok(()) => Ok(()),
                Err(error) => Err(cleanup_failed_file_publication(temp, destination, error)),
            }
        }
        Err(error) => Err(cleanup_failed_file_publication(temp, destination, error)),
    }
}

pub fn request_stop(paths: &ServicePaths, pid: Option<u32>) -> std::io::Result<()> {
    if let Some(parent) = paths.stop_request_file.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let request = StopRequest {
        pid,
        at: Utc::now(),
    };
    let serialized = serde_json::to_vec(&request)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
    let temporary = paths.stop_request_file.with_extension("stop.tmp");
    publish_complete_file(&temporary, &paths.stop_request_file, &serialized)
}

pub fn stop_request(paths: &ServicePaths) -> Option<StopRequest> {
    let raw = std::fs::read_to_string(&paths.stop_request_file).ok()?;
    if let Ok(request) = serde_json::from_str::<StopRequest>(&raw) {
        return Some(request);
    }
    // Journals written before the PID was added held a bare RFC3339 stamp.
    raw.trim()
        .parse::<DateTime<Utc>>()
        .ok()
        .map(|at| StopRequest { pid: None, at })
}

pub fn stop_requested(paths: &ServicePaths, max_age: Duration) -> bool {
    let Some(request) = stop_request(paths) else {
        // A present but malformed stop request is not evidence that the stop
        // was withdrawn. Fail closed so a truncated file cannot resurrect a
        // service the operator asked to stop.
        return paths.stop_request_file.exists();
    };
    let age = Utc::now().signed_duration_since(request.at);
    if age > chrono::Duration::from_std(max_age).unwrap_or(chrono::Duration::MAX) {
        // An expired request is removed so the watchdog can resume supervision.
        if let Err(error) = clear_stop_request(paths) {
            tracing::warn!(
                path = %paths.stop_request_file.display(),
                %error,
                "the expired supervisor stop request could not be removed"
            );
        }
        return false;
    }
    true
}

/// A grace period of at least a minute keeps a growing stop request alive for
/// the whole `service stop` wait loop, but no longer than that.
pub fn stop_request_ttl(shutdown_grace_seconds: u64) -> Duration {
    Duration::from_secs(
        shutdown_grace_seconds
            .max(30)
            .saturating_mul(2)
            .clamp(60, 600),
    )
}

pub fn clear_stop_request(paths: &ServicePaths) -> std::io::Result<()> {
    match std::fs::remove_file(&paths.stop_request_file) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Persist the scope chosen at install time so `start`, `stop`, `status` and
/// the watchdog manage the same registration (SL-10).
pub fn save_scope(
    paths: &ServicePaths,
    scope: phoenix_config::ServiceScope,
) -> std::io::Result<()> {
    if let Some(parent) = paths.scope_file.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(&paths.scope_file, format!("{}\n", scope.as_str()))
}

pub fn load_scope(paths: &ServicePaths) -> Option<phoenix_config::ServiceScope> {
    std::fs::read_to_string(&paths.scope_file)
        .ok()
        .and_then(|raw| phoenix_config::ServiceScope::parse(raw.trim()))
}

pub fn write_heartbeat(paths: &ServicePaths) -> std::io::Result<()> {
    if let Some(parent) = paths.heartbeat_file.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let serialized = format!("{}\n", chrono::Utc::now().timestamp_millis());
    let temporary = paths.heartbeat_file.with_extension("heartbeat.tmp");
    publish_complete_file(&temporary, &paths.heartbeat_file, serialized.as_bytes())
}

pub fn heartbeat_age(paths: &ServicePaths) -> Option<Duration> {
    let raw = std::fs::read_to_string(&paths.heartbeat_file).ok()?;
    let stamp = raw.trim().parse::<i64>().ok()?;
    let now = chrono::Utc::now().timestamp_millis();
    let age_ms = now.saturating_sub(stamp);
    u64::try_from(age_ms).ok().map(Duration::from_millis)
}

pub fn heartbeat_is_stale(paths: &ServicePaths, stale_after: Duration) -> bool {
    heartbeat_age(paths).is_some_and(|age| age > stale_after)
}

pub fn clear_heartbeat(paths: &ServicePaths) -> std::io::Result<()> {
    match std::fs::remove_file(&paths.heartbeat_file) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessIdentity {
    Gone,
    Phoenix,
    Other,
    Unknown,
}

pub fn process_identity(pid: u32) -> ProcessIdentity {
    let Some(name) = phoenix_vitals::process_name(pid) else {
        return if phoenix_vitals::process_exists(pid) {
            ProcessIdentity::Unknown
        } else {
            ProcessIdentity::Gone
        };
    };
    if process_name_is_phoenix(&name) {
        ProcessIdentity::Phoenix
    } else {
        ProcessIdentity::Other
    }
}

pub fn process_is_phoenix(pid: u32) -> bool {
    process_identity(pid) == ProcessIdentity::Phoenix
}

/// The single liveness predicate shared by status, stop and the watchdog.
/// `Other` is a reused PID and must be treated as stale; `Unknown` is kept
/// alive because the OS refused to name the process (SL-06).
pub fn process_is_alive(pid: u32) -> bool {
    matches!(
        process_identity(pid),
        ProcessIdentity::Phoenix | ProcessIdentity::Unknown
    )
}

pub fn process_is_stale(pid: u32) -> bool {
    !process_is_alive(pid)
}

fn process_name_is_phoenix(name: &str) -> bool {
    let name = name.trim().to_ascii_lowercase();
    let stem = name.strip_suffix(".exe").unwrap_or(&name);
    stem == "phoenix" || stem.starts_with("phoenix-") || stem.starts_with("phoenix_")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary_directory() -> tempfile::TempDir {
        let mut candidates = vec![std::env::temp_dir()];
        if let Ok(executable) = std::env::current_exe() {
            if let Some(target) = executable
                .parent()
                .and_then(|deps| deps.parent())
                .and_then(|profile| profile.parent())
            {
                candidates.push(target.to_path_buf());
            }
        }
        let mut failure = None;
        for candidate in candidates {
            match tempfile::Builder::new()
                .prefix("phoenix-supervisor")
                .tempdir_in(&candidate)
            {
                Ok(directory) => return directory,
                Err(error) => failure = Some(error),
            }
        }
        panic!(
            "no temporary directory could be created: {}",
            failure.expect("a failure to report")
        );
    }

    fn paths() -> (tempfile::TempDir, ServicePaths) {
        let dir = temporary_directory();
        let paths = ServicePaths::new(dir.path().to_path_buf());
        paths.ensure_directories().expect("service directories");
        (dir, paths)
    }

    #[test]
    fn a_malformed_stop_request_fails_closed() {
        let (_dir, paths) = paths();
        assert!(!stop_requested(&paths, Duration::from_secs(60)));
        std::fs::write(&paths.stop_request_file, b"{truncated").expect("write stop request");
        assert!(stop_requested(&paths, Duration::from_secs(60)));
    }

    #[test]
    fn clearing_a_stop_request_is_idempotent_and_reports_errors() -> std::io::Result<()> {
        let (_dir, paths) = paths();
        clear_stop_request(&paths)?;
        std::fs::create_dir(&paths.stop_request_file)?;

        assert!(clear_stop_request(&paths).is_err());
        Ok(())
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
    fn a_failed_heartbeat_publication_preserves_the_previous_timestamp() -> std::io::Result<()> {
        let (_dir, paths) = paths();
        write_heartbeat(&paths)?;
        let previous = std::fs::read(&paths.heartbeat_file)?;
        let temporary = paths.heartbeat_file.with_extension("heartbeat.tmp");
        std::fs::create_dir(&temporary)?;

        assert!(write_heartbeat(&paths).is_err());
        assert_eq!(std::fs::read(&paths.heartbeat_file)?, previous);
        Ok(())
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
    fn clearing_the_heartbeat_makes_it_unknown() -> std::io::Result<()> {
        let (_dir, paths) = paths();
        write_heartbeat(&paths)?;
        assert!(heartbeat_age(&paths).is_some());
        clear_heartbeat(&paths)?;
        assert_eq!(heartbeat_age(&paths), None);
        Ok(())
    }

    #[test]
    fn clearing_a_heartbeat_is_idempotent_and_reports_errors() -> std::io::Result<()> {
        let (_dir, paths) = paths();
        clear_heartbeat(&paths)?;
        std::fs::create_dir(&paths.heartbeat_file)?;

        assert!(clear_heartbeat(&paths).is_err());
        Ok(())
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
    fn a_pid_with_nothing_behind_it_is_gone() {
        assert_eq!(process_identity(0), ProcessIdentity::Gone);
        assert_eq!(process_identity(u32::MAX), ProcessIdentity::Gone);
        assert!(!process_is_alive(0));
        assert!(!process_is_phoenix(0));
    }

    #[test]
    fn pid_record_removal_is_idempotent_and_reports_errors() -> std::io::Result<()> {
        let (_dir, paths) = paths();
        PidRecord::remove(&paths.pid_file)?;
        std::fs::create_dir(&paths.pid_file)?;

        assert!(PidRecord::remove(&paths.pid_file).is_err());
        Ok(())
    }

    #[test]
    fn this_process_is_recognized_as_phoenix() {
        assert_eq!(
            process_identity(std::process::id()),
            ProcessIdentity::Phoenix
        );
        assert!(process_is_alive(std::process::id()));
        assert!(process_is_phoenix(std::process::id()));
    }

    #[test]
    fn a_lock_whose_pid_is_not_phoenix_is_reclaimed() {
        let (_dir, paths) = paths();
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

    #[test]
    fn failed_lock_publication_cleans_pending_file() -> std::io::Result<()> {
        let (_dir, paths) = paths();
        let error = InstanceLock::create_candidate(&paths.lock_file, std::process::id(), |_, _| {
            Err(std::io::Error::other("simulated owner publication failure"))
        })
        .err()
        .ok_or_else(|| std::io::Error::other("failed owner publication unexpectedly succeeded"))?;

        assert!(error
            .to_string()
            .contains("simulated owner publication failure"));
        assert!(
            !paths.lock_file.exists(),
            "the incomplete lock must not block a later service start"
        );
        let pending_paths = std::fs::read_dir(&paths.service_dir)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<Result<Vec<_>, _>>()?;
        assert!(
            pending_paths.iter().all(|path| {
                !path.file_name().is_some_and(|name| {
                    name.to_string_lossy()
                        .starts_with("supervisor.lock.pending-")
                })
            }),
            "a failed lock publication must remove its temporary file"
        );
        Ok(())
    }

    #[test]
    fn dropping_an_owned_lock_removes_it() {
        let (_dir, paths) = paths();
        let lock = InstanceLock::acquire(&paths.lock_file).expect("lock");
        assert!(paths.lock_file.exists());
        drop(lock);
        assert!(!paths.lock_file.exists());
    }

    #[test]
    fn dropping_a_lock_that_was_taken_over_leaves_the_new_holder() {
        let (_dir, paths) = paths();
        let old = InstanceLock::acquire(&paths.lock_file).expect("first lock");
        // Simulate a takeover: the lock file now names another process.
        let other = std::process::id().wrapping_add(1);
        std::fs::write(&paths.lock_file, format!("{other}\n")).expect("write the new holder");
        drop(old);
        assert_eq!(
            std::fs::read_to_string(&paths.lock_file)
                .expect("the new holder's lock survives")
                .trim(),
            other.to_string()
        );
    }

    #[test]
    fn a_second_acquirer_cannot_unlink_a_lock_published_after_its_stale_read() {
        let (_dir, paths) = paths();
        std::fs::write(&paths.lock_file, "0\n").expect("write a stale lock");
        let stale_contents = std::fs::read(&paths.lock_file).expect("read the stale lock");
        // The other contender wins the takeover first and publishes a live lock.
        std::fs::remove_file(&paths.lock_file).expect("the winner removes the stale lock");
        let winner = InstanceLock::acquire(&paths.lock_file).expect("the winner acquires");
        // The loser still holds the stale contents it read earlier.
        let reclaimed =
            reclaim_stale_lock(&paths.lock_file, &stale_contents).expect("reclaim attempt");
        assert!(!reclaimed, "a changed lock must not be reclaimed");
        assert!(paths.lock_file.exists(), "the winner's lock must survive");
        assert_eq!(
            std::fs::read_to_string(&paths.lock_file)
                .expect("read the winner's lock")
                .trim(),
            std::process::id().to_string()
        );
        drop(winner);
    }

    #[test]
    fn two_contended_acquirers_never_hold_the_lock_at_the_same_time() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{Arc, Barrier};

        let (_dir, paths) = paths();
        std::fs::write(&paths.lock_file, "0\n").expect("write a stale lock");
        let barrier = Arc::new(Barrier::new(2));
        let holders = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let mut threads = Vec::new();
        for _ in 0..2 {
            let lock_path = paths.lock_file.clone();
            let barrier = Arc::clone(&barrier);
            let holders = Arc::clone(&holders);
            let peak = Arc::clone(&peak);
            threads.push(std::thread::spawn(move || {
                barrier.wait();
                for _ in 0..25 {
                    if let Ok(lock) = InstanceLock::acquire(&lock_path) {
                        let now = holders.fetch_add(1, Ordering::SeqCst) + 1;
                        peak.fetch_max(now, Ordering::SeqCst);
                        std::thread::yield_now();
                        holders.fetch_sub(1, Ordering::SeqCst);
                        drop(lock);
                    }
                }
            }));
        }
        for thread in threads {
            thread.join().expect("contending acquirer");
        }
        assert_eq!(
            peak.load(Ordering::SeqCst),
            1,
            "two supervisors held the lock at once"
        );
        assert!(!paths.lock_file.exists(), "every acquired lock is released");
    }

    #[test]
    fn a_stop_request_carries_its_pid() {
        let (_dir, paths) = paths();
        request_stop(&paths, Some(42)).expect("write");
        let request = stop_request(&paths).expect("read");
        assert_eq!(request.pid, Some(42));
        assert!(stop_requested(&paths, Duration::from_secs(60)));
    }

    #[test]
    fn a_stop_request_is_published_as_complete_json() {
        let (_dir, paths) = paths();
        request_stop(&paths, Some(7)).expect("publish");
        let raw = std::fs::read_to_string(&paths.stop_request_file).expect("read request");
        let request: StopRequest = serde_json::from_str(&raw).expect("complete JSON");
        assert_eq!(request.pid, Some(7));
        assert!(!paths.stop_request_file.with_extension("stop.tmp").exists());
    }

    #[test]
    fn a_failed_stop_request_write_does_not_truncate_the_previous_request() {
        let (_dir, paths) = paths();
        request_stop(&paths, Some(1)).expect("first publish");
        let before = std::fs::read(&paths.stop_request_file).expect("read first request");

        // Force the temporary write to fail after a valid request exists.
        let temporary = paths.stop_request_file.with_extension("stop.tmp");
        std::fs::create_dir(&temporary).expect("block the temporary file");
        let error = request_stop(&paths, Some(2)).expect_err("the temporary write must fail");

        assert!(
            !error.to_string().is_empty(),
            "the write error must be returned to the caller"
        );
        let after = std::fs::read(&paths.stop_request_file).expect("destination still readable");
        assert_eq!(
            after, before,
            "a failed write must never truncate the destination"
        );
        assert_eq!(
            stop_request(&paths).and_then(|request| request.pid),
            Some(1)
        );
    }

    #[test]
    fn publishing_replaces_a_truncated_stop_request_without_leaving_partial_json() {
        let (_dir, paths) = paths();
        std::fs::write(&paths.stop_request_file, b"{\"pid\":9,\"at\":\"202").expect("truncated");
        // The fail-closed reader treats this as a live stop request.
        assert!(stop_requested(&paths, Duration::from_secs(60)));

        request_stop(&paths, Some(10)).expect("replacement publish");
        let raw = std::fs::read_to_string(&paths.stop_request_file).expect("read request");
        let request: StopRequest = serde_json::from_str(&raw).expect("no partial JSON remains");
        assert_eq!(request.pid, Some(10));
    }

    #[test]
    fn a_legacy_stop_request_is_still_understood() {
        let (_dir, paths) = paths();
        let at = Utc::now();
        std::fs::write(&paths.stop_request_file, format!("{}\n", at.to_rfc3339()))
            .expect("legacy write");
        assert_eq!(stop_request(&paths).map(|request| request.pid), Some(None));
        assert!(stop_requested(&paths, Duration::from_secs(60)));
    }

    #[test]
    fn an_expired_stop_request_stands_back_in() {
        let (_dir, paths) = paths();
        let old = Utc::now() - chrono::Duration::seconds(600);
        std::fs::write(
            &paths.stop_request_file,
            serde_json::to_string(&StopRequest { pid: None, at: old }).expect("serialize"),
        )
        .expect("write");
        assert!(!stop_requested(&paths, Duration::from_secs(60)));
        assert!(
            !paths.stop_request_file.exists(),
            "the stale marker is removed"
        );
    }

    #[test]
    fn an_unreadable_stop_request_also_fails_closed() {
        // Stale premise updated: with the fail-closed reader, any present but
        // unparseable stop file is treated as a live stop request. Expecting
        // `false` here contradicted `a_malformed_stop_request_fails_closed`.
        let (_dir, paths) = paths();
        std::fs::write(&paths.stop_request_file, "garbage").expect("write");
        assert!(stop_requested(&paths, Duration::from_secs(60)));
    }

    #[test]
    fn the_install_scope_survives_a_round_trip() {
        let (_dir, paths) = paths();
        assert_eq!(load_scope(&paths), None);
        save_scope(&paths, phoenix_config::ServiceScope::System).expect("save");
        assert_eq!(
            load_scope(&paths),
            Some(phoenix_config::ServiceScope::System)
        );
    }

    #[test]
    fn the_liveness_predicate_treats_another_process_as_stale() {
        // pid 0 can never be a live Phoenix process on any supported platform.
        assert!(process_is_stale(0));
        assert!(!process_is_alive(0));
    }
}
