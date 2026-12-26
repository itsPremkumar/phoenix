//! The supervisor's contract: what it remembers, what it refuses, and what it renders.

use std::path::PathBuf;
use std::time::Duration;

use chrono::Utc;
use phoenix_config::{RestartPolicy, ServiceScope};
use phoenix_supervisor::journal::{ExitRecord, SupervisorJournal};
use phoenix_supervisor::logs::RotatingLog;
use phoenix_supervisor::service::{render, ServiceManager, ServiceSpec, SUPERVISOR_TASK};
use phoenix_supervisor::state::{InstanceLock, PidRecord, ServicePaths};

fn a_record(at: chrono::DateTime<Utc>, attempt: u32, code: Option<i32>) -> ExitRecord {
    ExitRecord {
        at,
        attempt,
        reason: "the server ended".to_string(),
        exit_code: code,
        signal: None,
        ran_seconds: 3,
    }
}

#[test]
fn a_journal_survives_a_restart() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("journal.json");
    let mut journal = SupervisorJournal::default();
    journal.record_start(Utc::now());
    journal.record_exit(a_record(Utc::now(), 1, Some(1)));
    journal.save(&path).unwrap();

    let loaded = SupervisorJournal::load(&path);
    assert!(loaded.note.is_none(), "a healthy journal has no note");
    assert_eq!(loaded.journal.total_starts, 1);
    assert_eq!(loaded.journal.restarts.len(), 1);
    assert_eq!(loaded.journal.last_exit.unwrap().exit_code, Some(1));
}

#[test]
fn a_damaged_journal_is_set_aside_and_the_service_still_starts() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("journal.json");
    std::fs::write(&path, "{ this is not json").unwrap();

    let loaded = SupervisorJournal::load(&path);
    assert!(loaded.note.is_some(), "a damaged journal is reported");
    assert_eq!(loaded.journal.total_starts, 0, "the journal starts empty");
    let preserved: Vec<_> = std::fs::read_dir(directory.path())
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .filter(|name| name.contains("damaged"))
        .collect();
    assert_eq!(
        preserved.len(),
        1,
        "the damaged journal is kept as evidence"
    );
}

#[test]
fn a_missing_journal_is_not_a_failure() {
    let directory = tempfile::tempdir().unwrap();
    let loaded = SupervisorJournal::load(&directory.path().join("nothing.json"));
    assert!(loaded.note.is_none());
    assert_eq!(loaded.journal.total_starts, 0);
}

#[test]
fn a_crash_loop_is_detected_after_the_bound() {
    let mut journal = SupervisorJournal::default();
    let now = Utc::now();
    for attempt in 1..=3 {
        journal.record_exit(a_record(now, attempt, Some(1)));
    }
    // Three failures with three restarts allowed is still inside the bound.
    assert!(journal.detect_crash_loop(now, 3, 300).is_none());
    journal.record_exit(a_record(now, 4, Some(1)));
    let crash_loop = journal
        .detect_crash_loop(now, 3, 300)
        .expect("the bound was exceeded");
    assert_eq!(crash_loop.restarts_in_window, 4);
    assert!(crash_loop.summary.contains("stopped restarting"));
}

#[test]
fn a_crash_loop_of_zero_restarts_trips_on_the_first_failure() {
    let mut journal = SupervisorJournal::default();
    let now = Utc::now();
    journal.record_exit(a_record(now, 1, Some(1)));
    assert!(journal.detect_crash_loop(now, 0, 300).is_some());
}

#[test]
fn the_restart_window_forgets_exits_from_long_ago() {
    let mut journal = SupervisorJournal::default();
    let old = Utc::now() - chrono::Duration::hours(2);
    journal.record_exit(a_record(old, 1, Some(1)));
    assert_eq!(journal.exits_in_window(Utc::now(), 300), 0);
    assert_eq!(journal.exits_in_window(Utc::now(), 86_400), 1);
}

#[test]
fn the_instance_lock_stops_a_second_supervisor() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("supervisor.lock");
    let first = InstanceLock::acquire(&path).unwrap();
    let second = InstanceLock::acquire(&path);
    assert!(second.is_err(), "a second supervisor is refused");
    let error = second.err().unwrap().to_string();
    assert!(
        error.contains("already running"),
        "the error says why: {error}"
    );
    drop(first);
    // The lock is released when the supervisor stops, so the next one can take it.
    let third = InstanceLock::acquire(&path);
    assert!(third.is_ok(), "the lock is released with the supervisor");
}

#[test]
fn the_pid_file_is_written_and_read_back() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("supervisor.pid");
    let record = PidRecord {
        pid: 4242,
        started_at: Utc::now(),
        version: "0.1.0".to_string(),
        server_pid: Some(4343),
    };
    record.save(&path).unwrap();
    let (loaded, note) = PidRecord::load(&path);
    assert!(note.is_none());
    let loaded = loaded.unwrap();
    assert_eq!(loaded.pid, 4242);
    assert_eq!(loaded.server_pid, Some(4343));
    PidRecord::remove(&path);
    assert!(PidRecord::load(&path).0.is_none());
}

#[test]
fn a_damaged_pid_file_is_reported_and_not_fatal() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("supervisor.pid");
    std::fs::write(&path, "not a pid file").unwrap();
    let (loaded, note) = PidRecord::load(&path);
    assert!(loaded.is_none());
    assert!(note.is_some(), "the damage is reported");
}

fn a_spec() -> ServiceSpec {
    ServiceSpec {
        program: PathBuf::from("/opt/phoenix/bin/phoenix"),
        args: vec!["service".to_string(), "run".to_string()],
        working_dir: Some(PathBuf::from("/opt/phoenix")),
        environment: vec![(
            "PHOENIX_CONFIG".to_string(),
            "/opt/phoenix/phoenix.toml".to_string(),
        )],
        restart_policy: RestartPolicy::Always,
        restart_seconds: 5,
        user: None,
        label: SUPERVISOR_TASK.to_string(),
        log_dir: Some(PathBuf::from("/var/log/phoenix")),
        launcher: None,
    }
}

#[test]
fn a_systemd_unit_starts_the_supervisor_and_restarts_it() {
    let registration = render(ServiceManager::SystemdUser, &a_spec());
    assert!(registration
        .contents
        .contains("ExecStart=/opt/phoenix/bin/phoenix service run"));
    assert!(registration.contents.contains("Restart=always"));
    assert!(registration.contents.contains("RestartSec=5"));
    assert!(registration
        .contents
        .contains("PHOENIX_CONFIG=/opt/phoenix/phoenix.toml"));
    assert!(registration.contents.contains("WantedBy=default.target"));
    assert!(registration.path.ends_with("phoenix.service"));
}

#[test]
fn a_systemd_system_unit_starts_at_boot_and_names_a_user() {
    let mut spec = a_spec();
    spec.user = Some("phoenix".to_string());
    let registration = render(ServiceManager::SystemdSystem, &spec);
    assert!(registration.contents.contains("User=phoenix"));
    assert!(registration.contents.contains("WantedBy=multi-user.target"));
    assert!(registration.contents.contains("TimeoutStopSec=60"));
}

#[test]
fn a_launchd_plist_is_well_formed() {
    let registration = render(ServiceManager::Launchd, &a_spec());
    assert!(registration.contents.starts_with("<?xml version=\"1.0\""));
    assert!(registration.contents.contains("<key>KeepAlive</key>"));
    assert!(registration.contents.contains("<key>RunAtLoad</key>"));
    assert!(registration.contents.contains(SUPERVISOR_TASK));
    assert!(registration.contents.contains("</plist>"));
}

#[test]
fn the_windows_task_command_names_the_supervisor() {
    let registration = render(ServiceManager::WindowsTaskScheduler, &a_spec());
    assert!(registration.contents.contains("schtasks /Create"));
    assert!(registration.contents.contains("/SC ONLOGON"));
    assert!(registration.contents.contains("/RL LIMITED"));
}

#[test]
fn the_container_registration_restarts_unless_stopped() {
    let registration = render(ServiceManager::Container, &a_spec());
    assert!(registration.contents.contains("restart: unless-stopped"));
    assert!(registration
        .contents
        .contains("command: [\"service\", \"run\"]"));
}

#[test]
fn a_rotating_log_keeps_the_configured_number_of_files() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("server.log");
    let log = RotatingLog::new(path.clone(), 16, 2);
    for round in 0..4 {
        log.append_line(&format!("line {round}")).unwrap();
        let filler = "x".repeat(32);
        log.append_line(&filler).unwrap();
    }
    let rotated = log.rotated();
    assert!(
        rotated.len() <= 2,
        "no more than the configured files are kept"
    );
    assert!(path.is_file(), "the current file is still there");
}

#[test]
fn a_rotation_that_keeps_nothing_does_not_destroy_the_log() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("server.log");
    let log = RotatingLog::new(path.clone(), 0, 0);
    log.append_line("the line that matters").unwrap();
    log.rotate().unwrap();
    assert!(path.is_file(), "the current log is still there");
    let contents = std::fs::read_to_string(&path).unwrap();
    assert!(contents.contains("the line that matters"));
}

#[test]
fn a_rotation_moves_the_current_file_aside_and_keeps_it() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("server.log");
    let log = RotatingLog::new(path.clone(), 0, 2);
    log.append_line("the first line").unwrap();
    log.rotate().unwrap();
    let rotated = log.rotated();
    assert_eq!(rotated.len(), 1, "the file was moved aside");
    let contents = std::fs::read_to_string(&rotated[0]).unwrap();
    assert!(contents.contains("the first line"), "the evidence is kept");
}

#[test]
fn the_service_paths_live_under_the_state_directory() {
    let paths = ServicePaths::new(PathBuf::from("/var/lib/phoenix"));
    assert!(paths.pid_file.ends_with("supervisor.pid"));
    assert!(paths.journal_file.ends_with("journal.json"));
    assert!(paths.lock_file.ends_with("supervisor.lock"));
    assert!(paths.log_dir.ends_with("logs"));
    assert!(paths.server_log.ends_with("server.log"));
}

#[test]
fn the_scope_decides_which_manager_is_used() {
    if cfg!(target_os = "windows") {
        assert_eq!(
            ServiceManager::detect(ServiceScope::User),
            ServiceManager::WindowsTaskScheduler
        );
        return;
    }
    if cfg!(target_os = "macos") {
        assert_eq!(
            ServiceManager::detect(ServiceScope::User),
            ServiceManager::Launchd
        );
        return;
    }
    assert_eq!(
        ServiceManager::detect(ServiceScope::User),
        ServiceManager::SystemdUser
    );
    assert_eq!(
        ServiceManager::detect(ServiceScope::System),
        ServiceManager::SystemdSystem
    );
}

#[test]
fn the_backoff_waits_longer_after_every_failure() {
    let policy = phoenix_supervisor::BackoffPolicy::new(100, 5_000, 2.0, 0.0);
    let first = policy.ceiling_for(1);
    let second = policy.ceiling_for(2);
    let third = policy.ceiling_for(3);
    assert!(second > first, "the delay grows");
    assert!(third > second, "the delay keeps growing");
    assert!(policy.ceiling_for(30) <= Duration::from_millis(5_000));
}
