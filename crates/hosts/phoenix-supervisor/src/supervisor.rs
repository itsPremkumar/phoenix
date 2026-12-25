use std::path::PathBuf;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use phoenix_config::{RestartPolicy, ServiceConfig};

use crate::backoff::BackoffPolicy;
use crate::datastore::LazyStore;
use crate::health::{HealthProbe, HealthReport, HealthState};
use crate::journal::{CrashLoop, ExitRecord, SupervisorJournal};
use crate::logs::RotatingLog;
use crate::process::{CommandSpec, Exit, ManagedChild};
use crate::recovery::Recovery;
use crate::state::{InstanceLock, PidRecord, ServicePaths};

const POLL_INTERVAL_MS: u64 = 500;

const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(5);

/// Readiness-probe spacing while the current child has never reported
/// healthy: a server that becomes ready just after a probe is noticed within
/// a second instead of after a full configured health interval.
const FAST_PROBE_INTERVAL: Duration = Duration::from_secs(1);

/// How recently the server log must have been written for a boot to count as
/// still in progress after the configured startup grace has elapsed.
const STARTUP_PROGRESS_WINDOW: Duration = Duration::from_secs(60);

/// Hard cap on progress-extended startup. A server that logs forever without
/// becoming ready is still restarted eventually.
const STARTUP_PROGRESS_MAX: Duration = Duration::from_secs(600);

/// Minimum spacing between `phoenix.supervisor.startup.waiting` events while
/// a boot is progress-extending past its grace. The health check that drives
/// [`startup_still_progressing`] runs every health interval, so without this
/// throttle a chatty slow boot would emit the event on every tick.
const STARTUP_WAITING_LOG_INTERVAL: Duration = Duration::from_secs(30);

/// The reason prefix every supervisor-engaged fleet kill switch carries
/// (`engage_kill_switch` writes it). A foreign switch with any other reason
/// may be an operator pin and must never be adopted for automatic release.
const SUPERVISOR_KILL_SWITCH_REASON_PREFIX: &str = "crash loop:";

/// Whether a boot should still be treated as starting rather than hung.
///
/// The configured startup grace alone is too short on slow hosts: a real boot
/// can take minutes, and restarting it at 30 s guarantees it can never finish.
/// While the server keeps writing its startup log, keep waiting; the hard cap
/// keeps a log-spamming failure bounded.
fn startup_still_progressing(
    elapsed: Duration,
    grace: Duration,
    log_age: Option<Duration>,
    progress_window: Duration,
    progress_max: Duration,
) -> bool {
    if elapsed < grace {
        return true;
    }
    if elapsed >= progress_max {
        return false;
    }
    log_age.is_some_and(|age| age < progress_window)
}

/// Whether a boot is past its configured grace yet still treated as starting
/// only because the server log keeps moving. This narrower state (a subset
/// of [`startup_still_progressing`], which also covers the grace itself) is
/// the "progress-extending" window in which `startup.waiting` is emitted:
/// inside the grace there is nothing surprising to explain.
fn startup_progress_extending(
    elapsed: Duration,
    grace: Duration,
    log_age: Option<Duration>,
    progress_window: Duration,
    progress_max: Duration,
) -> bool {
    elapsed >= grace
        && startup_still_progressing(elapsed, grace, log_age, progress_window, progress_max)
}

/// Readiness may stay pending while the process is completing a slow startup,
/// but the existing hard progress cap still requires recovery from a wedged
/// boot.
fn startup_health_is_pending(state: HealthState, elapsed: Duration) -> bool {
    state == HealthState::Starting && elapsed < STARTUP_PROGRESS_MAX
}

/// Whether a `startup.waiting` event may be emitted now: the first time, or
/// once at least [`STARTUP_WAITING_LOG_INTERVAL`] has passed since the last
/// one.
fn startup_waiting_due(last_emitted: Option<Instant>, now: Instant) -> bool {
    last_emitted
        .is_none_or(|last| now.saturating_duration_since(last) >= STARTUP_WAITING_LOG_INTERVAL)
}

/// A schema incompatibility is terminal: the same binary fails the same way
/// against the same database, so restarting only hides the deployment error.
fn is_terminal_exit(exit: &Exit) -> bool {
    exit.code == Some(crate::EXIT_SCHEMA_INCOMPATIBLE)
}

/// The identity of one child failure. Two failures are "identical" when their
/// exit shape matches, so the supervisor only escalates a genuinely repeating
/// failure instead of an alternating set of different ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FailureSignature {
    exit_code: i64,
    signal: i64,
}

impl FailureSignature {
    fn from_exit(exit: &Exit) -> Self {
        Self {
            exit_code: exit.code.map(i64::from).unwrap_or(-1),
            signal: exit.signal.map(i64::from).unwrap_or(-1),
        }
    }

    /// A child stopped because its health probe failed. Deliberately distinct
    /// from any real exit shape: the stop's own exit code is an artifact of
    /// the supervisor, not the failure being diagnosed.
    fn unhealthy() -> Self {
        Self {
            exit_code: -2,
            signal: -1,
        }
    }
}

/// Consecutive identical failures across restarts. A healthy probe or a clean
/// exit resets it, so only an endlessly repeating failure escalates.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct FailureStreak {
    signature: Option<FailureSignature>,
    count: u32,
}

impl FailureStreak {
    fn record(&mut self, signature: FailureSignature) -> u32 {
        if self.signature == Some(signature) {
            self.count = self.count.saturating_add(1);
        } else {
            self.signature = Some(signature);
            self.count = 1;
        }
        self.count
    }

    fn reset(&mut self) {
        self.signature = None;
        self.count = 0;
    }
}

/// The number of consecutive identical failures that exhausts the restart
/// budget. `max_restarts` is defined per window; reusing it here also bounds a
/// slow loop (for example a 60 s backoff) that never fills the window.
fn consecutive_failure_limit(service: &ServiceConfig) -> u32 {
    service.max_restarts.saturating_add(1)
}

/// One restart decision, extracted from the former `should_restart_for` so
/// every decision can explain itself in a single `restart.decision` event.
///
/// `exit_code` is always present and numeric: -1 when the process died by
/// signal (or otherwise has no code), a sentinel that cannot be a real exit
/// code in this classification. `backoff_ms` is the deterministic backoff
/// ceiling for `attempt` ([`BackoffPolicy::ceiling_for`]) when restarting
/// and 0 when not; the actual jittered wait is logged separately by
/// `wait_before_restart`. Taking the ceiling keeps the decision pure (no RNG
/// draw) and guarantees logging can never change the wait that is taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RestartDecision {
    restart: bool,
    terminal: bool,
    policy: RestartPolicy,
    exit_code: i64,
    attempt: u32,
    backoff_ms: u64,
}

/// The pure restart decision for one exit. Semantics are exactly those the
/// former `should_restart_for` had: a terminal (schema-incompatible) exit
/// never restarts whatever the policy; `Never` never restarts; `Always`
/// always restarts; `OnFailure` restarts only a non-clean exit.
fn restart_decision(
    exit: &Exit,
    policy: RestartPolicy,
    attempt: u32,
    backoff: &BackoffPolicy,
) -> RestartDecision {
    let terminal = is_terminal_exit(exit);
    let restart = if terminal {
        false
    } else {
        match policy {
            RestartPolicy::Never => false,
            RestartPolicy::Always => true,
            RestartPolicy::OnFailure => !exit.is_clean(),
        }
    };
    RestartDecision {
        restart,
        terminal,
        policy,
        exit_code: exit.code.map(i64::from).unwrap_or(-1),
        attempt,
        backoff_ms: if restart {
            backoff.ceiling_for(attempt).as_millis() as u64
        } else {
            0
        },
    }
}

/// Emit `phoenix.supervisor.restart.decision` for one decision.
///
/// Every decision is emitted (restarts are rare and terminal exits must be
/// visible), at INFO when the server will restart or the exit is terminal
/// and at DEBUG for a routine policy decline (a clean exit under
/// `on-failure`, or any exit under `never`), which is per-exit detail rather
/// than a lifecycle milestone. The child is always named: a restart event
/// without an identity is what made an endless loop hard to attribute.
fn log_restart_decision(decision: &RestartDecision, child: &std::path::Path) {
    if decision.restart || decision.terminal {
        tracing::info!(
            child = %child.display(),
            attempt = decision.attempt,
            exit_code = decision.exit_code,
            terminal = decision.terminal,
            policy = decision.policy.as_str(),
            backoff_ms = decision.backoff_ms,
            restart = decision.restart,
            "phoenix.supervisor.restart.decision"
        );
    } else {
        tracing::debug!(
            child = %child.display(),
            attempt = decision.attempt,
            exit_code = decision.exit_code,
            terminal = decision.terminal,
            policy = decision.policy.as_str(),
            backoff_ms = decision.backoff_ms,
            restart = decision.restart,
            "phoenix.supervisor.restart.decision"
        );
    }
}

/// The local datastore sidecar writes its PID here on spawn and removes it on
/// graceful shutdown. A stale marker means a forced kill may have left a lock
/// behind (SL-12); `surreal_sidecar.rs` owns the write side of this contract.
pub const SIDECAR_PID_FILE: &str = "surreal-sidecar.pid";

#[derive(Debug, thiserror::Error)]
pub enum SupervisorError {
    #[error("a supervisor I/O operation failed: {0}")]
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
    /// The datastore, opened on first use. The supervisor uses it to ESCALATE
    /// instead of going silent: a crash loop, a wedged restart, or a health
    /// failure writes an operator-addressed message the agent surfaces. It is
    /// never opened before the server child is spawned, so a slow repository
    /// open cannot delay a service start.
    pub store: LazyStore,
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
    store: LazyStore,
    pub journal_note: Option<String>,
    pub last_health: Option<HealthReport>,
    /// Mirrors the fleet kill switch so status/health consumers can see that
    /// autopilot is being suppressed instead of silently skipping ticks.
    pub autopilot_suppressed: bool,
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
        let probe = if config.health_base_url.trim().is_empty() {
            None
        } else {
            Some(
                HealthProbe::new(
                    &config.health_base_url,
                    probe_timeout(config.service.health_check_timeout_seconds),
                    config.api_token.clone(),
                )
                .map_err(SupervisorError::Probe)?,
            )
        };
        let mut recovery = Recovery::new(
            config.store.clone(),
            paths.log_dir.clone(),
            crate::recovery::watched_path(&config.database_path.to_string_lossy()),
            config.service.min_free_disk_mb * 1024 * 1024,
        )
        .with_log_limits(config.service.log_max_bytes, config.service.log_max_files)
        .with_active_log(paths.server_log.clone())
        .with_sidecar_pid_file(paths.service_dir.join(SIDECAR_PID_FILE));
        // SL-03: wire the storage agent's real durability barrier into the
        // recovery call site. The fake `PRAGMA wal_checkpoint` path is gone.
        // The adapter resolves the lazily-opened store when it runs, so wiring
        // it never opens the datastore at construction time.
        recovery = recovery.with_checkpoint(crate::recovery::CheckpointAdapter::new({
            let store = store.clone();
            move || {
                let store = store.clone();
                async move {
                    match store.get().await {
                        Some(store) => store.checkpoint_database().await.map(|_| ()),
                        None => Err(phoenix_core::PhoenixError::Unavailable(
                            "the supervisor datastore is not available for a checkpoint"
                                .to_string(),
                        )),
                    }
                }
            }
        }));
        let recovery = Some(recovery);
        let autopilot_suppressed = loaded.journal.kill_switch.is_some();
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
            autopilot_suppressed,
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
        crate::state::clear_stop_request(&self.paths)?;
        self.recover_orphan_server().await?;
        crate::state::write_heartbeat(&self.paths)?;
        // AUTO-03: a switch engaged by a previous generation must not stay
        // orphaned just because this journal has no record of it. The store
        // opens lazily, so before the server is spawned only an already-open
        // handle can be reconciled; otherwise the post-spawn recovery pass
        // does it. The child spawn must never wait on the datastore.
        if self.store.peek().is_some() {
            self.reconcile_kill_switch().await;
        }
        if let Some(note) = &self.journal_note {
            tracing::warn!(%note, "the supervisor journal needed attention");
        }
        let outcome = self.loop_until_stopped(&shutdown).await;
        let pid_cleanup = if outcome.is_ok() {
            PidRecord::remove(&self.paths.pid_file)
        } else {
            tracing::error!(
                pid_file = %self.paths.pid_file.display(),
                "the supervisor is retaining its child record so watchdog recovery can reconcile it"
            );
            Ok(())
        };
        if let Err(error) = &pid_cleanup {
            tracing::error!(
                pid_file = %self.paths.pid_file.display(),
                %error,
                "the supervisor PID record could not be removed after shutdown"
            );
        }
        let heartbeat_cleanup = crate::state::clear_heartbeat(&self.paths);
        if let Err(error) = &heartbeat_cleanup {
            tracing::error!(
                heartbeat_file = %self.paths.heartbeat_file.display(),
                %error,
                "the supervisor heartbeat could not be removed after shutdown"
            );
        }
        self.save_journal();
        match outcome {
            Ok(outcome) => pid_cleanup
                .and(heartbeat_cleanup)
                .map(|()| outcome)
                .map_err(SupervisorError::Io),
            Err(error) => Err(error),
        }
    }

    async fn loop_until_stopped(
        &mut self,
        shutdown: &CancellationToken,
    ) -> Result<SupervisorOutcome, SupervisorError> {
        let mut attempt: u32 = 0;
        let mut unhealthy_streak: u32;
        let mut healthy_streak: u32 = 0;
        let mut failure_streak = FailureStreak::default();
        let health_interval =
            Duration::from_secs(self.config.service.health_check_interval_seconds.max(1));
        let recovery_interval = crate::recovery::recovery_interval(&self.config.service);
        // A terminal restart loop from an earlier generation stays in force
        // until its cooldown has elapsed (or an operator clears the marker):
        // starting the child again inside that window would resume the very
        // loop that just stopped and hide the failure the marker surfaces.
        if let Some(crash_loop) = self.journal.crash_loop.clone() {
            let deadline = crash_loop.cooldown_deadline(self.crash_loop_cooldown().as_secs());
            if Utc::now() < deadline {
                tracing::error!(
                    child = %self.config.program.display(),
                    summary = %crash_loop.summary,
                    "the server is still inside a terminal restart-loop cooldown; it is not being started"
                );
                return Ok(SupervisorOutcome::CrashLoop {
                    crash_loop,
                    starts: self.journal.total_starts,
                });
            }
        }
        loop {
            if shutdown.is_cancelled() {
                return Ok(SupervisorOutcome::Stopped {
                    reason: "the service was asked to stop".to_string(),
                    starts: self.journal.total_starts,
                });
            }
            attempt = attempt.saturating_add(1);
            // A new process gets a fresh failure streak. Without this, one
            // unhealthy probe after every restart re-triggers the threshold
            // immediately and produces a tight restart loop.
            unhealthy_streak = 0;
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
                    return Ok(SupervisorOutcome::Stopped {
                        reason: format!("the server log could not be opened: {error}"),
                        starts: self.journal.total_starts,
                    });
                }
            };
            let stderr = match stdout.try_clone() {
                Ok(file) => file,
                Err(error) => {
                    tracing::error!(%error, "the server log could not be duplicated");
                    return Ok(SupervisorOutcome::Stopped {
                        reason: format!("the server log could not be duplicated: {error}"),
                        starts: self.journal.total_starts,
                    });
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
                    return Ok(SupervisorOutcome::PolicyRefused {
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
                    });
                }
            };
            let pid = child.pid();
            tracing::info!(pid = ?pid, attempt, child = %spec.program.display(), "the server was started");
            self.journal.record_start(chrono::Utc::now());
            self.write_pid_record(pid);
            self.save_journal();
            if !self.run_recovery_pass_until_stopped(shutdown).await {
                tracing::info!(
                    "the first recovery pass was abandoned because the service is stopping"
                );
            }

            let mut poll = tokio::time::interval(Duration::from_millis(POLL_INTERVAL_MS));
            poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let mut last_health = Instant::now();
            // Whether the current child has reported healthy at least once.
            // Until it has, the probe runs at the fast startup interval so a
            // server that becomes ready just after a probe is noticed
            // promptly; afterwards the configured interval applies.
            let mut ever_healthy = false;
            let mut last_recovery = Instant::now();
            let mut last_heartbeat = Instant::now();
            // Per-child throttle state for `startup.waiting`; reset on every
            // spawn alongside the other poll-loop instants above.
            let mut last_startup_waiting_log: Option<Instant> = None;
            let event = loop {
                tokio::select! {
                    _ = shutdown.cancelled() => break WatchEvent::Stop,
                    _ = poll.tick() => {
                        if last_heartbeat.elapsed() >= HEARTBEAT_INTERVAL {
                            self.beat();
                            last_heartbeat = Instant::now();
                        }
                        if crate::state::stop_requested(&self.paths, self.stop_request_ttl()) {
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
                        if last_health.elapsed() >= probe_delay(health_interval, ever_healthy) {
                            if !self.startup_in_progress(
                                started_at,
                                &mut last_startup_waiting_log,
                            ) {
                                if let Some(probe) = &self.probe {
                                    let report = probe.probe().await;
                                    self.last_health = Some(report.clone());
                                    if startup_health_is_pending(report.state, started_at.elapsed()) {
                                        unhealthy_streak = 0;
                                        healthy_streak = 0;
                                        tracing::debug!(
                                            detail = %report.detail,
                                            "the server is live and still initializing"
                                        );
                                    } else if report.state == HealthState::Healthy {
                                        ever_healthy = true;
                                        unhealthy_streak =
                                            unhealthy_streak_after_probe(unhealthy_streak, true);
                                        healthy_streak = healthy_streak.saturating_add(1);
                                        // A healthy heartbeat breaks any run of
                                        // identical failures: only an
                                        // unbroken loop escalates.
                                        failure_streak.reset();
                                        // SL-09: a sustained healthy run restores the base
                                        // backoff. Without this the attempt counter only ever
                                        // grows and every later restart waits at the ceiling.
                                        attempt = backoff_attempt_after_healthy(
                                            attempt,
                                            healthy_streak,
                                            self.kill_switch_healthy_streak_target(),
                                        );
                                        // SL-04/05: a healthy probe records recovery but keeps
                                        // the persisted marker until the watchdog's cooldown
                                        // has actually elapsed.
                                        let now = Utc::now();
                                        let mut changed = self.journal.mark_crash_loop_recovered(now);
                                        changed |= self.journal.clear_crash_loop_if_expired(
                                            now,
                                            self.crash_loop_cooldown().as_secs(),
                                        );
                                        if changed {
                                            tracing::info!("the crash loop cooldown was honored and recorded");
                                            self.save_journal();
                                        }
                                        self.maybe_release_kill_switch(healthy_streak).await;
                                    } else {
                                        unhealthy_streak =
                                            unhealthy_streak_after_probe(unhealthy_streak, false);
                                        healthy_streak = 0;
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
                                } else {
                                    self.recover_without_health_probe(started_at).await;
                                }
                            }
                            last_health = Instant::now();
                        }
                        if let Some(interval) = recovery_interval {
                            if last_recovery.elapsed() >= interval {
                                last_recovery = Instant::now();
                                if !self.run_recovery_pass_until_stopped(shutdown).await {
                                    break WatchEvent::Stop;
                                }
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
                        .map_err(|error| {
                            tracing::error!(%error, pid = ?child.pid(), "the server stop could not be confirmed");
                            error
                        })?;
                    self.journal.record_exit(ExitRecord {
                        at: chrono::Utc::now(),
                        attempt,
                        reason: "the supervisor stopped the server".to_string(),
                        exit_code: exit.code,
                        signal: exit.signal,
                        ran_seconds: exit.ran.as_secs(),
                    });
                    self.save_journal();
                    return Ok(SupervisorOutcome::Stopped {
                        reason: "the service was asked to stop".to_string(),
                        starts: self.journal.total_starts,
                    });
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
                        .map_err(|error| {
                            tracing::error!(%error, pid = ?child.pid(), "the unhealthy server stop could not be confirmed");
                            error
                        })?;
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
                        return Ok(SupervisorOutcome::PolicyRefused {
                            reason: "the restart policy does not allow a restart".to_string(),
                            exit,
                            starts: self.journal.total_starts,
                        });
                    }
                    // A server that stays up but keeps failing health probes
                    // must be subject to the same bounds as one that exits;
                    // otherwise it restarts forever.
                    let failures = failure_streak.record(FailureSignature::unhealthy());
                    if failures >= consecutive_failure_limit(&self.config.service) {
                        let crash_loop = self.record_exhausted_restart_budget(
                            failures,
                            "the server kept failing its health probe",
                        );
                        return Ok(self.escalate_restart_loop(crash_loop).await);
                    }
                    if let Some(crash_loop) = self.journal.detect_crash_loop(
                        Utc::now(),
                        self.config.service.max_restarts,
                        self.config.service.restart_window_seconds,
                        self.crash_loop_cooldown().as_secs(),
                    ) {
                        return Ok(self.escalate_restart_loop(crash_loop).await);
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
                    let decision = restart_decision(
                        &exit,
                        self.config.service.restart_policy,
                        attempt,
                        &self.backoff,
                    );
                    log_restart_decision(&decision, &self.config.program);
                    if !decision.restart {
                        return Ok(SupervisorOutcome::PolicyRefused {
                            reason: if decision.terminal {
                                format!(
                                    "{reason}; the database schema is incompatible with this \
                                     binary, so a restart cannot help"
                                )
                            } else {
                                format!("{reason}; the restart policy does not allow a restart")
                            },
                            exit,
                            starts: self.journal.total_starts,
                        });
                    }
                    if exit.is_clean() {
                        failure_streak.reset();
                    } else {
                        let failures = failure_streak.record(FailureSignature::from_exit(&exit));
                        if failures >= consecutive_failure_limit(&self.config.service) {
                            let crash_loop = self.record_exhausted_restart_budget(
                                failures,
                                &format!("last exit: {}", exit.describe()),
                            );
                            return Ok(self.escalate_restart_loop(crash_loop).await);
                        }
                    }
                    if let Some(crash_loop) = self.journal.detect_crash_loop(
                        Utc::now(),
                        self.config.service.max_restarts,
                        self.config.service.restart_window_seconds,
                        self.crash_loop_cooldown().as_secs(),
                    ) {
                        return Ok(self.escalate_restart_loop(crash_loop).await);
                    }
                    self.wait_before_restart(attempt, shutdown).await;
                }
            }
        }
    }

    fn unhealthy_restart_allowed(&self) -> bool {
        !matches!(self.config.service.restart_policy, RestartPolicy::Never)
    }

    /// Persist a crash-loop marker for a restart budget exhausted by
    /// consecutive identical failures. The time-window detector may still be
    /// far from full (a 60 s backoff yields few exits per window), so this is
    /// the bound that catches slow, endless loops.
    fn record_exhausted_restart_budget(&mut self, failures: u32, detail: &str) -> CrashLoop {
        let child = self.config.program.display().to_string();
        let summary = format!(
            "the child {child} failed {failures} consecutive times with the same result ({detail}); \
             the restart budget (max_restarts={}) was exhausted and the supervisor stopped restarting it",
            self.config.service.max_restarts
        );
        let crash_loop = self.journal.record_crash_loop(
            Utc::now(),
            failures,
            self.config.service.restart_window_seconds,
            self.crash_loop_cooldown().as_secs(),
            summary,
        );
        self.save_journal();
        crash_loop
    }

    /// The terminal restart-loop state: no further restart happens, the
    /// failure is persisted for status/log, and the kill switch suppresses
    /// autopilot until the marker's cooldown (or an operator reset) retires it.
    async fn escalate_restart_loop(&mut self, crash_loop: CrashLoop) -> SupervisorOutcome {
        tracing::error!(
            child = %self.config.program.display(),
            failures = crash_loop.restarts_in_window,
            summary = %crash_loop.summary,
            "phoenix.supervisor.restart.exhausted"
        );
        self.engage_kill_switch(&crash_loop.summary).await;
        self.escalate(&crash_loop.summary);
        self.save_journal();
        SupervisorOutcome::CrashLoop {
            crash_loop,
            starts: self.journal.total_starts,
        }
    }

    /// A server that keeps writing its startup log is still starting, not
    /// hung; see [`startup_still_progressing`]. While the boot is
    /// progress-extending past its grace, emit `startup.waiting` at most
    /// once per [`STARTUP_WAITING_LOG_INTERVAL`] (tracked by the caller in
    /// the poll loop, reset per spawn): `elapsed_s` is the age of this
    /// spawn, `grace_s` the configured startup grace, `log_age_s` the age
    /// of the server log's last write (-1 if unknown; progress-extending
    /// implies a fresh log, so this is defensive), and `cap_s` the hard
    /// progress cap [`STARTUP_PROGRESS_MAX`].
    fn startup_in_progress(
        &self,
        started_at: Instant,
        last_waiting_log: &mut Option<Instant>,
    ) -> bool {
        let elapsed = started_at.elapsed();
        let grace = Duration::from_secs(self.config.service.startup_grace_seconds);
        let log_age = std::fs::metadata(&self.paths.server_log)
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok());
        if startup_progress_extending(
            elapsed,
            grace,
            log_age,
            STARTUP_PROGRESS_WINDOW,
            STARTUP_PROGRESS_MAX,
        ) {
            let now = Instant::now();
            if startup_waiting_due(*last_waiting_log, now) {
                *last_waiting_log = Some(now);
                tracing::debug!(
                    elapsed_s = elapsed.as_secs(),
                    grace_s = grace.as_secs(),
                    log_age_s = log_age.map_or(-1, |age| age.as_secs() as i64),
                    cap_s = STARTUP_PROGRESS_MAX.as_secs(),
                    "phoenix.supervisor.startup.waiting"
                );
            }
        }
        startup_still_progressing(
            elapsed,
            grace,
            log_age,
            STARTUP_PROGRESS_WINDOW,
            STARTUP_PROGRESS_MAX,
        )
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

    /// The watchdog and the supervisor derive the same cooldown from one
    /// persisted crash-loop marker (SL-04/05).
    fn crash_loop_cooldown(&self) -> Duration {
        crash_loop_cooldown(&self.config.service)
    }

    /// AUTO-03: the release TTL is derived from the configured backoff ceiling
    /// and the restart window; no extra config field is needed.
    fn kill_switch_ttl(&self) -> Duration {
        kill_switch_ttl(&self.config.service)
    }

    fn kill_switch_ttl_chrono(&self) -> chrono::Duration {
        chrono::Duration::from_std(self.kill_switch_ttl())
            .unwrap_or_else(|_| chrono::Duration::seconds(600))
    }

    fn kill_switch_healthy_streak_target(&self) -> u32 {
        self.config.service.health_check_failure_threshold.max(2)
    }

    fn stop_request_ttl(&self) -> Duration {
        crate::state::stop_request_ttl(self.config.service.shutdown_grace_seconds)
    }

    /// Engage the fleet kill switch and record when it may be released. An
    /// operator-pinned switch is recognized and left latched (AUTO-03).
    async fn engage_kill_switch(&mut self, summary: &str) {
        // A switch we already own must keep its original TTL: another crash
        // inside the cooldown is not an operator pinning the switch.
        let already_ours = self
            .journal
            .kill_switch
            .as_ref()
            .is_some_and(|engagement| !engagement.operator_pinned);
        let mut operator_pinned = false;
        if let Some(store) = self.store.get().await {
            match store.get_kill_switch().await {
                Ok(state) if state.active && already_ours => {
                    tracing::warn!(summary, "the crash-loop kill switch is already engaged");
                }
                // A switch a supervisor engaged is not an operator pin:
                // adopt it so the TTL and healthy-streak release can retire
                // it instead of latching it forever.
                Ok(state)
                    if state.active
                        && is_supervisor_kill_switch_reason(state.reason.as_deref()) =>
                {
                    tracing::warn!(
                        summary,
                        reason = state.reason.as_deref().unwrap_or("no reason recorded"),
                        "adopting the crash-loop kill switch engaged by another supervisor generation"
                    );
                }
                Ok(state) if state.active => operator_pinned = true,
                Ok(_) => {
                    let reason = format!("crash loop: {summary}");
                    if let Err(error) = store
                        .set_kill_switch(true, Some(reason.as_str()), "supervisor")
                        .await
                    {
                        tracing::warn!(%error, "the fleet kill switch could not be engaged");
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "the fleet kill switch could not be inspected");
                }
            }
        }
        if already_ours && !operator_pinned {
            // Keep the first engagement's deadline; only refresh the reason.
            if let Some(engagement) = self.journal.kill_switch.as_mut() {
                engagement.reason = format!("crash loop: {summary}");
            }
            self.autopilot_suppressed = true;
            self.save_journal();
            return;
        }
        let now = Utc::now();
        let ttl = self.kill_switch_ttl_chrono();
        self.journal.engage_kill_switch(
            now,
            format!("crash loop: {summary}"),
            ttl,
            operator_pinned,
        );
        self.autopilot_suppressed = true;
        self.save_journal();
    }

    /// AUTO-03: release our own kill switch after the TTL and N healthy
    /// heartbeats, with an audit event and a visible health-signal change.
    async fn maybe_release_kill_switch(&mut self, healthy_streak: u32) {
        let now = Utc::now();
        let Some(engagement) = self.journal.kill_switch.clone() else {
            return;
        };
        let target = self.kill_switch_healthy_streak_target();
        if !kill_switch_release_ready(&engagement, now, healthy_streak, target) {
            self.journal.record_kill_switch_health(now, healthy_streak);
            self.save_journal();
            return;
        }
        let Some(store) = self.store.get().await else {
            self.journal.clear_kill_switch(now);
            self.autopilot_suppressed = false;
            self.save_journal();
            return;
        };
        let reason = format!(
            "crash-loop cooldown elapsed; {healthy_streak} healthy heartbeats; autopilot resumed"
        );
        match store
            .set_kill_switch(false, Some(reason.as_str()), "supervisor")
            .await
        {
            Ok(_) => {
                self.journal.clear_kill_switch(now);
                self.autopilot_suppressed = false;
                self.save_journal();
                tracing::info!(%reason, "the fleet kill switch was released");
                self.audit(&format!("AUTOPILOT RESUMED: {reason}"));
            }
            Err(error) => {
                tracing::warn!(%error, "the fleet kill switch could not be released yet");
            }
        }
    }

    /// When no health endpoint is configured, a child that remains alive for
    /// the full kill-switch TTL is the only available recovery signal. This
    /// path is deliberately separate from HTTP probe handling so it can run
    /// when `probe` is `None`.
    async fn recover_without_health_probe(&mut self, started_at: Instant) {
        let now = Utc::now();
        if self
            .journal
            .clear_crash_loop_if_expired(now, self.crash_loop_cooldown().as_secs())
        {
            self.save_journal();
        }
        if started_at.elapsed() >= self.kill_switch_ttl() {
            self.maybe_release_kill_switch(self.kill_switch_healthy_streak_target())
                .await;
        }
    }

    /// Whether this generation still has recent failures: an unexpired
    /// persisted crash-loop marker or more exits in the restart window than
    /// the restart budget allows. Persisted exits from the previous
    /// generation count too, which errs on the safe side: a foreign switch is
    /// not adopted on top of an unresolved crash loop.
    fn has_recent_failures(&self, now: DateTime<Utc>) -> bool {
        let crash_loop_active = self.journal.crash_loop.as_ref().is_some_and(|crash_loop| {
            now < crash_loop.cooldown_deadline(self.crash_loop_cooldown().as_secs())
        });
        crash_loop_active
            || self
                .journal
                .exits_in_window(now, self.config.service.restart_window_seconds)
                > self.config.service.max_restarts
    }

    /// AUTO-03: reconcile the shared fleet kill switch with this journal.
    ///
    /// The datastore switch outlives a supervisor generation's journal. When
    /// it is still engaged but this journal has no engagement (a previous
    /// generation engaged it and its journal is gone), adopt it so the usual
    /// TTL plus healthy-streak release can retire it. Adoption starts a fresh
    /// TTL: a switch orphaned for weeks still gets a full stable observation
    /// period instead of being released immediately. While the server is
    /// still failing, the switch is left engaged and reported as foreign
    /// with its age; a switch that a supervisor cannot prove it engaged
    /// (any reason not written by `engage_kill_switch`) may be an operator
    /// pin and is never adopted.
    async fn reconcile_kill_switch(&mut self) {
        let Some(store) = self.store.get().await else {
            return;
        };
        let state = match store.get_kill_switch().await {
            Ok(state) => state,
            Err(error) => {
                tracing::warn!(%error, "the fleet kill switch could not be inspected");
                return;
            }
        };
        let now = Utc::now();
        let journal_owned = self.journal.kill_switch.is_some();
        let recent_failures = self.has_recent_failures(now);
        let age = kill_switch_age(state.changed_at.as_deref(), now);
        let age_seconds = age.map(|age| age.num_seconds());
        let supervisor_engaged = is_supervisor_kill_switch_reason(state.reason.as_deref());
        let decision = match kill_switch_decision(state.active, journal_owned, recent_failures) {
            // An operator pin must never be adopted for automatic release.
            KillSwitchDecision::Adopt if !supervisor_engaged => KillSwitchDecision::KeepForeign,
            decision => decision,
        };
        match decision {
            KillSwitchDecision::Adopt => {
                let foreign_reason = state.reason.as_deref().unwrap_or("no reason recorded");
                let reason = match age {
                    Some(age) => format!(
                        "adopted a foreign kill switch (engaged {}s ago): {foreign_reason}",
                        age.num_seconds()
                    ),
                    None => format!(
                        "adopted a foreign kill switch (engagement age unknown): {foreign_reason}"
                    ),
                };
                tracing::warn!(
                    age_seconds,
                    reason = foreign_reason,
                    "adopting a fleet kill switch engaged by another supervisor generation; it will be released after the TTL and a healthy streak"
                );
                let ttl = self.kill_switch_ttl_chrono();
                self.journal.engage_kill_switch(now, reason, ttl, false);
                self.autopilot_suppressed = true;
                self.save_journal();
            }
            KillSwitchDecision::KeepForeign if supervisor_engaged => {
                tracing::warn!(
                    age_seconds,
                    reason = state.reason.as_deref().unwrap_or("no reason recorded"),
                    "a fleet kill switch engaged by another supervisor generation is active while the server is still failing; it was left engaged"
                );
                self.autopilot_suppressed = true;
            }
            KillSwitchDecision::KeepForeign => {
                tracing::warn!(
                    age_seconds,
                    reason = state.reason.as_deref().unwrap_or("no reason recorded"),
                    "a fleet kill switch engaged outside the supervisor is active; it may be an operator pin and was not adopted"
                );
                self.autopilot_suppressed = true;
            }
            KillSwitchDecision::Release => {
                self.journal.clear_kill_switch(now);
                self.autopilot_suppressed = false;
                self.save_journal();
                tracing::info!(
                    "the fleet kill switch is no longer active in the datastore; the stale journal engagement was dropped"
                );
            }
            KillSwitchDecision::None => {
                // Keep the health mirror honest when the datastore switch
                // was changed by an operator or another generation.
                self.autopilot_suppressed = self.journal.kill_switch.is_some();
            }
        }
    }

    /// Write one operator-addressed message through the datastore.
    ///
    /// Best effort: a supervisor without a store (or with a dead store) logs
    /// instead — the message must never take the watchdog down with it.
    fn emit_operator_message(&self, kind: &str, summary: &str) {
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let summary = summary.to_string();
            let kind = kind.to_string();
            let store = self.store.clone();
            handle.spawn(async move {
                let Some(store) = store.get().await else {
                    return;
                };
                if let Err(error) = store
                    .send_agent_message(phoenix_storage_surrealdb::AgentMessageDraft {
                        swarm_id: None,
                        topic: Some("ops"),
                        from_bot: "supervisor",
                        to_bot: Some("operator"),
                        kind: Some(kind.as_str()),
                        content: &summary,
                        payload: None,
                        correlation_id: None,
                    })
                    .await
                {
                    tracing::warn!(%error, message_kind = %kind, "supervisor operator message could not be persisted");
                }
            });
        }
    }

    fn escalate(&self, summary: &str) {
        tracing::error!(summary, "supervisor escalation");
        self.emit_operator_message("escalation", summary);
    }

    fn audit(&self, summary: &str) {
        tracing::info!(summary, "supervisor audit event");
        self.emit_operator_message("audit", summary);
    }

    fn beat(&self) {
        if let Err(error) = crate::state::write_heartbeat(&self.paths) {
            tracing::warn!(%error, "the supervisor heartbeat could not be written");
        }
    }

    /// One recovery pass that a stop request can abandon.
    ///
    /// The pass may open the datastore, which can be slow on a migrating or
    /// remote store. Waiting for it unbounded inside the supervision loop
    /// would leave a just-spawned child unsupervised while `service stop` gives
    /// up after its grace period and force-kills the supervisor. Returns
    /// `false` when the pass was abandoned because a stop won.
    async fn run_recovery_pass_until_stopped(&mut self, shutdown: &CancellationToken) -> bool {
        let paths = self.paths.clone();
        let ttl = self.stop_request_ttl();
        tokio::select! {
            () = self.run_recovery_pass() => true,
            _ = shutdown.cancelled() => false,
            _ = wait_for_stop_request(&paths, ttl) => false,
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
                // SL-13/12: a low disk or an orphaned datastore sidecar is not
                // just a warning; prune (done in Recovery) and escalate so an
                // operator sees it instead of discovering it after a restart.
                if matches!(
                    outcome.action,
                    crate::recovery::RecoveryAction::CheckDiskSpace
                        | crate::recovery::RecoveryAction::ReapDatabaseOrphans
                ) {
                    self.escalate(&format!(
                        "RECOVERY: {} — {}",
                        outcome.action.as_str(),
                        outcome.detail
                    ));
                }
            }
        }
        // Re-evaluate the shared kill switch on every recovery cycle so a
        // foreign engagement is adopted once the server is stable again.
        self.reconcile_kill_switch().await;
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

    async fn recover_orphan_server(&self) -> Result<(), SupervisorError> {
        let (record, note) = PidRecord::load(&self.paths.pid_file);
        if let Some(note) = note {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, note).into());
        }
        let Some(record) = record else {
            return Ok(());
        };
        if record.pid == std::process::id() {
            return Ok(());
        }
        match crate::state::process_identity(record.pid) {
            crate::state::ProcessIdentity::Gone | crate::state::ProcessIdentity::Other => {}
            crate::state::ProcessIdentity::Phoenix | crate::state::ProcessIdentity::Unknown => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    format!(
                        "the recorded supervisor process {} is still alive; refusing to start another server",
                        record.pid
                    ),
                )
                .into());
            }
        }
        let Some(server_pid) = record.server_pid else {
            PidRecord::remove(&self.paths.pid_file)?;
            return Ok(());
        };
        match crate::state::process_identity(server_pid) {
            crate::state::ProcessIdentity::Gone => {
                PidRecord::remove(&self.paths.pid_file)?;
                return Ok(());
            }
            crate::state::ProcessIdentity::Phoenix => {}
            crate::state::ProcessIdentity::Other => {
                tracing::warn!(
                    pid = server_pid,
                    "the recorded server PID belongs to another process; it was left alone"
                );
                PidRecord::remove(&self.paths.pid_file)?;
                return Ok(());
            }
            crate::state::ProcessIdentity::Unknown => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!(
                        "the recorded server process {server_pid} could not be identified; it was left alone"
                    ),
                )
                .into());
            }
        }
        tracing::warn!(
            pid = server_pid,
            "a server from an earlier supervisor is still running and is being stopped"
        );
        let graceful_requested = match crate::process::terminate_pid(server_pid) {
            Ok(()) => true,
            Err(error) if !crate::state::process_is_alive(server_pid) => {
                tracing::debug!(%error, pid = server_pid, "the orphaned server exited during the graceful termination request");
                false
            }
            Err(error) => {
                tracing::warn!(%error, pid = server_pid, "the orphaned server rejected graceful termination; force-stopping it");
                false
            }
        };
        let graceful_timeout =
            Duration::from_secs(self.config.service.shutdown_grace_seconds.max(1));
        let exited = if graceful_requested {
            wait_for_pid_exit(server_pid, graceful_timeout).await
        } else {
            !crate::state::process_is_alive(server_pid)
        };
        if !exited {
            tracing::warn!(
                pid = server_pid,
                "the orphaned server is still running; force-stopping it"
            );
            crate::process::force_kill_pid(server_pid)?;
            if !wait_for_pid_exit(server_pid, ORPHAN_SERVER_FORCE_KILL_TIMEOUT).await {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    format!(
                        "the orphaned server process {server_pid} did not exit within {} seconds after force kill",
                        ORPHAN_SERVER_FORCE_KILL_TIMEOUT.as_secs()
                    ),
                )
                .into());
            }
        }
        PidRecord::remove(&self.paths.pid_file)?;
        Ok(())
    }
}

const ORPHAN_SERVER_FORCE_KILL_TIMEOUT: Duration = Duration::from_secs(10);
const ORPHAN_SERVER_EXIT_POLL_INTERVAL: Duration = Duration::from_millis(100);

async fn wait_for_pid_exit(pid: u32, timeout: Duration) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    while crate::state::process_is_alive(pid) {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            return false;
        }
        tokio::time::sleep(remaining.min(ORPHAN_SERVER_EXIT_POLL_INTERVAL)).await;
    }
    true
}

enum WatchEvent {
    Stop,
    Exited(Exit),
    Unhealthy(HealthReport),
}

fn crash_loop_cooldown(service: &phoenix_config::ServiceConfig) -> Duration {
    Duration::from_secs(service.restart_window_seconds.clamp(600, 3600))
}

fn kill_switch_ttl(service: &phoenix_config::ServiceConfig) -> Duration {
    crash_loop_cooldown(service).max(Duration::from_millis(service.backoff_max_ms))
}

/// The health probe's HTTP timeout. The server answers health routes only
/// after its own database check, which is bounded by the same
/// `health_check_timeout_seconds` budget; an equal client budget races that
/// server-side budget and reports a healthy-but-slow server as down. The
/// probe therefore gets the server budget plus a fixed 5s margin.
fn probe_timeout(health_check_timeout_seconds: u64) -> Duration {
    Duration::from_secs(health_check_timeout_seconds.max(1).saturating_add(5))
}

/// The delay before the next readiness probe: [`FAST_PROBE_INTERVAL`] (or the
/// configured interval when that is already shorter) until the current child
/// has reported healthy once, then the configured interval for steady state.
fn probe_delay(configured: Duration, ever_healthy: bool) -> Duration {
    if ever_healthy {
        configured
    } else {
        configured.min(FAST_PROBE_INTERVAL)
    }
}

/// Resolves when a stop request is published through the service state files.
///
/// Polling mirrors the supervision loop's own check (a tiny file read every
/// [`POLL_INTERVAL_MS`]); it exists so a long datastore open can be abandoned
/// the moment `service stop` asks for it.
async fn wait_for_stop_request(paths: &ServicePaths, max_age: Duration) {
    loop {
        if crate::state::stop_requested(paths, max_age) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(POLL_INTERVAL_MS)).await;
    }
}

/// Window-counted unhealthy streak: a failed probe adds one, a healthy
/// probe removes one (floor zero) instead of clearing the count outright.
/// Consecutive failures behave exactly as before, but failures inside a
/// window no longer fully reset on a single slow success, so a flapping
/// server still reaches the failure threshold. Restart policy values
/// (threshold, backoff) are unchanged.
fn unhealthy_streak_after_probe(streak: u32, healthy: bool) -> u32 {
    if healthy {
        streak.saturating_sub(1)
    } else {
        streak.saturating_add(1)
    }
}

/// A sustained healthy streak clears the accumulated restart backoff so a
/// later, unrelated crash does not inherit a ceiling reached weeks earlier.
fn backoff_attempt_after_healthy(attempt: u32, healthy_streak: u32, target: u32) -> u32 {
    if healthy_streak >= target.max(2) {
        0
    } else {
        attempt
    }
}

/// What to do about the shared fleet kill switch after inspecting the
/// datastore (AUTO-03 adoption).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KillSwitchDecision {
    /// The datastore switch is engaged while this journal has no record of
    /// it: adopt it so the normal TTL and healthy-streak release can retire
    /// it.
    Adopt,
    /// The datastore switch is engaged by something else while this
    /// generation is still failing: leave it latched and report it.
    KeepForeign,
    /// The journal still carries an engagement the datastore no longer has:
    /// drop the stale local record.
    Release,
    /// Nothing to do.
    None,
}

fn kill_switch_decision(
    db_active: bool,
    journal_owned: bool,
    recent_failures: bool,
) -> KillSwitchDecision {
    match (db_active, journal_owned) {
        // The datastore is authoritative for the fleet switch: a journal
        // engagement it no longer shows is stale.
        (false, true) => KillSwitchDecision::Release,
        // Never adopt a foreign switch while this generation is still
        // failing: the stable-period release must not fire during a crash.
        (true, false) if recent_failures => KillSwitchDecision::KeepForeign,
        (true, false) => KillSwitchDecision::Adopt,
        // An owned engagement is handled by `maybe_release_kill_switch`,
        // which applies the TTL and healthy-streak gates.
        (true, true) | (false, false) => KillSwitchDecision::None,
    }
}

/// Only a switch a supervisor engaged carries this reason prefix. Anything
/// else may be an operator pin, which is never auto-released.
fn is_supervisor_kill_switch_reason(reason: Option<&str>) -> bool {
    reason.is_some_and(|reason| reason.starts_with(SUPERVISOR_KILL_SWITCH_REASON_PREFIX))
}

/// The age of a foreign kill-switch engagement, when the datastore's
/// `changed_at` timestamp can be parsed.
fn kill_switch_age(changed_at: Option<&str>, now: DateTime<Utc>) -> Option<chrono::Duration> {
    let changed_at = changed_at?;
    let changed_at = DateTime::parse_from_rfc3339(changed_at)
        .ok()?
        .with_timezone(&Utc);
    Some((now - changed_at).max(chrono::Duration::zero()))
}

fn kill_switch_release_ready(
    engagement: &crate::journal::KillSwitchEngagement,
    now: DateTime<Utc>,
    healthy_streak: u32,
    target_streak: u32,
) -> bool {
    !engagement.operator_pinned
        && now >= engagement.release_after
        && healthy_streak >= target_streak
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn orphan_exit_wait_requires_observed_exit_and_is_bounded() {
        assert!(
            !wait_for_pid_exit(std::process::id(), Duration::from_millis(1)).await,
            "a live process must not be treated as a completed orphan cleanup"
        );
        assert!(wait_for_pid_exit(u32::MAX, Duration::ZERO).await);
    }

    #[test]
    fn orphan_recovery_child_fixture() {
        if std::env::var_os("PHOENIX_ORPHAN_RECOVERY_FIXTURE").is_some() {
            std::thread::sleep(Duration::from_secs(60));
        }
    }

    #[tokio::test]
    async fn orphan_recovery_waits_for_child_exit_before_removing_record(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let home = directory.path();
        let executable = std::env::current_exe()?;
        let mut child = tokio::process::Command::new(executable)
            .args([
                "--exact",
                "supervisor::tests::orphan_recovery_child_fixture",
                "--nocapture",
            ])
            .env("PHOENIX_ORPHAN_RECOVERY_FIXTURE", "1")
            .kill_on_drop(true)
            .spawn()?;
        let child_pid = child.id().ok_or("the orphan fixture has no process ID")?;
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while !crate::state::process_is_phoenix(child_pid) && std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(crate::state::process_is_phoenix(child_pid));
        let wait_task = tokio::spawn(async move { child.wait().await });

        let paths = ServicePaths::with_log_dir(home.to_path_buf(), home.join("logs"));
        paths.ensure_directories()?;
        let record = PidRecord {
            pid: u32::MAX,
            started_at: Utc::now(),
            version: "test".to_string(),
            server_pid: Some(child_pid),
        };
        record.save(&paths.pid_file)?;
        let mut config = supervisor_config(home, LazyStore::ready(None));
        config.service.shutdown_grace_seconds = 1;
        let supervisor = Supervisor::new(config)?;

        supervisor.recover_orphan_server().await?;

        assert!(!crate::state::process_is_alive(child_pid));
        assert!(PidRecord::load(&paths.pid_file).0.is_none());
        wait_task.await??;
        Ok(())
    }

    #[tokio::test]
    async fn orphan_recovery_reports_a_damaged_pid_record() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory = tempfile::tempdir()?;
        let home = directory.path();
        let paths = ServicePaths::with_log_dir(home.to_path_buf(), home.join("logs"));
        paths.ensure_directories()?;
        std::fs::write(&paths.pid_file, "damaged")?;
        let supervisor = Supervisor::new(supervisor_config(home, LazyStore::ready(None)))?;

        assert!(matches!(
            supervisor.recover_orphan_server().await,
            Err(SupervisorError::Io(error)) if error.kind() == std::io::ErrorKind::InvalidData
        ));
        assert!(paths.pid_file.is_file());
        Ok(())
    }

    fn engagement(pinned: bool) -> crate::journal::KillSwitchEngagement {
        let now = Utc::now();
        crate::journal::KillSwitchEngagement {
            engaged_at: now,
            reason: "crash loop".to_string(),
            release_after: now + chrono::Duration::seconds(600),
            operator_pinned: pinned,
            healthy_streak: 0,
        }
    }

    #[test]
    fn a_supervisor_kill_switch_waits_for_ttl_and_healthy_streak() {
        let switch = engagement(false);
        let during = switch.engaged_at + chrono::Duration::seconds(599);
        assert!(!kill_switch_release_ready(&switch, during, 10, 2));
        let after = switch.release_after;
        assert!(!kill_switch_release_ready(&switch, after, 1, 2));
        assert!(kill_switch_release_ready(&switch, after, 2, 2));
    }

    #[test]
    fn the_probe_timeout_exceeds_the_server_budget_by_five_seconds() {
        // Default server budget is 5s; the probe must not race it.
        assert_eq!(probe_timeout(5), Duration::from_secs(10));
        assert_eq!(probe_timeout(0), Duration::from_secs(6));
        assert_eq!(probe_timeout(600), Duration::from_secs(605));
    }

    #[test]
    fn probes_are_fast_until_the_first_healthy_report() {
        let configured = Duration::from_secs(15);
        assert_eq!(probe_delay(configured, false), Duration::from_secs(1));
        assert_eq!(probe_delay(configured, true), Duration::from_secs(15));
        assert_eq!(
            probe_delay(Duration::from_millis(500), false),
            Duration::from_millis(500)
        );
    }

    #[test]
    fn pending_readiness_is_exempt_only_until_the_startup_progress_cap() {
        assert!(startup_health_is_pending(
            HealthState::Starting,
            Duration::from_secs(STARTUP_PROGRESS_MAX.as_secs() - 1),
        ));
        assert!(!startup_health_is_pending(
            HealthState::Starting,
            STARTUP_PROGRESS_MAX,
        ));
        assert!(!startup_health_is_pending(
            HealthState::Degraded,
            Duration::ZERO,
        ));
    }

    #[test]
    fn a_single_success_does_not_clear_the_failure_streak() {
        // Consecutive failures accumulate exactly as before.
        let mut streak = 0;
        streak = unhealthy_streak_after_probe(streak, false);
        streak = unhealthy_streak_after_probe(streak, false);
        assert_eq!(streak, 2);
        // One slow success decays the window count by one, not to zero.
        streak = unhealthy_streak_after_probe(streak, true);
        assert_eq!(streak, 1);
        // Flapping failures inside the window still reach the threshold.
        streak = unhealthy_streak_after_probe(streak, false);
        streak = unhealthy_streak_after_probe(streak, false);
        assert_eq!(streak, 3);
        // Sustained health drains the count to the floor, never below.
        streak = unhealthy_streak_after_probe(streak, true);
        streak = unhealthy_streak_after_probe(streak, true);
        streak = unhealthy_streak_after_probe(streak, true);
        streak = unhealthy_streak_after_probe(streak, true);
        assert_eq!(streak, 0);
    }

    #[test]
    fn a_healthy_streak_restores_the_base_backoff() {
        assert_eq!(backoff_attempt_after_healthy(9, 1, 2), 9);
        assert_eq!(backoff_attempt_after_healthy(9, 2, 2), 0);
        // A misconfigured target of zero must not disable the reset entirely.
        assert_eq!(backoff_attempt_after_healthy(9, 2, 0), 0);
    }

    #[test]
    fn identical_consecutive_failures_escalate_after_the_restart_budget() {
        let service = phoenix_config::ServiceConfig {
            max_restarts: 3,
            ..Default::default()
        };
        let limit = consecutive_failure_limit(&service);
        assert_eq!(limit, 4);

        let mut streak = FailureStreak::default();
        let repeated = FailureSignature {
            exit_code: 1,
            signal: -1,
        };
        for expected in 1..limit {
            assert_eq!(streak.record(repeated), expected);
        }
        assert_eq!(
            streak.record(repeated),
            limit,
            "the restart budget is exhausted at the limit"
        );
        assert!(streak.record(repeated) > limit);

        // A different failure starts a new run...
        assert_eq!(
            streak.record(FailureSignature {
                exit_code: 2,
                signal: -1,
            }),
            1
        );
        // ...and a healthy probe or a clean exit clears it entirely.
        streak.reset();
        assert_eq!(streak, FailureStreak::default());
    }

    #[test]
    fn the_consecutive_failure_limit_comes_from_the_restart_budget() {
        let mut service = phoenix_config::ServiceConfig {
            max_restarts: 10,
            ..Default::default()
        };
        assert_eq!(consecutive_failure_limit(&service), 11);
        // A zero budget means the first failure is already one too many.
        service.max_restarts = 0;
        assert_eq!(consecutive_failure_limit(&service), 1);
    }

    #[test]
    fn an_unhealthy_child_has_its_own_failure_signature() {
        let clean_stop = Exit {
            code: Some(0),
            signal: None,
            ran: Duration::from_secs(1),
        };
        assert_ne!(
            FailureSignature::unhealthy(),
            FailureSignature::from_exit(&clean_stop),
            "a health failure must not be conflated with the stop's exit code"
        );
    }

    #[test]
    fn a_schema_incompatible_exit_is_terminal() {
        let exit = Exit {
            code: Some(crate::EXIT_SCHEMA_INCOMPATIBLE),
            signal: None,
            ran: Duration::from_secs(3),
        };
        assert!(is_terminal_exit(&exit));
        let ordinary = Exit {
            code: Some(1),
            signal: None,
            ran: Duration::from_secs(3),
        };
        assert!(!is_terminal_exit(&ordinary));
    }

    #[test]
    fn a_terminal_exit_is_reported_as_terminal() {
        let backoff = BackoffPolicy::new(1_000, 60_000, 2.0, 0.0);
        let decision = restart_decision(
            &Exit {
                code: Some(crate::EXIT_SCHEMA_INCOMPATIBLE),
                signal: None,
                ran: Duration::from_secs(1),
            },
            RestartPolicy::Always,
            1,
            &backoff,
        );
        assert!(!decision.restart);
        assert!(decision.terminal);
        assert_eq!(
            decision.exit_code,
            i64::from(crate::EXIT_SCHEMA_INCOMPATIBLE)
        );
        assert_eq!(decision.policy, RestartPolicy::Always);
        assert_eq!(decision.attempt, 1);
        assert_eq!(decision.backoff_ms, 0);
    }

    #[test]
    fn restart_decision_restarts_an_ordinary_crash_under_always() {
        let backoff = BackoffPolicy::new(1_000, 60_000, 2.0, 0.0);
        let decision = restart_decision(
            &Exit {
                code: Some(1),
                signal: None,
                ran: Duration::from_secs(3),
            },
            RestartPolicy::Always,
            3,
            &backoff,
        );
        assert!(decision.restart);
        assert!(!decision.terminal);
        assert_eq!(decision.exit_code, 1);
        assert_eq!(decision.policy.as_str(), "always");
        // Zero jitter: the reported backoff is the exact ceiling for attempt 3.
        assert_eq!(decision.backoff_ms, 4_000);
        assert_eq!(
            decision.backoff_ms,
            backoff.ceiling_for(3).as_millis() as u64
        );
    }

    #[test]
    fn restart_decision_never_restarts_under_never_policy() {
        let backoff = BackoffPolicy::new(1_000, 60_000, 2.0, 0.0);
        let decision = restart_decision(
            &Exit {
                code: Some(1),
                signal: None,
                ran: Duration::from_secs(3),
            },
            RestartPolicy::Never,
            2,
            &backoff,
        );
        assert!(!decision.restart);
        assert!(!decision.terminal);
        assert_eq!(decision.backoff_ms, 0);
    }

    #[test]
    fn restart_decision_on_failure_only_restarts_non_clean_exits() {
        let backoff = BackoffPolicy::new(1_000, 60_000, 2.0, 0.0);
        let clean = restart_decision(
            &Exit {
                code: Some(0),
                signal: None,
                ran: Duration::from_secs(3),
            },
            RestartPolicy::OnFailure,
            2,
            &backoff,
        );
        assert!(!clean.restart);
        assert!(!clean.terminal);
        assert_eq!(clean.backoff_ms, 0);

        let crashed = restart_decision(
            &Exit {
                code: Some(2),
                signal: None,
                ran: Duration::from_secs(3),
            },
            RestartPolicy::OnFailure,
            2,
            &backoff,
        );
        assert!(crashed.restart);
        assert!(!crashed.terminal);
        assert_eq!(crashed.backoff_ms, 2_000);
    }

    #[test]
    fn restart_decision_signal_exit_uses_minus_one_for_exit_code() {
        let backoff = BackoffPolicy::new(1_000, 60_000, 2.0, 0.0);
        let decision = restart_decision(
            &Exit {
                code: None,
                signal: Some(9),
                ran: Duration::from_secs(3),
            },
            RestartPolicy::OnFailure,
            1,
            &backoff,
        );
        assert!(decision.restart);
        assert!(!decision.terminal);
        // No exit code exists for a signal death; -1 is the documented
        // "absent" sentinel in the decision event.
        assert_eq!(decision.exit_code, -1);
    }

    #[test]
    fn startup_progress_extending_only_past_the_grace_with_a_moving_log() {
        let grace = Duration::from_secs(30);
        let window = Duration::from_secs(60);
        let max = Duration::from_secs(600);
        // Inside the grace the boot is starting, not progress-extending.
        assert!(!startup_progress_extending(
            Duration::from_secs(10),
            grace,
            Some(Duration::from_secs(1)),
            window,
            max
        ));
        // Past the grace while the log keeps moving: extending.
        assert!(startup_progress_extending(
            Duration::from_secs(120),
            grace,
            Some(Duration::from_secs(5)),
            window,
            max
        ));
        // Past the grace with a silent log: not extending.
        assert!(!startup_progress_extending(
            Duration::from_secs(120),
            grace,
            Some(Duration::from_secs(90)),
            window,
            max
        ));
        assert!(!startup_progress_extending(
            Duration::from_secs(120),
            grace,
            None,
            window,
            max
        ));
        // The hard cap ends extending even over a chatty log.
        assert!(!startup_progress_extending(
            Duration::from_secs(601),
            grace,
            Some(Duration::from_secs(1)),
            window,
            max
        ));
    }

    #[test]
    fn startup_waiting_is_throttled_to_once_per_thirty_seconds() {
        let base = Instant::now();
        assert!(startup_waiting_due(None, base));
        assert!(!startup_waiting_due(Some(base), base));
        assert!(!startup_waiting_due(
            Some(base),
            base + Duration::from_secs(29)
        ));
        assert!(startup_waiting_due(
            Some(base),
            base + Duration::from_secs(30)
        ));
        assert!(startup_waiting_due(
            Some(base),
            base + Duration::from_secs(60)
        ));
    }

    #[test]
    fn startup_extends_past_the_grace_only_while_the_log_keeps_moving() {
        let grace = Duration::from_secs(30);
        let window = Duration::from_secs(60);
        let max = Duration::from_secs(600);
        // Inside the configured grace: always starting.
        assert!(startup_still_progressing(
            Duration::from_secs(10),
            grace,
            None,
            window,
            max
        ));
        // Past the grace but the server is still writing its startup log.
        assert!(startup_still_progressing(
            Duration::from_secs(120),
            grace,
            Some(Duration::from_secs(5)),
            window,
            max
        ));
        // Past the grace with a silent log: hung, restart it.
        assert!(!startup_still_progressing(
            Duration::from_secs(120),
            grace,
            Some(Duration::from_secs(90)),
            window,
            max
        ));
        // The hard cap wins even over a chatty log.
        assert!(!startup_still_progressing(
            Duration::from_secs(601),
            grace,
            Some(Duration::from_secs(1)),
            window,
            max
        ));
    }

    #[test]
    fn an_operator_pinned_switch_is_never_auto_released() {
        let switch = engagement(true);
        let after = switch.release_after + chrono::Duration::seconds(60);
        assert!(!kill_switch_release_ready(&switch, after, 100, 2));
    }

    #[test]
    fn a_foreign_kill_switch_is_adopted_only_when_the_server_is_stable() {
        use KillSwitchDecision as K;
        // Active elsewhere, no local engagement, no recent failures: adopt.
        assert_eq!(kill_switch_decision(true, false, false), K::Adopt);
        // The same foreign switch while the server is still failing: keep it.
        assert_eq!(kill_switch_decision(true, false, true), K::KeepForeign);
        // An owned engagement is left to the TTL + healthy-streak release.
        assert_eq!(kill_switch_decision(true, true, false), K::None);
        assert_eq!(kill_switch_decision(true, true, true), K::None);
        // The datastore is authoritative: a journal-only engagement is stale.
        assert_eq!(kill_switch_decision(false, true, false), K::Release);
        assert_eq!(kill_switch_decision(false, true, true), K::Release);
        // Nothing engaged anywhere.
        assert_eq!(kill_switch_decision(false, false, false), K::None);
        assert_eq!(kill_switch_decision(false, false, true), K::None);
    }

    #[test]
    fn only_a_supervisor_engaged_foreign_kill_switch_may_be_adopted() {
        assert!(is_supervisor_kill_switch_reason(Some(
            "crash loop: the server failed 4 times in 300s"
        )));
        assert!(!is_supervisor_kill_switch_reason(Some("maintenance drill")));
        assert!(!is_supervisor_kill_switch_reason(None));
    }

    #[test]
    fn a_foreign_kill_switch_age_is_derived_from_its_changed_at() {
        let now = Utc::now();
        let changed_at = (now - chrono::Duration::seconds(90)).to_rfc3339();
        assert_eq!(
            kill_switch_age(Some(&changed_at), now),
            Some(chrono::Duration::seconds(90))
        );
        assert_eq!(kill_switch_age(None, now), None);
        assert_eq!(kill_switch_age(Some("not a timestamp"), now), None);
        // A clock-skewed future timestamp never reports a negative age.
        let future = (now + chrono::Duration::seconds(60)).to_rfc3339();
        assert_eq!(
            kill_switch_age(Some(&future), now),
            Some(chrono::Duration::zero())
        );
    }

    #[test]
    fn the_cooldowns_are_derived_from_config_not_hardcoded() {
        let mut service = phoenix_config::ServiceConfig {
            restart_window_seconds: 900,
            backoff_max_ms: 30_000,
            ..Default::default()
        };
        assert_eq!(crash_loop_cooldown(&service), Duration::from_secs(900));
        assert_eq!(kill_switch_ttl(&service), Duration::from_secs(900));
        service.backoff_max_ms = 1_200_000;
        assert_eq!(kill_switch_ttl(&service), Duration::from_secs(1200));
    }

    fn supervisor_config(home: &std::path::Path, store: LazyStore) -> SupervisorConfig {
        SupervisorConfig {
            service: phoenix_config::ServiceConfig::default(),
            program: PathBuf::from("phoenix"),
            args: Vec::new(),
            env: Vec::new(),
            current_dir: None,
            health_base_url: String::new(),
            api_token: None,
            database_path: home.join("db"),
            state_home: home.to_path_buf(),
            store,
        }
    }

    #[test]
    fn supervisor_propagates_invalid_health_endpoint_configuration(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let mut config = supervisor_config(dir.path(), LazyStore::ready(None));
        config.health_base_url = "not an endpoint".to_string();

        assert!(matches!(
            Supervisor::new(config),
            Err(SupervisorError::Probe(_))
        ));
        Ok(())
    }

    #[tokio::test]
    async fn a_live_child_without_a_health_url_releases_an_expired_switch(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let home = dir.path();
        let paths = ServicePaths::with_log_dir(home.to_path_buf(), home.join("logs"));
        paths.ensure_directories()?;

        let mut supervisor = Supervisor::new(supervisor_config(home, LazyStore::ready(None)))?;
        assert!(supervisor.probe.is_none());

        let now = Utc::now();
        let mut switch = engagement(false);
        switch.release_after = now - chrono::Duration::seconds(1);
        supervisor.journal.kill_switch = Some(switch);
        supervisor.autopilot_suppressed = true;

        let stable_since = Instant::now() - supervisor.kill_switch_ttl() - Duration::from_secs(1);
        supervisor.recover_without_health_probe(stable_since).await;

        assert!(supervisor.journal.kill_switch.is_none());
        assert!(!supervisor.autopilot_suppressed);
        Ok(())
    }

    #[tokio::test]
    async fn a_fresh_process_releases_an_inherited_switch_without_a_health_probe(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let home = dir.path();
        let paths = ServicePaths::with_log_dir(home.to_path_buf(), home.join("logs"));
        paths.ensure_directories()?;

        let now = Utc::now();
        // The crash loop is still inside its cooldown: releasing the switch
        // must not erase the marker the watchdog is honoring.
        let mut journal = crate::journal::SupervisorJournal {
            crash_loop: Some(CrashLoop {
                detected_at: now - chrono::Duration::seconds(120),
                restarts_in_window: 4,
                window_seconds: 300,
                summary: "four restarts".into(),
                cooldown_until: Some(now + chrono::Duration::seconds(3600)),
                recovered_at: None,
            }),
            ..Default::default()
        };
        journal.engage_kill_switch(
            now - chrono::Duration::seconds(3600),
            "crash loop",
            chrono::Duration::seconds(10),
            false,
        );
        journal.save(&paths.journal_file)?;

        // A fresh process loads the engaged switch from disk before it probes
        // (or spawns) anything; this process has no health endpoint at all.
        let mut supervisor = Supervisor::new(supervisor_config(home, LazyStore::ready(None)))?;
        assert!(
            supervisor.autopilot_suppressed,
            "an inherited engaged kill switch must be visible in health"
        );
        assert!(supervisor.journal.kill_switch.is_some());
        supervisor.probe = None;
        let target = supervisor.kill_switch_healthy_streak_target();
        supervisor.maybe_release_kill_switch(target).await;
        assert!(supervisor.journal.kill_switch.is_none());
        assert!(!supervisor.autopilot_suppressed);

        // Reopen like another fresh process: the release itself must be durable.
        let reloaded = Supervisor::new(supervisor_config(home, LazyStore::ready(None)))?;
        assert!(
            !reloaded.autopilot_suppressed,
            "a released switch must stay released across restart"
        );
        assert!(reloaded.journal.kill_switch.is_none());
        assert!(
            reloaded.journal.crash_loop.is_some(),
            "releasing the switch must not clear an active crash-loop cooldown"
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_store_that_cannot_open_still_releases_the_kill_switch_locally(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let home = dir.path();
        let paths = ServicePaths::with_log_dir(home.to_path_buf(), home.join("logs"));
        paths.ensure_directories()?;
        let opener: crate::datastore::StoreOpener =
            std::sync::Arc::new(|| -> crate::datastore::StoreOpenFuture {
                Box::pin(async { Err("the shared datastore is not reachable".to_string()) })
            });
        let mut supervisor = Supervisor::new(supervisor_config(home, LazyStore::lazy(opener)))?;
        let now = Utc::now();
        supervisor.journal.engage_kill_switch(
            now - chrono::Duration::seconds(3600),
            "crash loop",
            chrono::Duration::seconds(10),
            false,
        );
        supervisor.probe = None;
        supervisor
            .maybe_release_kill_switch(supervisor.kill_switch_healthy_streak_target())
            .await;
        assert!(
            supervisor.journal.kill_switch.is_none(),
            "the no-store fallback still retires the journal engagement"
        );
        assert!(!supervisor.autopilot_suppressed);
        Ok(())
    }

    fn pending_opener() -> crate::datastore::StoreOpener {
        std::sync::Arc::new(|| -> crate::datastore::StoreOpenFuture {
            Box::pin(std::future::pending())
        })
    }

    #[tokio::test]
    async fn a_cancelled_shutdown_abandons_a_slow_datastore_open(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let mut supervisor = Supervisor::new(supervisor_config(
            dir.path(),
            LazyStore::lazy(pending_opener()),
        ))?;
        let shutdown = CancellationToken::new();
        shutdown.cancel();
        let completed = supervisor.run_recovery_pass_until_stopped(&shutdown).await;
        assert!(!completed, "a stop must win over the datastore open");
        Ok(())
    }

    #[tokio::test]
    async fn a_stop_file_abandons_a_slow_datastore_open() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = tempfile::tempdir()?;
        let mut supervisor = Supervisor::new(supervisor_config(
            dir.path(),
            LazyStore::lazy(pending_opener()),
        ))?;
        crate::state::request_stop(supervisor.paths(), None)?;
        let shutdown = CancellationToken::new();
        let completed = tokio::time::timeout(
            Duration::from_secs(5),
            supervisor.run_recovery_pass_until_stopped(&shutdown),
        )
        .await?;
        assert!(!completed);
        Ok(())
    }

    #[tokio::test]
    async fn a_fresh_process_releases_the_store_switch_without_a_health_probe(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let home = dir.path();
        let paths = ServicePaths::with_log_dir(home.to_path_buf(), home.join("logs"));
        paths.ensure_directories()?;
        // There is no embedded engine: open one isolated database on the
        // external test service named by PHOENIX_TEST_SURREAL_ENDPOINT (run
        // this under powershell/tests/Run-IsolatedDbTests.ps1). The store is
        // created on the test's own runtime; `Store::new` would build the
        // connection on a temporary runtime that is gone by the first query.
        let owner = "supervisor-test";
        let repositories =
            phoenix_storage_surrealdb::SurrealRepositories::open_isolated(owner).await?;
        let store = std::sync::Arc::new(repositories.store_for_owner(owner));
        store
            .set_kill_switch(true, Some("crash loop"), "supervisor")
            .await?;

        let mut journal = crate::journal::SupervisorJournal::default();
        let now = Utc::now();
        journal.engage_kill_switch(
            now - chrono::Duration::seconds(3600),
            "crash loop",
            chrono::Duration::seconds(10),
            false,
        );
        journal.save(&paths.journal_file)?;

        let mut supervisor = Supervisor::new(supervisor_config(
            home,
            LazyStore::ready(Some(store.clone())),
        ))?;
        assert!(supervisor.autopilot_suppressed);
        supervisor.probe = None;
        supervisor
            .maybe_release_kill_switch(supervisor.kill_switch_healthy_streak_target())
            .await;
        assert!(
            !store.kill_switch_active().await?,
            "the datastore switch must be released along with the journal marker"
        );
        assert!(supervisor.journal.kill_switch.is_none());
        Ok(())
    }
}
