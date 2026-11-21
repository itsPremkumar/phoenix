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

const POLL_INTERVAL_MS: u64 = 500;

const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Debug, thiserror::Error)]
pub enum SupervisorError {
    #[error("the service directories could not be prepared: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Probe(String),
    #[error("the supervisor journal could not be written: {0}")]
    Journal(std::io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum SupervisorOutcome {
    Stopped {
        reason: String,
        starts: u64,
    },
    CrashLoop {
        crash_loop: CrashLoop,
        starts: u64,
    },
    PolicyRefused {
        reason: String,
        exit: Exit,
        starts: u64,
    },
}

impl SupervisorOutcome {
    pub fn is_stopped(&self) -> bool {
        matches!(self, SupervisorOutcome::Stopped { .. })
    }

    pub fn exit_code(&self) -> i32 {
        match self {
            SupervisorOutcome::Stopped { .. } => 0,
            SupervisorOutcome::CrashLoop { .. } => 70,
            SupervisorOutcome::PolicyRefused { .. } => 70,
        }
    }
}

#[derive(Clone)]
pub struct SupervisorConfig {
    pub service: ServiceConfig,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub current_dir: Option<PathBuf>,
    pub health_base_url: String,
    pub api_token: Option<String>,
    pub database_path: PathBuf,
    pub state_home: PathBuf,
    /// The datastore, when the host can open one. The supervisor uses it to
    /// ESCALATE instead of going silent: a crash loop, a wedged restart, or a
    /// health failure writes an operator-addressed message the agent surfaces.
    pub store: Option<std::sync::Arc<phoenix_storage_surrealdb::Store>>,
}

impl SupervisorConfig {
    pub fn log_dir(&self) -> PathBuf {
        if self.service.log_dir.trim().is_empty() {
            self.state_home.join("logs")
        } else {
            PathBuf::from(self.service.log_dir.trim())
        }
    }
}

pub struct Supervisor {
    config: SupervisorConfig,
    paths: ServicePaths,
    journal: SupervisorJournal,
    backoff: BackoffPolicy,
    probe: Option<HealthProbe>,
    recovery: Option<Recovery>,
    store: Option<std::sync::Arc<phoenix_storage_surrealdb::Store>>,
    pub journal_note: Option<String>,
    pub last_health: Option<HealthReport>,
}

impl std::fmt::Debug for Supervisor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The store handle is intentionally omitted: `Store` is not Debug and
        // its internals are not interesting in a supervisor trace line.
        f.debug_struct("Supervisor")
            .field("program", &self.config.program)
            .field("journal_note", &self.journal_note)
            .finish_non_exhaustive()
    }
}

impl Supervisor {
    pub fn new(config: SupervisorConfig) -> Result<Self, SupervisorError> {
        let paths = ServicePaths::with_log_dir(config.state_home.clone(), config.log_dir());
        // Capture the store handle before `config` moves into the struct.
        let store = config.store.clone();
        let loaded = SupervisorJournal::load(&paths.journal_file);
        let probe = HealthProbe::new(
            &config.health_base_url,
            Duration::from_secs(config.service.health_check_timeout_seconds.max(1)),
            config.api_token.clone(),
        )
        .ok();
        let recovery = Some(
            Recovery::new(
                config.store.clone(),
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
            store,
            journal_note: loaded.note,
            last_health: None,
        })
    }

    pub fn paths(&self) -> &ServicePaths {
        &self.paths
    }

    pub fn journal(&self) -> &SupervisorJournal {
        &self.journal
    }

    pub async fn run(
        &mut self,
        shutdown: CancellationToken,
    ) -> Result<SupervisorOutcome, SupervisorError> {
        self.paths.ensure_directories()?;
        let _lock = InstanceLock::acquire(&self.paths.lock_file)?;
        crate::state::clear_stop_request(&self.paths);
        self.beat();
        self.recover_orphan_server();
        if let Some(note) = &self.journal_note {
            tracing::warn!(%note, "the supervisor journal needed attention");
        }
        let outcome = self.loop_until_stopped(&shutdown).await;
        PidRecord::remove(&self.paths.pid_file);
        crate::state::clear_heartbeat(&self.paths);
        self.save_journal();
        Ok(outcome)
    }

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
                            let starting = started_at.elapsed()
                                < Duration::from_secs(self.config.service.startup_grace_seconds);
                            if !starting {
                                if let Some(probe) = &self.probe {
                                    let report = probe.probe().await;
                                    self.last_health = Some(report.clone());
                                    if report.state == HealthState::Healthy {
                                        unhealthy_streak = 0;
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
                    // A server that stays up but keeps failing health probes
                    // must be subject to the same crash-loop bound as one that
                    // exits; otherwise it restarts forever.
                    if let Some(crash_loop) = self.journal.detect_crash_loop(
                        chrono::Utc::now(),
                        self.config.service.max_restarts,
                        self.config.service.restart_window_seconds,
                    ) {
                        tracing::error!(summary = %crash_loop.summary, "the server is in a crash loop");
                        self.escalate(&format!(
                            "CRASH LOOP: {} — kill switch engaged; the supervisor will retry after a cool-down",
                            crash_loop.summary
                        ));
                        if let Some(store) = &self.store {
                            let _ = store
                                .set_kill_switch(
                                    true,
                                    Some(format!("crash loop: {}", crash_loop.summary).as_str()),
                                    "supervisor",
                                )
                                .await;
                        }
                        self.wait_before_restart(attempt.saturating_add(6), shutdown).await;
                        self.journal.clear_crash_loop();
                        self.save_journal();
                        self.beat();
                        continue;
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
                        self.escalate(&format!(
                            "CRASH LOOP: {} — kill switch engaged; the supervisor will retry after a cool-down",
                            crash_loop.summary
                        ));
                        if let Some(store) = &self.store {
                            let _ = store
                                .set_kill_switch(
                                    true,
                                    Some(format!("crash loop: {}", crash_loop.summary).as_str()),
                                    "supervisor",
                                )
                                .await;
                        }
                        self.wait_before_restart(attempt.saturating_add(6), shutdown).await;
                        self.journal.clear_crash_loop();
                        self.save_journal();
                        self.beat();
                        continue;
                    }
                    self.wait_before_restart(attempt, shutdown).await;
                }
            }
        }
    }

    fn unhealthy_restart_allowed(&self) -> bool {
        !matches!(self.config.service.restart_policy, RestartPolicy::Never)
    }

    fn should_restart_for(&self, exit: &Exit) -> bool {
        match self.config.service.restart_policy {
            RestartPolicy::Never => false,
            RestartPolicy::Always => true,
            RestartPolicy::OnFailure => !exit.is_clean(),
        }
    }

    async fn wait_before_restart(&self, attempt: u32, shutdown: &CancellationToken) {
        let delay = self.backoff.delay(attempt);
        tracing::info!(
            delay_ms = delay.as_millis() as u64,
            attempt,
            "waiting before the next start"
        );
        let deadline = Instant::now() + delay;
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

    /// Write one operator-addressed escalation through the datastore.
    ///
    /// Best effort: a supervisor without a store (or with a dead store) logs
    /// instead — the escalation must never take the watchdog down with it.
    fn escalate(&self, summary: &str) {
        tracing::error!(summary, "supervisor escalation");
        if let Some(store) = &self.store {
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                let summary = summary.to_string();
                let store = store.clone();
                handle.spawn(async move {
                    let _ = store
                        .send_agent_message(
                            None,
                            Some("ops"),
                            "supervisor",
                            Some("operator"),
                            Some("escalation"),
                            &summary,
                            None,
                            None,
                        )
                        .await;
                });
            }
        }
    }

    fn beat(&self) {
        if let Err(error) = crate::state::write_heartbeat(&self.paths) {
            tracing::warn!(%error, "the supervisor heartbeat could not be written");
        }
    }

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

    fn save_journal(&mut self) {
        if let Err(error) = self.journal.save(&self.paths.journal_file) {
            tracing::warn!(%error, "the supervisor journal could not be written");
        }
    }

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

enum WatchEvent {
    Stop,
    Exited(Exit),
    Unhealthy(HealthReport),
}
