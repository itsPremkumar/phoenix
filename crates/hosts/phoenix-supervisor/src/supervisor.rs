//! The always-on supervisor.
//!
//! The supervisor is a small, separate process that owns the Phoenix server. It starts
//! it, watches it, restarts it when it dies, probes it while it lives, and repairs the
//! state it leaves behind. It is a separate process on purpose: a supervisor that runs
//! inside the thing it supervises cannot restart that thing.
//!
//! The rules it follows are the ones a service that runs unattended has to follow:
//!
//! * a failure is retried, but a *pattern* of failures is reported instead of retried;
//! * every restart waits a little longer than the last one, with jitter;
//! * a server that stops answering is restarted, but only after it has failed several
//!   probes in a row, so a slow answer is not a dead server;
//! * every repair is recorded, with what it did and whether it worked.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use phoenix_config::{RestartPolicy, ServiceConfig};

use crate::backoff::BackoffPolicy;
use crate::health::{HealthProbe, HealthReport, HealthState};
use crate::journal::{CrashLoop, ExitRecord, SupervisorJournal};
use crate::logs::RotatingLog;
use crate::process::{CommandSpec, Exit, ManagedChild};
use crate::recovery::Recovery;
use crate::state::{InstanceLock, PidRecord, ServicePaths};

/// How often the supervisor looks at the server, in milliseconds.
///
/// The check is a non-blocking wait, so it is cheap enough to run often. A server that
/// crashes is noticed within this interval rather than at the next health check.
const POLL_INTERVAL_MS: u64 = 500;

/// How often the supervisor rewrites its heartbeat.
///
/// The heartbeat is written by the supervisor's own loop rather than by a detached
/// task: it is meant to answer "is the loop making progress", not "is the process
/// still scheduled". The watchdog compares its age against a threshold derived from
/// the health settings, so five seconds is comfortably below every supported one.
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(5);

/// The errors the supervisor itself can fail with.
#[derive(Debug, thiserror::Error)]
pub enum SupervisorError {
    /// The state directory could not be prepared.
    #[error("the service directories could not be prepared: {0}")]
    Io(#[from] std::io::Error),
    /// The health probe could not be built.
    #[error("{0}")]
    Probe(String),
    /// The journal could not be written.
    #[error("the supervisor journal could not be written: {0}")]
    Journal(std::io::Error),
}

/// How the service ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum SupervisorOutcome {
    /// The service was asked to stop, and stopped.
    Stopped {
        /// Why it stopped.
        reason: String,
        /// How many times the server was started.
        starts: u64,
    },
    /// The server failed repeatedly and the supervisor stopped restarting it.
    CrashLoop {
        /// What the loop was.
        crash_loop: CrashLoop,
        /// How many times the server was started.
        starts: u64,
    },
    /// The restart policy refused to start the server again.
    PolicyRefused {
        /// Why the server was not started again.
        reason: String,
        /// How the server ended.
        exit: Exit,
        /// How many times the server was started.
        starts: u64,
    },
}

impl SupervisorOutcome {
    /// Whether the service ended because it was asked to.
    pub fn is_stopped(&self) -> bool {
        matches!(self, SupervisorOutcome::Stopped { .. })
    }

    /// The exit code the supervisor process should use.
    ///
    /// The codes follow the convention the operating system expects: `0` for a clean
    /// stop, `70` for a service that could not stay up. A supervisor that cannot stay up
    /// has to say so in a way the service manager can see.
    pub fn exit_code(&self) -> i32 {
        match self {
            SupervisorOutcome::Stopped { .. } => 0,
            SupervisorOutcome::CrashLoop { .. } => 70,
            SupervisorOutcome::PolicyRefused { .. } => 70,
        }
    }
}

/// Everything the supervisor needs to run.
#[derive(Debug, Clone)]
pub struct SupervisorConfig {
    /// The service settings.
    pub service: ServiceConfig,
    /// The program the supervisor runs.
    pub program: PathBuf,
    /// The arguments the program is run with.
    pub args: Vec<String>,
    /// The environment the program is run with.
    pub env: Vec<(String, String)>,
    /// The working directory the program is run in.
    pub current_dir: Option<PathBuf>,
    /// The base URL the health probe uses.
    pub health_base_url: String,
    /// The token the health probe sends, when the server wants one.
    pub api_token: Option<String>,
    /// The database the recovery pass repairs.
    pub database_path: PathBuf,
    /// The state directory the service keeps its files in.
    pub state_home: PathBuf,
}

impl SupervisorConfig {
    /// The log directory the service writes to.
    pub fn log_dir(&self) -> PathBuf {
        if self.service.log_dir.trim().is_empty() {
            self.state_home.join("logs")
        } else {
            PathBuf::from(self.service.log_dir.trim())
        }
    }
}

/// The supervisor.
#[derive(Debug)]
pub struct Supervisor {
    config: SupervisorConfig,
    paths: ServicePaths,
    journal: SupervisorJournal,
    backoff: BackoffPolicy,
    probe: Option<HealthProbe>,
    recovery: Option<Recovery>,
    /// The note about the journal that was found on disk, if there was one.
    pub journal_note: Option<String>,
    /// The last health report the probe produced.
    pub last_health: Option<HealthReport>,
}

impl Supervisor {
    /// Build a supervisor.
    pub fn new(config: SupervisorConfig) -> Result<Self, SupervisorError> {
        let paths = ServicePaths::with_log_dir(config.state_home.clone(), config.log_dir());
        let loaded = SupervisorJournal::load(&paths.journal_file);
        let probe = HealthProbe::new(
            &config.health_base_url,
            Duration::from_secs(config.service.health_check_timeout_seconds.max(1)),
            config.api_token.clone(),
        )
        .ok();
        // Embedded SurrealKV allows only one process to open the datastore directory.
        // The supervised `phoenix serve` process owns the datastore and reconciles
        // runs, leases, and memories directly; the supervisor only rotates logs and
        // checks disk space so it never locks its own child out of the database.
        let recovery = Some(
            Recovery::new(
                None,
                paths.log_dir.clone(),
                crate::recovery::watched_path(&config.database_path.to_string_lossy()),
                config.service.min_free_disk_mb * 1024 * 1024,
            )
            .with_log_limits(config.service.log_max_bytes, config.service.log_max_files),
        );
        Ok(Self {
            backoff: BackoffPolicy::from_config(&config.service),
            config,
            paths,
            journal: loaded.journal,
            probe,
            recovery,
            journal_note: loaded.note,
            last_health: None,
        })
    }

    /// The paths the service uses.
    pub fn paths(&self) -> &ServicePaths {
        &self.paths
    }

    /// The journal, as it stands.
    pub fn journal(&self) -> &SupervisorJournal {
        &self.journal
    }

    /// Run the supervisor until it is asked to stop.
    pub async fn run(
        &mut self,
        shutdown: CancellationToken,
    ) -> Result<SupervisorOutcome, SupervisorError> {
        self.paths.ensure_directories()?;
        // The lock is what stops a second supervisor from starting. It is taken before
        // anything else, so a second supervisor fails fast and says who holds it.
        let _lock = InstanceLock::acquire(&self.paths.lock_file)?;
        // A stop request that was made for an earlier supervisor must not stop this one.
        crate::state::clear_stop_request(&self.paths);
        // A heartbeat left by an earlier supervisor describes a process that is no
        // longer here. Replacing it before the first probe keeps the watchdog from
        // reading a stale age while this supervisor comes up.
        self.beat();
        self.recover_orphan_server();
        if let Some(note) = &self.journal_note {
            tracing::warn!(%note, "the supervisor journal needed attention");
        }
        let outcome = self.loop_until_stopped(&shutdown).await;
        // The pid file names the running supervisor. A supervisor that has stopped is
        // not running, so the file goes with it: a stale file is a claim about a
        // process that is gone.
        PidRecord::remove(&self.paths.pid_file);
        crate::state::clear_heartbeat(&self.paths);
        self.save_journal();
        Ok(outcome)
    }

    /// The main loop.
    async fn loop_until_stopped(&mut self, shutdown: &CancellationToken) -> SupervisorOutcome {
        let mut attempt: u32 = 0;
        let mut unhealthy_streak: u32 = 0;
        let health_interval =
            Duration::from_secs(self.config.service.health_check_interval_seconds.max(1));
        let recovery_interval = crate::recovery::recovery_interval(&self.config.service);
        loop {
            if shutdown.is_cancelled() {
                return SupervisorOutcome::Stopped {
                    reason: "the service was asked to stop".to_string(),
                    starts: self.journal.total_starts,
                };
            }
            attempt = attempt.saturating_add(1);
            let started_at = Instant::now();
            self.beat();
            let spec = self.command_spec();
            let server_log = RotatingLog::new(
                self.paths.server_log.clone(),
                self.config.service.log_max_bytes,
                self.config.service.log_max_files,
            );
            let stdout = match server_log.open() {
                Ok(file) => file,
                Err(error) => {
                    tracing::error!(%error, "the server log could not be opened");
                    return SupervisorOutcome::Stopped {
                        reason: format!("the server log could not be opened: {error}"),
                        starts: self.journal.total_starts,
                    };
                }
            };
            let stderr = match stdout.try_clone() {
                Ok(file) => file,
                Err(error) => {
                    tracing::error!(%error, "the server log could not be duplicated");
                    return SupervisorOutcome::Stopped {
                        reason: format!("the server log could not be duplicated: {error}"),
                        starts: self.journal.total_starts,
                    };
                }
            };
            let mut child = match ManagedChild::spawn(&spec, &stdout, &stderr) {
                Ok(child) => child,
                Err(error) => {
                    // The program could not be started at all. This is a permanent
                    // failure of the installation, not a crash, and it is reported
                    // rather than retried forever.
                    tracing::error!(%error, program = %spec.program.display(), "the server could not be started");
                    let record = ExitRecord {
                        at: chrono::Utc::now(),
                        attempt,
                        reason: format!("the server could not be started: {error}"),
                        exit_code: None,
                        signal: None,
                        ran_seconds: 0,
                    };
                    self.journal.record_exit(record.clone());
                    self.save_journal();
                    return SupervisorOutcome::PolicyRefused {
                        reason: format!(
                            "the server could not be started at all: {error}; check that {} exists",
                            spec.program.display()
                        ),
                        exit: Exit {
                            code: None,
                            signal: None,
                            ran: Duration::ZERO,
                        },
                        starts: self.journal.total_starts,
                    };
                }
            };
            let pid = child.pid();
            tracing::info!(pid = ?pid, attempt, "the server was started");
            self.journal.record_start(chrono::Utc::now());
            self.write_pid_record(pid);
            self.save_journal();
            self.run_recovery_pass().await;

            // The watch loop. It ends when the server ends, when the server stops
            // answering, or when the supervisor is asked to stop.
            let mut poll = tokio::time::interval(Duration::from_millis(POLL_INTERVAL_MS));
            poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let mut last_health = Instant::now();
            let mut last_recovery = Instant::now();
            let mut last_heartbeat = Instant::now();
            let event = loop {
                tokio::select! {
                    _ = shutdown.cancelled() => break WatchEvent::Stop,
                    _ = poll.tick() => {
                        if last_heartbeat.elapsed() >= HEARTBEAT_INTERVAL {
                            self.beat();
                            last_heartbeat = Instant::now();
                        }
                        if crate::state::stop_requested(&self.paths) {
                            tracing::info!("the supervisor was asked to stop");
                            break WatchEvent::Stop;
                        }
                        match child.try_wait() {
                            Ok(Some(status)) => {
                                break WatchEvent::Exited(Exit {
                                    code: status.code(),
                                    signal: crate::process::exit_signal_of(&status),
                                    ran: started_at.elapsed(),
                                });
                            }
                            Ok(None) => {}
                            Err(error) => {
                                tracing::warn!(%error, "the server's state could not be read");
                            }
                        }
                        if last_health.elapsed() >= health_interval {
                            // A server that is still starting up is not an unhealthy
                            // server. The grace period keeps the first probe from
                            // counting a slow start as a failure.
                            let starting = started_at.elapsed()
                                < Duration::from_secs(self.config.service.startup_grace_seconds);
                            if !starting {
                                if let Some(probe) = &self.probe {
                                    let report = probe.probe().await;
                                    self.last_health = Some(report.clone());
                                    if report.state == HealthState::Healthy {
                                        unhealthy_streak = 0;
                                        // The server is answering again, so an earlier
                                        // crash loop no longer describes the service.
                                        if self.journal.clear_crash_loop() {
                                            tracing::info!("the crash loop marker was cleared after a healthy probe");
                                            self.save_journal();
                                        }
                                    } else {
                                        unhealthy_streak = unhealthy_streak.saturating_add(1);
                                        tracing::warn!(
                                            state = report.state.as_str(),
                                            detail = %report.detail,
                                            streak = unhealthy_streak,
                                            "the server did not answer the health probe"
                                        );
                                        if unhealthy_streak
                                            >= self.config.service.health_check_failure_threshold
                                        {
                                            break WatchEvent::Unhealthy(report);
                                        }
                                    }
                                }
                            }
                            last_health = Instant::now();
                        }
                        if let Some(interval) = recovery_interval {
                            if last_recovery.elapsed() >= interval {
                                last_recovery = Instant::now();
                                self.run_recovery_pass().await;
                            }
                        }
                    }
                }
            };

            match event {
                WatchEvent::Stop => {
                    tracing::info!("the supervisor is stopping the server");
                    // A stop request is deliberately left in place: it is the marker
                    // that tells the watchdog this stop was sanctioned and must not be
                    // repaired. The next supervisor to start clears it.
                    let exit = child
                        .stop(Duration::from_secs(
                            self.config.service.shutdown_grace_seconds,
                        ))
                        .await
                        .unwrap_or(Exit {
                            code: None,
                            signal: None,
                            ran: started_at.elapsed(),
                        });
                    self.journal.record_exit(ExitRecord {
                        at: chrono::Utc::now(),
                        attempt,
                        reason: "the supervisor stopped the server".to_string(),
                        exit_code: exit.code,
                        signal: exit.signal,
                        ran_seconds: exit.ran.as_secs(),
                    });
                    self.save_journal();
                    return SupervisorOutcome::Stopped {
                        reason: "the service was asked to stop".to_string(),
                        starts: self.journal.total_starts,
                    };
                }
                WatchEvent::Unhealthy(report) => {
                    tracing::error!(
                        detail = %report.detail,
                        "the server stopped answering and is being restarted"
                    );
                    let exit = child
                        .stop(Duration::from_secs(
                            self.config.service.shutdown_grace_seconds,
                        ))
                        .await
                        .unwrap_or(Exit {
                            code: None,
                            signal: None,
                            ran: started_at.elapsed(),
                        });
                    self.journal.record_exit(ExitRecord {
                        at: chrono::Utc::now(),
                        attempt,
                        reason: format!(
                            "the server stopped answering the health probe: {}",
                            report.detail
                        ),
                        exit_code: exit.code,
                        signal: exit.signal,
                        ran_seconds: exit.ran.as_secs(),
                    });
                    self.save_journal();
                    if !self.unhealthy_restart_allowed() {
                        return SupervisorOutcome::PolicyRefused {
                            reason: "the restart policy does not allow a restart".to_string(),
                            exit,
                            starts: self.journal.total_starts,
                        };
                    }
                    self.wait_before_restart(attempt, shutdown).await;
                }
                WatchEvent::Exited(exit) => {
                    let reason = format!("the server ended with {}", exit.describe());
                    tracing::warn!(
                        code = ?exit.code,
                        signal = ?exit.signal,
                        ran_seconds = exit.ran.as_secs(),
                        "the server ended"
                    );
                    self.journal.record_exit(ExitRecord {
                        at: chrono::Utc::now(),
                        attempt,
                        reason: reason.clone(),
                        exit_code: exit.code,
                        signal: exit.signal,
                        ran_seconds: exit.ran.as_secs(),
                    });
                    self.save_journal();
                    self.run_recovery_pass().await;
                    if !self.should_restart_for(&exit) {
                        return SupervisorOutcome::PolicyRefused {
                            reason: format!(
                                "{reason}; the restart policy does not allow a restart"
                            ),
                            exit,
                            starts: self.journal.total_starts,
                        };
                    }
                    if let Some(crash_loop) = self.journal.detect_crash_loop(
                        chrono::Utc::now(),
                        self.config.service.max_restarts,
                        self.config.service.restart_window_seconds,
                    ) {
                        tracing::error!(summary = %crash_loop.summary, "the server is in a crash loop");
                        return SupervisorOutcome::CrashLoop {
                            crash_loop,
                            starts: self.journal.total_starts,
                        };
                    }
                    self.wait_before_restart(attempt, shutdown).await;
                }
            }
        }
    }

    /// Whether the restart policy allows a restart at all.
    ///
    /// A server that stopped answering is restarted whatever its exit code was: a
    /// server that was stopped cleanly because it was unhealthy is still unhealthy, and
    /// the policy that only restarts after a failure is about crashes, not about
    /// giving up.
    fn unhealthy_restart_allowed(&self) -> bool {
        !matches!(self.config.service.restart_policy, RestartPolicy::Never)
    }

    /// Whether the restart policy allows a restart after this exit.
    fn should_restart_for(&self, exit: &Exit) -> bool {
        match self.config.service.restart_policy {
            RestartPolicy::Never => false,
            RestartPolicy::Always => true,
            RestartPolicy::OnFailure => !exit.is_clean(),
        }
    }

    /// Wait before the next start, and give up when the supervisor is asked to stop.
    async fn wait_before_restart(&self, attempt: u32, shutdown: &CancellationToken) {
        let delay = self.backoff.delay(attempt);
        tracing::info!(
            delay_ms = delay.as_millis() as u64,
            attempt,
            "waiting before the next start"
        );
        let deadline = Instant::now() + delay;
        // The wait can outlast the watchdog's stale threshold with an aggressive
        // health configuration, so the heartbeat keeps moving while the supervisor
        // waits on purpose. A deliberate wait must never look like a hung process.
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            tokio::select! {
                _ = shutdown.cancelled() => break,
                _ = tokio::time::sleep(remaining.min(HEARTBEAT_INTERVAL)) => {
                    self.beat();
                }
            }
        }
    }

    /// Record that the supervisor's loop is still making progress.
    fn beat(&self) {
        if let Err(error) = crate::state::write_heartbeat(&self.paths) {
            tracing::warn!(%error, "the supervisor heartbeat could not be written");
        }
    }

    /// Run the recovery pass and record what it did.
    async fn run_recovery_pass(&mut self) {
        let Some(recovery) = &self.recovery else {
            return;
        };
        let report = recovery.run().await;
        for outcome in &report.outcomes {
            if outcome.succeeded {
                tracing::info!(action = outcome.action.as_str(), detail = %outcome.detail, "recovery");
            } else {
                tracing::warn!(action = outcome.action.as_str(), detail = %outcome.detail, "recovery failed");
            }
        }
    }

    /// The command the server is started with.
    fn command_spec(&self) -> CommandSpec {
        let mut spec = CommandSpec::new(self.config.program.clone(), self.config.args.clone());
        for (key, value) in &self.config.env {
            spec = spec.env(key, value);
        }
        if let Some(directory) = &self.config.current_dir {
            spec = spec.current_dir(directory.clone());
        }
        spec
    }

    /// Write the pid record.
    fn write_pid_record(&self, server_pid: Option<u32>) {
        let record = PidRecord {
            pid: std::process::id(),
            started_at: chrono::Utc::now(),
            version: phoenix_core::VERSION.to_string(),
            server_pid,
        };
        if let Err(error) = record.save(&self.paths.pid_file) {
            tracing::warn!(%error, "the pid file could not be written");
        }
    }

    /// Write the journal to disk.
    fn save_journal(&mut self) {
        if let Err(error) = self.journal.save(&self.paths.journal_file) {
            tracing::warn!(%error, "the supervisor journal could not be written");
        }
    }

    /// Deal with a server that outlived its supervisor.
    ///
    /// When a supervisor is killed outright — a power cut, a `kill -9` — the server it
    /// started keeps running. The next supervisor finds the pid file, sees a supervisor
    /// that is no longer there, and finds a server that is. That server is holding the
    /// port the new supervisor needs, so it is stopped first.
    fn recover_orphan_server(&self) {
        let (record, note) = PidRecord::load(&self.paths.pid_file);
        if let Some(note) = note {
            tracing::warn!(%note, "the pid file needed attention");
        }
        let Some(record) = record else {
            return;
        };
        if record.pid == std::process::id() {
            return;
        }
        if crate::state::process_is_alive(record.pid) {
            // Another supervisor holds the lock, or is about to. Nothing to do.
            return;
        }
        let Some(server_pid) = record.server_pid else {
            PidRecord::remove(&self.paths.pid_file);
            return;
        };
        match crate::state::process_identity(server_pid) {
            crate::state::ProcessIdentity::Gone => {
                PidRecord::remove(&self.paths.pid_file);
                return;
            }
            crate::state::ProcessIdentity::Phoenix => {}
            crate::state::ProcessIdentity::Other | crate::state::ProcessIdentity::Unknown => {
                // The identifier has been reused by something that is not Phoenix, or it
                // names a process Phoenix is not allowed to look at. Killing it would
                // be worse than leaving it alone.
                tracing::warn!(
                    pid = server_pid,
                    "the recorded server process could not be confirmed as Phoenix; it was left alone"
                );
                PidRecord::remove(&self.paths.pid_file);
                return;
            }
        }
        tracing::warn!(
            pid = server_pid,
            "a server from an earlier supervisor is still running and is being stopped"
        );
        if let Err(error) = crate::process::terminate_pid(server_pid) {
            tracing::warn!(%error, pid = server_pid, "the orphaned server could not be stopped");
        }
        PidRecord::remove(&self.paths.pid_file);
    }
}

/// What ended the watch loop.
enum WatchEvent {
    /// The supervisor was asked to stop.
    Stop,
    /// The server ended on its own.
    Exited(Exit),
    /// The server stopped answering.
    Unhealthy(HealthReport),
}
