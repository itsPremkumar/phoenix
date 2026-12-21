use std::net::ToSocketAddrs;
use std::sync::Arc;
use std::time::Duration;

use crate::setup;
use crate::usage;
use axum::extract::State;
use axum::middleware::Next;
use axum::response::Response;
use futures_util::FutureExt;
use phoenix_config::{Config, DatabaseEngine};

/// QA-139: the `/api/health` and `/api/ready` handlers live in `phoenix-api`,
/// which cannot depend on this host crate. Shape their successful payloads
/// here with the live suppression flag from the goal engine so a fleet kill
/// switch can never look like a healthy, fully autonomous agent.
const HEALTH_ROUTES: [&str; 4] = ["/api/health", "/api/ready", "/health", "/health/ready"];

/// Upper bound on collecting a health payload before it is augmented. The
/// health handlers answer with a small, complete JSON body, so this only
/// guards the probe against a body stream that never finishes: the supervisor
/// must get an answer even when the payload cannot be read.
const HEALTH_BODY_TIMEOUT: Duration = Duration::from_secs(1);

fn is_health_route(path: &str) -> bool {
    HEALTH_ROUTES.contains(&path)
}

fn configured_plugin_enabled(config: &Config, plugin_id: &str) -> bool {
    config
        .plugins
        .get(plugin_id)
        .is_none_or(|activation| activation.enabled)
}

#[cfg(test)]
mod plugin_activation_tests {
    use super::{configured_plugin_enabled, Config};

    #[test]
    fn missing_plugin_activation_keeps_the_default_enabled() {
        assert!(configured_plugin_enabled(
            &Config::default(),
            "phoenix.test"
        ));
    }

    #[test]
    fn explicit_plugin_activation_is_respected() {
        let mut config = Config::default();
        config
            .plugins
            .entry("phoenix.test".into())
            .or_default()
            .enabled = false;
        assert!(!configured_plugin_enabled(&config, "phoenix.test"));

        config
            .plugins
            .entry("phoenix.test".into())
            .or_default()
            .enabled = true;
        assert!(configured_plugin_enabled(&config, "phoenix.test"));
    }
}

/// AUTO-15: translate the operator-facing `[orchestrator]` keys into the
/// policy-gated auto-review config. Task-level opt-in is still required.
fn configured_auto_review(config: &Config) -> phoenix_orchestrator::AutoReviewConfig {
    phoenix_orchestrator::AutoReviewConfig {
        enabled: config.orchestrator.auto_review_enabled,
        min_age_secs: config.orchestrator.auto_review_min_age_secs,
        max_attempts: config.orchestrator.auto_review_max_attempts,
    }
}

/// Resolve optional evolution model overrides against the same canonical
/// catalog as the main agent. A stale legacy pointer must not prevent the
/// entire server from starting; use the already validated configured default
/// and keep the fallback visible in diagnostics.
fn resolve_evolution_models(
    evolution: &mut phoenix_evolution::EvolutionConfig,
    configured_models: &[String],
    default_model: &str,
) -> Result<(), String> {
    let is_configured = |model: &str| configured_models.iter().any(|id| id == model);
    if !is_configured(default_model) {
        return Err(format!(
            "the configured default model `{default_model}` is missing from the model catalog"
        ));
    }

    for (role, model, inherits_eval) in [
        ("eval", &mut evolution.eval_model, false),
        ("optimizer", &mut evolution.optimizer_model, true),
        ("judge", &mut evolution.judge_model, true),
    ] {
        // The retired `default-chat` placeholder appeared in older profiles
        // as an eval model and was then inherited by optimizer/judge. Resolve
        // that legacy sentinel to the configured model before validating ids.
        if model.trim() == "default-chat" {
            tracing::warn!(
                role,
                requested_model = %model,
                fallback_model = default_model,
                "legacy evolution model placeholder resolved to the configured default"
            );
            *model = default_model.to_owned();
            continue;
        }
        if inherits_eval && model.trim().is_empty() {
            continue;
        }
        if is_configured(model) {
            continue;
        }

        tracing::warn!(
            role,
            requested_model = %model,
            fallback_model = default_model,
            "evolution model is empty or unavailable; using the configured default"
        );
        *model = default_model.to_owned();
    }

    evolution
        .validate_model_ids(configured_models)
        .map_err(|error| error.to_string())
}

/// Run `future` bounded by `timeout`; on elapsed, warn and return
/// `fallback` (fail-closed callers pass the safe value).
async fn run_bounded<T>(
    timeout: Duration,
    future: impl std::future::Future<Output = T>,
    fallback: T,
) -> T {
    match tokio::time::timeout(timeout, future).await {
        Ok(value) => value,
        Err(_) => {
            tracing::warn!(
                timeout_s = timeout.as_secs_f64(),
                "bounded operation timed out; using the fail-closed fallback"
            );
            fallback
        }
    }
}

/// Concurrent autonomous mention replies allowed at once. One room message
/// can mention several bots and each mention used to spawn an unbounded model
/// call; cap the fan-out so a busy room cannot exhaust provider connections.
const MAX_CONCURRENT_MENTION_REPLIES: usize = 4;

/// Result of [`run_admitted`]. The variants keep "never admitted" and "timed
/// out" distinguishable so a caller can log the real failure class instead of
/// collapsing both into `None`.
#[derive(Debug, PartialEq, Eq)]
enum AdmittedCall<T> {
    Ran(T),
    NotAdmitted,
    TimedOut,
}

/// Run `work` only after admission (at most the semaphore's permits at once)
/// and bound it by `timeout`.
async fn run_admitted<T>(
    admission: Arc<tokio::sync::Semaphore>,
    timeout: Duration,
    work: impl std::future::Future<Output = T>,
) -> AdmittedCall<T> {
    let Ok(_permit) = admission.acquire_owned().await else {
        return AdmittedCall::NotAdmitted;
    };
    match tokio::time::timeout(timeout, work).await {
        Ok(value) => AdmittedCall::Ran(value),
        Err(_) => AdmittedCall::TimedOut,
    }
}

/// Answer one mention under the canonical reply admission.
///
/// The admission is claimed before `answer` runs: a concurrent retry of the
/// same `(room, source message, bot)` is refused with `Ok(None)` instead of
/// running the model twice and only then discovering the duplicate. A failed
/// answer releases the claim so the turn can be retried.
async fn answer_mention_once<L, A, Fut>(
    ledger: &L,
    admission: &phoenix_messages::BotReplyAdmission,
    answer: A,
) -> phoenix_core::Result<Option<phoenix_messages::ChatMessage>>
where
    L: phoenix_messages::ReplyAdmissionLedger + ?Sized,
    A: FnOnce(String) -> Fut,
    Fut: std::future::Future<Output = phoenix_core::Result<phoenix_messages::ChatMessage>>,
{
    phoenix_messages::admit_reply_once(ledger, admission, answer).await
}

/// Why a mention reply fell back to a non-model answer. A closed set so the
/// WARN log and the room-visible fallback name the same failure instead of
/// claiming the mention is being processed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MentionFailure {
    NoModel,
    NotAdmitted,
    TimedOut,
    Provider,
    EmptyResponse,
}

impl MentionFailure {
    fn as_str(self) -> &'static str {
        match self {
            Self::NoModel => "no_model",
            Self::NotAdmitted => "not_admitted",
            Self::TimedOut => "timeout",
            Self::Provider => "provider_error",
            Self::EmptyResponse => "empty_response",
        }
    }

    fn room_reason(self) -> &'static str {
        match self {
            Self::NoModel => "no model is configured",
            Self::NotAdmitted => "the reply could not be admitted",
            Self::TimedOut => "the model call timed out",
            Self::Provider => "the model call failed",
            Self::EmptyResponse => "the model returned no text",
        }
    }
}

/// The provider an error names, when it carries one. Kept pure so the WARN
/// field contract is testable without a live router.
fn provider_of(error: &phoenix_core::PhoenixError) -> &str {
    match error {
        phoenix_core::PhoenixError::Provider { provider, .. }
        | phoenix_core::PhoenixError::RateLimited { provider, .. } => provider.as_str(),
        _ => "unresolved",
    }
}

/// Log a mention that produced no model answer. The message content is never
/// logged; the ids and the failure class are enough to correlate the event.
fn log_mention_failure(
    failure: MentionFailure,
    error: Option<&phoenix_core::PhoenixError>,
    model_id: &str,
    room: &str,
    bot: &str,
    message_id: &str,
) {
    let provider = error.map_or("unresolved", provider_of);
    let error_class = error.map_or("none", |error| error.class().as_str());
    let error_text = error.map_or_else(String::new, ToString::to_string);
    tracing::warn!(
        provider,
        model = model_id,
        room,
        bot,
        message = message_id,
        failure = failure.as_str(),
        error_class,
        error = %error_text,
        "mention reply produced no model answer; posting an honest fallback"
    );
}

/// The room-visible answer when the model call did not produce text. It must
/// never claim the mention is being processed: nothing is running once this
/// reply is posted.
fn mention_fallback_reply(sender: &str, persona: &str, failure: MentionFailure) -> String {
    format!(
        "@{sender} {persona} could not answer this mention: {}. Nothing is running in the background.",
        failure.room_reason()
    )
}

/// Restart reason for a terminated collaboration watcher, if any. Kept pure
/// so the watchdog decision is testable without a live store.
fn collab_restart_reason(is_terminated: bool, terminal_error: Option<&str>) -> Option<String> {
    is_terminated.then(|| terminal_error.unwrap_or_default().to_string())
}

async fn health_signal_layer(
    State(engine): State<Option<Arc<phoenix_orchestrator::goal_engine::GoalEngine>>>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    let health = is_health_route(request.uri().path());
    let response = next.run(request).await;
    if !health || !response.status().is_success() {
        return response;
    }
    let suppressed = match &engine {
        // `status()` awaits the store under a mutex with no internal
        // timeout; bound it so a wedged store cannot hang /api/ready.
        // Elapsed means fail closed: report suppressed rather than block.
        Some(engine) => {
            run_bounded(
                Duration::from_secs(1),
                async { engine.status().await.autopilot_suppressed },
                true,
            )
            .await
        }
        None => false,
    };
    augment_health_response(response, suppressed).await
}

async fn augment_health_response(response: Response, suppressed: bool) -> Response {
    augment_health_response_bounded(response, suppressed, HEALTH_BODY_TIMEOUT).await
}

/// [`augment_health_response`] with an explicit body-read bound so the
/// timeout path is testable without waiting the production second.
async fn augment_health_response_bounded(
    response: Response,
    suppressed: bool,
    timeout: Duration,
) -> Response {
    let (mut parts, body) = response.into_parts();
    let bytes = match tokio::time::timeout(timeout, axum::body::to_bytes(body, 64 * 1024)).await {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(_)) | Err(_) => {
            // The body is gone; a stale Content-Length would leave the probe
            // waiting for bytes that never arrive.
            parts.headers.remove(axum::http::header::CONTENT_LENGTH);
            parts.headers.remove(axum::http::header::TRANSFER_ENCODING);
            return Response::from_parts(parts, axum::body::Body::empty());
        }
    };
    let mut value: serde_json::Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(_) => return Response::from_parts(parts, axum::body::Body::from(bytes)),
    };
    if let serde_json::Value::Object(map) = &mut value {
        map.insert(
            "autopilot_suppressed".to_string(),
            serde_json::Value::Bool(suppressed),
        );
    }
    let body = match serde_json::to_vec(&value) {
        Ok(body) => body,
        Err(_) => return Response::from_parts(parts, axum::body::Body::from(bytes)),
    };
    parts.headers.insert(
        axum::http::header::CONTENT_LENGTH,
        axum::http::HeaderValue::from_str(&body.len().to_string())
            .unwrap_or_else(|_| axum::http::HeaderValue::from_static("0")),
    );
    Response::from_parts(parts, axum::body::Body::from(body))
}

/// Tracks one server startup. Every phase event it emits carries the same
/// `startup_id` (minted once per `run`), the phase name, `phase_ms`,
/// `total_ms`, and an `outcome` of `"ok"` or `"failed"`, so a single boot can
/// be followed from the first phase to a failure in the phase in progress.
struct StartupPhaseTracker {
    startup_id: String,
    started_at: std::time::Instant,
    phase_started_at: std::time::Instant,
    current_phase: &'static str,
}

/// Cancels the early API listener if a later startup phase returns an error.
/// The shutdown signal task is also released when startup exits unexpectedly.
struct StartupServerGuard {
    cancellation: tokio_util::sync::CancellationToken,
    shutdown_signal: tokio::task::JoinHandle<()>,
}

impl Drop for StartupServerGuard {
    fn drop(&mut self) {
        self.cancellation.cancel();
        self.shutdown_signal.abort();
    }
}

fn ensure_startup_active(
    cancellation: &tokio_util::sync::CancellationToken,
    server: &tokio::task::JoinHandle<std::io::Result<()>>,
) -> Result<bool, Box<dyn std::error::Error>> {
    if cancellation.is_cancelled() {
        return Ok(false);
    }
    if server.is_finished() {
        return Err("the early API listener stopped before initialization completed".into());
    }
    Ok(true)
}

/// Phase name installed once startup reaches the serving supervise loop; a
/// failure from that point is a serving failure, not a startup phase failure.
const STARTUP_SERVING_PHASE: &str = "serving";

impl StartupPhaseTracker {
    fn new(startup_id: String, first_phase: &'static str) -> Self {
        let started_at = std::time::Instant::now();
        Self {
            startup_id,
            started_at,
            phase_started_at: started_at,
            current_phase: first_phase,
        }
    }

    /// Log `completed` as finished, then start timing `next` as the phase in
    /// progress so a failure before `next` completes is attributed to `next`.
    fn complete_phase(&mut self, completed: &'static str, next: &'static str) {
        debug_assert_eq!(
            self.current_phase, completed,
            "startup phase completion out of order"
        );
        tracing::info!(
            startup_id = %self.startup_id,
            phase = completed,
            phase_ms = self.phase_started_at.elapsed().as_millis() as u64,
            total_ms = self.started_at.elapsed().as_millis() as u64,
            outcome = "ok",
            "Phoenix startup phase completed"
        );
        self.phase_started_at = std::time::Instant::now();
        self.current_phase = next;
    }

    /// Log the phase in progress as failed with its cause. No-op once the
    /// serving phase has been reached.
    fn fail_phase<E: std::fmt::Display + ?Sized>(&self, error: &E) {
        if self.current_phase == STARTUP_SERVING_PHASE {
            return;
        }
        tracing::error!(
            startup_id = %self.startup_id,
            phase = self.current_phase,
            phase_ms = self.phase_started_at.elapsed().as_millis() as u64,
            total_ms = self.started_at.elapsed().as_millis() as u64,
            outcome = "failed",
            error = %error,
            "Phoenix startup phase failed"
        );
    }
}

pub async fn run(config: Config) -> Result<(), Box<dyn std::error::Error>> {
    run_from_process_start(config, std::time::Instant::now()).await
}

pub async fn run_from_process_start(
    config: Config,
    process_started: std::time::Instant,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut startup = StartupPhaseTracker::new(
        phoenix_core::Correlation::new().request_id,
        "startup configuration validation",
    );
    let result = run_startup(config, &mut startup, process_started).await;
    if let Err(error) = &result {
        startup.fail_phase(&**error);
    }
    result
}

async fn run_startup(
    mut config: Config,
    startup: &mut StartupPhaseTracker,
    process_started: std::time::Instant,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut surreal_sidecar: Option<super::surreal_sidecar::SurrealSidecar> = None;
    // `startup_phase!(completed, next)` is defined after the cancellation
    // token and the server task exist: a macro_rules body is hygienic for
    // locals, so it can only name variables already in scope at its
    // definition.
    // Some networking clients (Phoenix Link relays, surreal over ws, HTTP
    // clients) use rustls from background tasks. Select the process crypto
    // provider once up front so the first TLS connection cannot panic when
    // both `ring` and `aws-lc-rs` are present in the dependency graph.
    phoenix_utils::rustls_provider::ensure_rustls_crypto_provider();

    let address = format!("{}:{}", config.server.bind, config.server.port);
    let resolved = address.to_socket_addrs()?.collect::<Vec<_>>();
    if resolved.is_empty() || resolved.iter().any(|socket| !socket.ip().is_loopback()) {
        return Err(format!(
            "Phoenix is not yet authenticated for network access; bind to loopback, not {address}"
        )
        .into());
    }
    if config
        .server
        .api_token
        .as_ref()
        .is_some_and(|token| token.is_empty())
    {
        return Err("server.api_token must not be empty; remove it to disable authentication or provide a non-empty secret".into());
    }
    if config.database.engine != DatabaseEngine::Surreal {
        return Err("Phoenix's runtime requires database.engine = \"surreal\"; the SQLite fallback has been removed".into());
    }
    startup.complete_phase("startup configuration validation", "API listener bound");
    let listener = tokio::net::TcpListener::bind(&address).await?;
    tracing::info!(
        startup_id = %startup.startup_id,
        process_to_listener_bound_ms = process_started.elapsed().as_millis() as u64,
        serve_to_listener_bound_ms = startup.started_at.elapsed().as_millis() as u64,
        "Phoenix early API listener bound"
    );
    let (early_router, api_router_publisher) = phoenix_api::server::StartupRouter::new();
    let cancellation = tokio_util::sync::CancellationToken::new();
    let shutdown_cancellation = cancellation.clone();
    let (shutdown_signal_tx, shutdown_signal_rx) = tokio::sync::oneshot::channel();
    let shutdown_signal_task = tokio::spawn(async move {
        phoenix_runtime::shutdown_signal().await;
        shutdown_cancellation.cancel();
        if shutdown_signal_tx.send(()).is_err() {
            tracing::debug!("the early API listener stopped before shutdown was signalled");
        }
    });
    let _startup_server_guard = StartupServerGuard {
        cancellation: cancellation.clone(),
        shutdown_signal: shutdown_signal_task,
    };
    let server = phoenix_api::server::serve(
        listener,
        early_router,
        cancellation.clone().cancelled_owned(),
    );
    let mut server_task = tokio::spawn(server);
    // `startup_phase!(completed, next)` logs `completed` with
    // `outcome = "ok"` through the tracker and records `next` as the phase
    // in progress, so a startup failure anywhere below (any `?` or early
    // `return Err`) is logged by `run` with `outcome = "failed"`.
    macro_rules! startup_phase {
        ($completed:literal, $next:literal) => {{
            startup.complete_phase($completed, $next);
            if !ensure_startup_active(&cancellation, &server_task)? {
                if let Some(sidecar) = surreal_sidecar.take() {
                    sidecar.shutdown().await;
                }
                return Ok(());
            }
        }};
    }
    startup_phase!("API listener bound", "SurrealDB sidecar startup");
    // The managed sidecar clears `database.surreal.path` once it starts; keep
    // the real data directory for the Vitals disk probe below.
    let surreal_data_path = config
        .database
        .surreal
        .path
        .as_deref()
        .filter(|path| !path.trim().is_empty())
        .map(std::path::PathBuf::from);
    surreal_sidecar = super::surreal_sidecar::start(&mut config, &cancellation).await?;
    startup_phase!(
        "SurrealDB sidecar startup",
        "model config service preparation"
    );
    let config = Arc::new(config);
    // Build the shared model-config handle before the plugin host is composed.
    // Its optional file watcher starts after the complete router is published.
    // `load_handle()` uses the one loader in
    // `phoenix-config`; a missing/invalid config only sets `LoadStatus` and
    // logs a warning, so legacy configuration keeps serving and startup is
    // never aborted. The watcher applies fixes to the last-good snapshot.
    let model_config_handle =
        tokio::task::spawn_blocking(setup::model_config_plugin::load_handle).await?;
    // S2/S3 seam (architecture doc §7/§9): register the handle as the runtime
    // provider-overlay source so provider construction reads the editable
    // `config/providers.toml` through the service instead of the include_dir!
    // embed. The embed stays the PHOENIX_MODEL_CONFIG_V2=off rollback path.
    // First registration wins (process-wide OnceLock); a `false` return means
    // another source is already installed — never a half-built swap.
    if !phoenix_model_providers::providers::declarative::set_runtime_overlay_source(
        model_config_handle.clone(),
    ) {
        tracing::debug!("runtime provider overlay source was already registered");
    }
    let model_config_cancel = tokio_util::sync::CancellationToken::new();
    startup_phase!(
        "model config service preparation",
        "SurrealDB repositories and runtime config boot"
    );
    let surreal =
        phoenix_storage_surrealdb::SurrealConfig::from_settings(&config.database.surreal)?;
    let database = surreal.database.clone();
    let config_base = tokio::task::spawn_blocking(|| {
        phoenix_config::Config::discover_path()
            .ok()
            .and_then(|path| path.parent().map(std::path::Path::to_path_buf))
            .unwrap_or_else(|| std::path::PathBuf::from("."))
    })
    .await?;
    let startup_id = startup.startup_id.clone();
    let runtime_config = Arc::clone(&config);
    let runtime_model_config = Arc::clone(&model_config_handle);
    let runtime_config_task = tokio::spawn(async move {
        let started = std::time::Instant::now();
        let result = super::runtime_config_boot::RuntimeConfigBoot::start_with_model_config(
            runtime_config,
            Some(runtime_model_config.as_ref()),
            &config_base,
        )
        .await;
        (result, started.elapsed().as_millis() as u64)
    });
    let repositories_future = async {
        let started = std::time::Instant::now();
        let result = phoenix_storage_surrealdb::SurrealRepositories::open(
            &surreal,
            phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
        )
        .await;
        (result, started.elapsed().as_millis() as u64)
    };
    let (repositories_result, runtime_config_task_result) =
        tokio::join!(repositories_future, runtime_config_task);
    let (repositories_result, repositories_elapsed_ms) = repositories_result;
    let (runtime_config_result, runtime_config_elapsed_ms) = runtime_config_task_result?;
    tracing::info!(
        startup_id = %startup_id,
        repositories_elapsed_ms,
        runtime_config_elapsed_ms,
        "independent repository and runtime config startup tasks completed"
    );
    let runtime_config_boot = runtime_config_result?;
    let repositories = match repositories_result {
        Ok(repositories) => repositories,
        Err(error) => {
            runtime_config_boot.shutdown().await;
            return Err(error.into());
        }
    };
    startup_phase!(
        "SurrealDB repositories and runtime config boot",
        "SurrealDB adapters wired"
    );
    let engine = repositories.engine.clone();
    let store = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    // `unification` is already an Arc, and wire_surreal_adapters takes an
    // Arc as well; wrapping it again produces Arc<Arc<Repo>> and fails to
    // compile. Clone the existing handle and hand that over.
    phoenix_api::routes::core::unification::wire_surreal_adapters(
        store.repositories().unification.clone(),
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
    )
    .await;
    startup_phase!("SurrealDB adapters wired", "bundled skills loaded");
    // Bundled skills are stored as ordinary skill_doc records in SurrealDB and
    // cached here at startup so the synchronous discovery call sites work.
    if let Ok(skill_docs) = store
        .repositories()
        .unification
        .list_skill_docs(
            phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
            Some("bundled"),
            200,
        )
        .await
    {
        let docs = skill_docs
            .into_iter()
            .map(|d| phoenix_skills::bundled::BundledSkillDoc {
                slug: d.slug,
                body_md: d.body_md,
            })
            .collect();
        let count = phoenix_skills::bundled::install_bundled_skills(docs);
        if count > 0 {
            tracing::info!(count, "loaded bundled skills from SurrealDB");
        }
    }
    startup_phase!(
        "bundled skills loaded",
        "startup recovery queries completed"
    );
    let repos = EngineRepos::Surreal(Arc::new(repositories));
    let memory_repository: Arc<dyn phoenix_storage_surrealdb::MemoryRepository> = repos.memory();
    let task_repository: Arc<dyn phoenix_storage_surrealdb::TaskRepository> = repos.tasks();
    let run_repository: Arc<dyn phoenix_storage_surrealdb::RunRepository> = repos.runs();
    let tool_ledger_repository: Arc<dyn phoenix_storage_surrealdb::ToolLedgerRepository> =
        repos.tool_ledger();
    let usage_repository: Arc<dyn phoenix_storage_surrealdb::UsageRepository> = repos.usage();
    let audit_repository: Arc<dyn phoenix_storage_surrealdb::AuditReadRepository> = repos.audit();
    // Memory expiry and task leases write disjoint record families. Run
    // recovery itself reconciles pending tool invocations, so keep that
    // operation before run recovery as it was in the sequential startup path.
    let memory_recovery = async {
        let started = std::time::Instant::now();
        let result = memory_repository.prune_expired_memories().await;
        (result, started.elapsed().as_millis() as u64)
    };
    let task_recovery = async {
        let started = std::time::Instant::now();
        let result = task_repository.recover_expired_task_leases().await;
        (result, started.elapsed().as_millis() as u64)
    };
    let tool_recovery = async {
        let started = std::time::Instant::now();
        let result = tool_ledger_repository
            .mark_pending_tool_invocations_indeterminate()
            .await;
        (result, started.elapsed().as_millis() as u64)
    };
    let (
        (expired_memories, memory_expiry_ms),
        (recovered_task_leases, task_lease_recovery_ms),
        (interrupted_tools, tool_recovery_ms),
    ) = tokio::join!(memory_recovery, task_recovery, tool_recovery);
    tracing::info!(
        startup_id = %startup.startup_id,
        memory_expiry_ms,
        memory_expiry_succeeded = expired_memories.is_ok(),
        task_lease_recovery_ms,
        task_lease_recovery_succeeded = recovered_task_leases.is_ok(),
        tool_recovery_ms,
        tool_recovery_succeeded = interrupted_tools.is_ok(),
        "independent startup recovery operations completed"
    );
    let expired_memories = expired_memories?;
    let recovered_task_leases = recovered_task_leases?;
    if expired_memories > 0 {
        tracing::info!(count = expired_memories, "removed expired local memories");
    }
    let interrupted_tools = interrupted_tools?;
    if interrupted_tools > 0 {
        tracing::warn!(
            count = interrupted_tools,
            "tool invocations interrupted by an earlier process stop are indeterminate"
        );
    }
    let run_recovery_started = std::time::Instant::now();
    let recovery = run_repository.recover_in_flight_runs().await;
    tracing::info!(
        startup_id = %startup.startup_id,
        run_recovery_ms = run_recovery_started.elapsed().as_millis() as u64,
        run_recovery_succeeded = recovery.is_ok(),
        "in-flight run recovery completed"
    );
    let recovery = recovery?;
    if recovery.total() > 0 {
        tracing::warn!(
            failed = recovery.failed,
            cancelled = recovery.cancelled,
            resumable = recovery.resumable,
            "reconciled runs interrupted by an earlier process stop"
        );
    }
    startup_phase!("startup recovery queries completed", "model router built");
    if recovered_task_leases > 0 {
        tracing::warn!(
            count = recovered_task_leases,
            "reclaimed expired task leases at startup"
        );
    }
    let usage_sink = Arc::new(usage::StoreUsageSink::with_repositories_and_runs(
        usage_repository.clone(),
        store.repositories().ownership.clone(),
        store.repositories().runs.clone(),
    ));
    let capture = phoenix_models::build_capture(&config);
    let models = match capture.as_ref() {
        Some((sink, redactor)) => phoenix_models::ModelRouter::build_with_capture(
            &config,
            Some(usage_sink),
            None,
            Some((sink.clone(), redactor.clone())),
        )?,
        None => phoenix_models::build_router(&config, Some(usage_sink), None)?,
    };
    startup_phase!("model router built", "graph engine initialized");
    let capture_sink = capture.as_ref().map(|(sink, _)| sink.clone());
    if config.graph.enabled
        && config
            .plugins
            .get(phoenix_graph_engine::GraphPlugin::ID)
            .is_some_and(|activation| !activation.enabled)
    {
        return Err(
            "graph.enabled is true but phoenix.knowledge.graph is explicitly disabled".into(),
        );
    }
    let graph_engine = if config.graph.enabled {
        let engine = build_graph_engine(&config, &repos, &models)
            .await
            .map_err(|error| {
                anyhow::anyhow!(
                    "graph.enabled is true but the graph engine could not be opened: {error}"
                )
            })?;
        Some(engine)
    } else {
        None
    };
    startup_phase!("graph engine initialized", "Superagent composed");
    let cognition_plugin_enabled = configured_plugin_enabled(
        &config,
        phoenix_memory::cognition_engine::CognitionPlugin::ID,
    );
    let mut host_plugins: Vec<Arc<dyn phoenix_plugins::PhoenixPlugin>> = Vec::new();
    host_plugins.push(Arc::new(phoenix_models::ModelCatalogPlugin::new(
        &config,
        Arc::new(models.clone()),
        phoenix_api::auth::build_policy(&config)?,
    )?));
    host_plugins.push(Arc::new(phoenix_models::UsagePlugin::new(
        phoenix_api::auth::build_policy(&config)?,
        usage_repository.clone(),
        run_repository.clone(),
    )));
    host_plugins.push(Arc::new(phoenix_decisions::DecisionsPlugin::new()));
    let watched_path = surreal_data_path
        .or_else(|| config.security.workspace_roots.first().cloned())
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    host_plugins.push(Arc::new(phoenix_vitals::VitalsPlugin::new(
        phoenix_api::auth::build_policy(&config)?,
        watched_path,
    )));
    host_plugins.push(Arc::new(phoenix_learning::LearningGraphPlugin::new(
        phoenix_api::auth::build_policy(&config)?,
        config.security.workspace_roots.first().cloned(),
    )));
    let audit_recorder = Arc::new(phoenix_storage_surrealdb::AuditRecorder::with_repository(
        audit_repository.clone(),
        "local",
    ));
    host_plugins.push(Arc::new(
        phoenix_storage_surrealdb::AuditRecorderPlugin::new(audit_recorder),
    ));
    if let Some(engine) = graph_engine.as_ref() {
        host_plugins.push(Arc::new(phoenix_graph_engine::GraphPlugin::new(
            engine.clone(),
        )));
    } else if config
        .plugins
        .contains_key(phoenix_graph_engine::GraphPlugin::ID)
    {
        host_plugins.push(Arc::new(phoenix_graph_engine::GraphPlugin::disabled()));
    }
    let messages_repo = Arc::new(phoenix_messages::SurrealMessagesStore::new(store.clone()));
    // The group bot-turn worker admits replies through the same canonical
    // exactly-once admission as the mention handler, so it keeps its own handle.
    let messages_repo_for_turns = messages_repo.clone();
    let msg_repo_for_events = messages_repo.clone();
    let broadcaster: Arc<dyn Fn(&str, &str, &str) + Send + Sync> =
        Arc::new(move |room, sender, content| {
            let repo = msg_repo_for_events.clone();
            let r = room.to_string();
            let s = sender.to_string();
            let c = content.to_string();
            tokio::spawn(async move {
                use phoenix_messages::MessagesPluginRepository;
                let id = format!("msg-{}", uuid::Uuid::new_v4());
                let msg = phoenix_messages::ChatMessage::new(&id, &s, &c, "system").in_room(&r);
                match repo.save_message(&msg).await {
                    Ok(()) => tracing::info!(
                        room = %r,
                        sender = %s,
                        message = %id,
                        "dispatched cross-plugin message notification"
                    ),
                    Err(error) => tracing::error!(
                        room = %r,
                        sender = %s,
                        message = %id,
                        %error,
                        "could not persist the cross-plugin message notification"
                    ),
                }
            });
        });
    let bot_repo = Arc::new(
        phoenix_bot::SurrealBotStore::new(repos.bots())
            .with_config(repos.bot_config())
            .with_messages(repos.agent_messages())
            .with_roster(repos.bot_roster()),
    );
    let bot_service = Arc::new(phoenix_bot::BotService::new(bot_repo));
    let bot_service_for_mentions = bot_service.clone();
    let models_for_mentions = models.clone();
    let mention_admission = Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_MENTION_REPLIES));
    let mention_timeout = Duration::from_secs(config.agent.request_timeout_seconds.max(1));
    // The mention reply is admitted through the same durable exactly-once
    // ledger as the plugin path; the store handle is already owner-scoped.
    let mention_ledger = store.clone();
    let mention_groups = repos.group_graph();
    let mention_handler: phoenix_messages::MentionHandler = Arc::new(
        move |dispatch: phoenix_messages::MentionDispatch| {
            let bots = bot_service_for_mentions.clone();
            let router = models_for_mentions.clone();
            let admission = mention_admission.clone();
            let ledger = mention_ledger.clone();
            let groups = mention_groups.clone();
            tokio::spawn(async move {
                let room = dispatch.room;
                let sender = dispatch.sender;
                let bot = dispatch.bot;
                let content = dispatch.content;
                let source_id = dispatch.message_id;
                let repository = dispatch.repository;
                // The admission triple names the stored room id, exactly as
                // `SurrealMessagesStore::admit_room_bot_reply` resolves it.
                let group_id = match groups
                    .get_group_by_name_for_owner(
                        &room,
                        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
                    )
                    .await
                {
                    Ok(Some(group)) => group.id,
                    Ok(None) => room.clone(),
                    Err(error) => {
                        tracing::warn!(
                            %error,
                            room = %room,
                            bot = %bot,
                            "could not resolve the room for the mention admission"
                        );
                        return;
                    }
                };
                let reply_admission = phoenix_messages::BotReplyAdmission::new(
                    group_id,
                    source_id.clone(),
                    bot.clone(),
                );
                let room_for_answer = room.clone();
                let bot_for_answer = bot.clone();
                let sender_for_answer = sender.clone();
                let content_for_answer = content.clone();
                let source_for_answer = source_id.clone();
                let outcome = answer_mention_once(&ledger, &reply_admission, move |reply_id| {
                    let bots = bots.clone();
                    let router = router.clone();
                    let admission = admission.clone();
                    let repository = repository.clone();
                    async move {
                        let bot_profile = match bots.get_bot(&bot_for_answer).await {
                            Ok(profile) => profile,
                            Err(error) => {
                                tracing::warn!(
                                    %error,
                                    bot = %bot_for_answer,
                                    "could not read the bot profile for the mention"
                                );
                                None
                            }
                        };
                        let persona = bot_profile
                            .as_ref()
                            .map(|p| format!("{} ({})", p.name, p.role))
                            .unwrap_or_else(|| bot_for_answer.clone());
                        let model_id = router.default_model().unwrap_or_default().to_string();
                        let mut reply_text = String::new();
                        let mut failure = None;
                        if model_id.is_empty() {
                            failure = Some(MentionFailure::NoModel);
                            log_mention_failure(
                                MentionFailure::NoModel,
                                None,
                                &model_id,
                                &room_for_answer,
                                &bot_for_answer,
                                &source_for_answer,
                            );
                        } else {
                            let prompt = format!(
                                "You are specialist bot {persona} in room #{room_for_answer}. {sender_for_answer} mentioned you with:\n\"{content_for_answer}\"\n\nWrite a concise, helpful response (under 100 words)."
                            );
                            let req = phoenix_models::ChatRequest::new(
                                model_id.clone(),
                                vec![phoenix_core::Message::user(prompt)],
                            )
                            .with_max_tokens(512);
                            match run_admitted(
                                admission,
                                mention_timeout,
                                router.complete_auxiliary(&req, Some(model_id.as_str())),
                            )
                            .await
                            {
                                AdmittedCall::Ran(Ok(resp)) => {
                                    reply_text = resp.content.trim().to_string();
                                    if reply_text.is_empty() {
                                        failure = Some(MentionFailure::EmptyResponse);
                                        log_mention_failure(
                                            MentionFailure::EmptyResponse,
                                            None,
                                            &model_id,
                                            &room_for_answer,
                                            &bot_for_answer,
                                            &source_for_answer,
                                        );
                                    }
                                }
                                AdmittedCall::Ran(Err(error)) => {
                                    log_mention_failure(
                                        MentionFailure::Provider,
                                        Some(&error),
                                        &model_id,
                                        &room_for_answer,
                                        &bot_for_answer,
                                        &source_for_answer,
                                    );
                                    failure = Some(MentionFailure::Provider);
                                }
                                AdmittedCall::TimedOut => {
                                    log_mention_failure(
                                        MentionFailure::TimedOut,
                                        None,
                                        &model_id,
                                        &room_for_answer,
                                        &bot_for_answer,
                                        &source_for_answer,
                                    );
                                    failure = Some(MentionFailure::TimedOut);
                                }
                                AdmittedCall::NotAdmitted => {
                                    log_mention_failure(
                                        MentionFailure::NotAdmitted,
                                        None,
                                        &model_id,
                                        &room_for_answer,
                                        &bot_for_answer,
                                        &source_for_answer,
                                    );
                                    failure = Some(MentionFailure::NotAdmitted);
                                }
                            }
                        }
                        if let Some(failure) = failure {
                            reply_text =
                                mention_fallback_reply(&sender_for_answer, &persona, failure);
                        }
                        let reply = phoenix_messages::ChatMessage::new(
                            reply_id,
                            &bot_for_answer,
                            &reply_text,
                            "bot_reply",
                        )
                        .in_room(&room_for_answer);
                        use phoenix_messages::MessagesPluginRepository;
                        repository.save_message(&reply).await?;
                        Ok(reply)
                    }
                })
                .await;
                match outcome {
                    Ok(Some(reply)) => tracing::info!(
                        room = %room,
                        sender = %sender,
                        bot = %bot,
                        reply = %reply.id,
                        "bot mentioned in messages room; posted autonomous bot reply"
                    ),
                    // The admission is claimed before the model call: a
                    // concurrent retry is refused here instead of spending.
                    Ok(None) => tracing::info!(
                        room = %room,
                        bot = %bot,
                        source = %source_id,
                        "mention reply refused: this mention was already admitted"
                    ),
                    Err(error) => tracing::warn!(
                        %error,
                        room = %room,
                        bot = %bot,
                        "failed to persist the autonomous bot reply"
                    ),
                }
            });
        },
    );
    let messages_service = Arc::new(
        phoenix_messages::MessagesService::new(messages_repo).with_mention_handler(mention_handler),
    );
    let kanban_repo = Arc::new(phoenix_kanban::SurrealKanbanStore::new(store.clone()));
    // Resolve a card's company from its project so the UI and the API agree on
    // the same rule: a project under a company forces that company, a
    // standalone project clears it. Without this, direct API clients could
    // store a project/company pair that contradicts the project record.
    let kanban_project_company_resolver: phoenix_kanban::ProjectCompanyResolver = {
        let projects = store.repositories().projects.clone();
        Arc::new(move |project_id: &str| {
            let projects = projects.clone();
            let project_id = project_id.to_string();
            Box::pin(async move {
                match projects.get_project(&project_id).await {
                    Ok(Some(row)) => Some(row.company_id),
                    Ok(None) => None,
                    Err(error) => {
                        tracing::warn!(%error, project_id = %project_id, "could not resolve project company for Kanban card");
                        None
                    }
                }
            })
        })
    };
    let kanban_service = Arc::new(
        phoenix_kanban::KanbanService::new(kanban_repo)
            .with_broadcaster(broadcaster.clone())
            .with_project_company_resolver(kanban_project_company_resolver),
    );
    let projects_repo = Arc::new(phoenix_projects::SurrealProjectStore::new(store.clone()));
    let projects_service = Arc::new(
        phoenix_projects::ProjectService::new(projects_repo).with_broadcaster(broadcaster.clone()),
    );
    let company_repo = Arc::new(phoenix_company::SurrealCompanyStore::new(store.clone()));
    let company_service = Arc::new(phoenix_company::CompanyService::new(company_repo));
    let proactive_plugin_enabled =
        configured_plugin_enabled(&config, phoenix_proactive::ProactivePlugin::ID);
    let proactive_owner = phoenix_storage_surrealdb::configured_owner();
    let (proactive_plugin, proactive_repository) = if proactive_plugin_enabled {
        let kanban_dispatcher: Arc<dyn phoenix_proactive::CardDispatcher> =
            Arc::new(phoenix_bot::ticket_worker::KanbanCardDispatcher::new(
                kanban_service.clone(),
                "default",
                "phoenix.proactive",
            ));
        let models_for_proactive = models.clone();
        let proactive_model_call: phoenix_proactive::ModelCall = Arc::new(move |prompt: String| {
            let router = models_for_proactive.clone();
            Box::pin(async move {
                let model_id = router.default_model().unwrap_or_default().to_string();
                let req = phoenix_models::ChatRequest::new(
                    model_id.clone(),
                    vec![phoenix_core::Message::user(prompt)],
                )
                .with_max_tokens(1024);
                router
                    .complete_auxiliary(&req, (!model_id.is_empty()).then_some(model_id.as_str()))
                    .await
                    .map(|resp| resp.content)
                    .map_err(|err| err.to_string())
            })
        });
        // Durable persistence for learned trust/sensitivity survives restarts.
        let proactive_state_unification = store.repositories().unification.clone();
        let proactive_state_store: phoenix_proactive::StateStore =
            Arc::new(move |key: &str, value: serde_json::Value| {
                let repo = proactive_state_unification.clone();
                let key = key.to_string();
                Box::pin(async move {
                    repo.upsert_operator_pref(phoenix_config::local_owner_scope(), &key, value)
                        .await
                        .map(|_| ())
                        .map_err(|error| anyhow::anyhow!(error.to_string()))
                })
            });
        let proactive_state_unification_load = store.repositories().unification.clone();
        let proactive_state_loader: phoenix_proactive::StateLoader = Arc::new(move |key: &str| {
            let repo = proactive_state_unification_load.clone();
            let key = key.to_string();
            Box::pin(async move {
                let record = repo
                    .get_operator_pref(phoenix_config::local_owner_scope(), &key)
                    .await
                    .map_err(|error| anyhow::anyhow!(error.to_string()))?;
                Ok(record.map(|record| record.payload))
            })
        });
        let mut proactive_builder = phoenix_proactive::ProactivePlugin::new()
            .with_dispatcher(kanban_dispatcher)
            .with_model_call(proactive_model_call)
            .with_state_persistence(proactive_state_store, proactive_state_loader)
            .with_owner_scope(proactive_owner.clone(), config.memory.scope_name());
        let repository = repos.proactive_candidate_repository();
        if let Some(repository) = repository.clone() {
            proactive_builder = proactive_builder.with_candidate_repository(repository);
        }
        let plugin = Arc::new(proactive_builder);
        host_plugins.push(plugin.clone());
        (plugin, repository)
    } else {
        let plugin = Arc::new(phoenix_proactive::ProactivePlugin::new());
        host_plugins.push(plugin.clone());
        (plugin, None)
    };
    let governance_plugin = Arc::new(phoenix_governance::GovernancePlugin::new(match &repos {
        EngineRepos::Surreal(repositories) => repositories.estops.clone(),
    }));
    let workforce_plugin = Arc::new(
        phoenix_workforce::WorkforcePlugin::new()
            .with_routing_repository(repos.routing())
            .with_policy(phoenix_api::auth::build_policy(&config)?),
    );
    let bot_plugin = Arc::new(phoenix_bot::PhoenixBotPlugin::new(bot_service.clone()));
    let kanban_plugin =
        Arc::new(phoenix_kanban::KanbanPlugin::new().with_service(kanban_service.clone()));
    let projects_plugin = Arc::new(
        phoenix_projects::ProjectsPlugin::new()
            .with_service(projects_service.clone())
            .with_file_roots(config.security.workspace_roots.clone())
            .with_file_read_only(config.security.read_only),
    );
    let messages_plugin =
        Arc::new(phoenix_messages::MessagesPlugin::new().with_service(messages_service.clone()));
    let company_plugin =
        Arc::new(phoenix_company::CompanyPlugin::new().with_service(company_service.clone()));
    let superagent_cfg =
        super::superagent_runtime::configured_superagent(&config).map_err(std::io::Error::other)?;
    let superagent_composition = {
        let EngineRepos::Surreal(repositories) = &repos;
        super::superagent_runtime::compose_superagent(
            &config,
            superagent_cfg.clone(),
            repositories,
            &models,
            &projects_service,
        )
        .await
        .map_err(std::io::Error::other)?
    };
    startup_phase!("Superagent composed", "plugin declarations built");
    let superagent_plugin = superagent_composition.plugin.clone();

    host_plugins.push(Arc::new(
        phoenix_storage_surrealdb::continuity::ContinuityPlugin::new(),
    ));
    host_plugins.push(Arc::new(
        phoenix_utils::concurrency::ConcurrencyPlugin::new(),
    ));
    host_plugins.push(superagent_plugin.clone());
    {
        let EngineRepos::Surreal(repositories) = &repos;
        host_plugins.push(Arc::new(
            phoenix_storage_surrealdb::persistence::PersistencePlugin::with_engine(
                repositories.engine.clone(),
                phoenix_storage_surrealdb::configured_owner(),
            ),
        ));
    }
    host_plugins.push(Arc::new(
        phoenix_security::plugin::SecurityPlugin::with_egress(config.egress_policy()),
    ));
    host_plugins.push(governance_plugin.clone());
    host_plugins.push(workforce_plugin.clone());
    host_plugins.push(bot_plugin);
    host_plugins.push(kanban_plugin);
    host_plugins.push(projects_plugin);
    host_plugins.push(messages_plugin);
    host_plugins.push(Arc::new(
        phoenix_groupchat::GroupChatPlugin::new().with_repository(repos.group_graph()),
    ));
    host_plugins.push(Arc::new(
        phoenix_fleet::FleetPlugin::new()
            .with_batch_repository(store.repositories().batches.clone())
            .with_policy(phoenix_api::auth::build_policy(&config)?),
    ));
    host_plugins.push(company_plugin);
    host_plugins.push(Arc::new(
        phoenix_graph_engine::codeintel::CodeIntelPlugin::new(),
    ));
    host_plugins.push(Arc::new(phoenix_channels::ChannelsPlugin::new()));
    host_plugins.push(Arc::new(phoenix_a2a::CollaborationPlugin::new()));
    host_plugins.push(Arc::new(phoenix_browser::BrowserPlugin::new()));
    // Local-first, free speech: only when enabled AND every model file resolves.
    // A failure is reported and the plugin keeps the configured HTTP endpoints,
    // so a fresh install still boots and the capability report stays honest.
    let local_speech = if config.tools.speech_local {
        match config.tools.speech_models_dir.as_deref() {
            Some(dir) => {
                let models = phoenix_voice::sherpa_models::resolve_speech_models(
                    std::path::Path::new(dir),
                    true,
                    true,
                );
                let built = models.and_then(|models| {
                    phoenix_voice::LocalSpeech::sherpa(
                        &models,
                        config.tools.speech_threads,
                        None,
                        None,
                    )
                });
                match built {
                    Ok(speech) => Some(speech),
                    Err(error) => {
                        tracing::warn!(%error, "local speech is enabled but unavailable; voice keeps the configured endpoints");
                        None
                    }
                }
            }
            None => {
                tracing::warn!("tools.speech_local is true but tools.speech_models_dir is not set");
                None
            }
        }
    } else {
        None
    };
    host_plugins.push(Arc::new(phoenix_voice::VoicePlugin::with_speech(
        local_speech,
    )));
    // Keep the lightweight plugin declaration for host status and lifecycle,
    // but avoid resolving models and constructing its DB service when disabled.
    if configured_plugin_enabled(&config, phoenix_evolution::EvolutionPlugin::ID) {
        // AUTO-16: bind a real service to the plugin-namespaced evolution router.
        // Without it the plugin intentionally answers generations/summary with 501
        // rather than inventing zero counts.
        let mut evolution_config = phoenix_evolution::EvolutionConfig::from(&config.evolution);
        let configured_model_ids = config
            .models
            .iter()
            .map(|model| model.id.clone())
            .collect::<Vec<_>>();
        let default_model_id = config
            .default_model_id()
            .ok_or("no configured default model is available for the evolution plugin")?;
        resolve_evolution_models(
            &mut evolution_config,
            &configured_model_ids,
            default_model_id,
        )?;
        tracing::info!(
            default_model = ?config.default_model_id(),
            eval_model = %evolution_config.eval_model,
            judge_model = %evolution_config.judge_model,
            optimizer_model = %evolution_config.optimizer_model,
            "resolved model policy for the evolution plugin"
        );
        evolution_config
            .validate()
            .map_err(|error| format!("evolution configuration is invalid: {error}"))?;
        let evolution_service = Arc::new(phoenix_evolution::EvolutionService::new(
            phoenix_evolution::CandidateRegistry::new(store.repositories().evolution.clone()),
            evolution_config,
            Some(models.clone()),
        ));
        host_plugins.push(Arc::new(
            phoenix_evolution::EvolutionPlugin::new().with_service(evolution_service),
        ));
    } else {
        host_plugins.push(Arc::new(phoenix_evolution::EvolutionPlugin::new()));
    }
    let bot_directory = Arc::new(phoenix_bot::BotDirectory::new(repos.bots()));
    host_plugins.push(Arc::new(phoenix_bot::BotDirectoryPlugin::new(
        bot_directory,
    )));
    let expert_panel = Arc::new(phoenix_agent::experts::ExpertPanelService::new(
        repos.experts(),
    ));
    host_plugins.push(Arc::new(phoenix_agent::ExpertPanelPlugin::new(
        expert_panel,
        phoenix_agent::experts::default_panel(),
    )));
    let memory_service = Arc::new(
        phoenix_memory::MemoryService::with_repository(memory_repository.clone())
            .with_configured_policy(&config.memory)
            .with_embedder(phoenix_memory::embedder_for(&config)),
    );
    host_plugins.extend(phoenix_memory::MemoryPlugin::builtin_plugins(
        (*memory_service).clone(),
    )?);
    {
        let EngineRepos::Surreal(repositories) = &repos;
        let swarm_store = Arc::new(
            phoenix_swarm::storage::surrealdb::SurrealSwarmStore::from_shared_database(
                repositories.engine.db().clone(),
            ),
        );
        host_plugins.push(Arc::new(phoenix_swarm::SwarmPlugin::new(swarm_store)));
        let swarms_store = Arc::new(
            phoenix_swarm::swarms::store::surrealdb::SurrealSwarmsStore::from_shared_database(
                repositories.engine.db().clone(),
            ),
        );
        let swarms_context = phoenix_swarm::swarms::SwarmContext::new(Arc::new(
            phoenix_swarm::swarms::llm::ModelRouterLlm::new(models.clone()),
        ))
        .with_store(swarms_store)
        .with_model(models.default_model().unwrap_or_default());
        host_plugins.push(Arc::new(phoenix_swarm::SwarmsApiPlugin::new(
            swarms_context,
        )));
        let subagent_store = Arc::new(
            phoenix_subagents::surreal_store::SurrealSubagentStore::from_primary_database(
                repositories.engine.db().clone(),
            ),
        );
        host_plugins.push(Arc::new(
            phoenix_subagents::SurrealSubagentStorePlugin::new(subagent_store),
        ));
        let letta_plugin_enabled =
            configured_plugin_enabled(&config, phoenix_memory::letta::LettaPlugin::ID);
        if config.letta.enabled && letta_plugin_enabled {
            if let Some(service) = phoenix_memory::letta::service_from_shared_db(
                &config,
                repositories.engine.db().clone(),
            )
            .await?
            {
                host_plugins.push(Arc::new(phoenix_memory::letta::LettaPlugin::new(service)));
            }
        }
        if config.memory.cognition.enabled && cognition_plugin_enabled {
            let cognition = phoenix_memory::cognition_engine::CognitionService::new(
                repositories.engine.clone(),
                config.memory.cognition.clone(),
                phoenix_memory::cognition_engine::OwnerScope {
                    owner_id: phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE.into(),
                    scope: config.memory.scope_name(),
                },
                "default",
            )
            .with_memory_type_access_policies(
                config.memory.type_capture_enabled.clone(),
                config.memory.type_retrieval_enabled.clone(),
            )?
            .with_embedder(Some(phoenix_memory::embedder_for(&config)));
            host_plugins.extend(
                phoenix_memory::cognition_engine::CognitionPlugin::builtin_plugins(cognition)?,
            );
        }
    }
    let durable_plugin = if config
        .plugins
        .get("phoenix.durable")
        .map(|activation| activation.enabled)
        .unwrap_or(false)
    {
        let settings_value = config
            .plugins
            .get("phoenix.durable")
            .map(|activation| activation.settings.clone())
            .unwrap_or_default();
        let settings = phoenix_durable_plugin::DurablePluginSettings::from_value(&settings_value)
            .map_err(|error| {
            anyhow::anyhow!("phoenix.durable is enabled but its settings are invalid: {error}")
        })?;
        let default_model = models.default_model().unwrap_or_default().to_string();
        let model_client: Arc<dyn phoenix_durable_agent::model::ModelClient> =
            Arc::new(phoenix_durable_agent::model::PhoenixModelsClient::new(
                Arc::new(models.clone()),
                default_model,
            ));
        let plugin = Arc::new(phoenix_durable_plugin::DurablePlugin::new(
            settings,
            Some(model_client),
        ));
        host_plugins.push(plugin.clone());
        Some(plugin)
    } else {
        None
    };
    if config.memory.cognition.enabled
        && cognition_plugin_enabled
        && !host_plugins.iter().any(|plugin| {
            phoenix_plugins::PhoenixPlugin::manifest(plugin.as_ref()).id
                == phoenix_memory::cognition_engine::CognitionPlugin::ID
        })
    {
        let service =
            phoenix_memory::cognition_engine::service_from_config(&config, "local", "default")
                .await?
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "memory.cognition.enabled is true but no cognition service was configured"
                    )
                })?;
        host_plugins
            .extend(phoenix_memory::cognition_engine::CognitionPlugin::builtin_plugins(service)?);
    }
    let automation_plugin_enabled = configured_plugin_enabled(
        &config,
        phoenix_scheduler::automations::plugin::AutomationPlugin::ID,
    );
    let mut automation_service =
        phoenix_scheduler::automations::AutomationService::new(repos.automations());
    if automation_plugin_enabled {
        automation_service = automation_service
            .with_preflight(phoenix_scheduler::automations::local_endpoints(&config));
    }
    let automation_service = Arc::new(automation_service);
    let automation_plugin = Arc::new(
        phoenix_scheduler::automations::plugin::AutomationPlugin::new(automation_service.clone()),
    );
    host_plugins.push(automation_plugin);
    startup_phase!("plugin declarations built", "plugin tooling composed");
    let (tools, mut plugin_host, mut plugin_statuses) = setup::build_tooling_with_model_config(
        &config,
        store.clone(),
        false,
        host_plugins,
        model_config_handle.clone(),
    )
    .await
    .map_err(|error| error.to_string())?;
    startup_phase!(
        "plugin tooling composed",
        "workers spawned and router built"
    );
    let graph = if config.graph.enabled {
        let service = plugin_host.service::<phoenix_graph_engine::GraphEngine>(
            phoenix_graph_engine::GraphPlugin::SERVICE,
        )
        .map_err(|error| {
            anyhow::anyhow!(
                "graph.enabled is true but the knowledge graph plugin did not provide its engine: {error}"
            )
        })?;
        Some(service)
    } else {
        None
    };
    let memory_service = config
        .plugins
        .get(phoenix_memory::MemoryPlugin::ID)
        .is_none_or(|activation| activation.enabled)
        .then(|| {
            plugin_host
                .service::<phoenix_memory::MemoryService>(phoenix_memory::MemoryPlugin::SERVICE)
        })
        .transpose()?;
    let bot_repository = plugin_host
        .service::<phoenix_bot::BotDirectory>(phoenix_bot::BotDirectoryPlugin::SERVICE)?
        .repository();
    let durable_harness = match &durable_plugin {
        Some(plugin) => Some(plugin.try_harness().await.map_err(|error| {
            anyhow::anyhow!("phoenix.durable activated without a live harness: {error}")
        })?),
        None => None,
    };
    let tools = tools.with_session_repositories(repos.cross_session(), repos.conversations());
    let tools = match repos.artifacts() {
        Some(repository) => tools.with_artifact_repository(repository),
        None => tools,
    };
    let tools = match repos.file_intents() {
        Some(repository) => tools.with_file_intent_repository(repository),
        None => tools,
    };
    let tools = match repos.session_search() {
        Some(search) => tools.with_session_search_repository(search),
        None => tools,
    };
    let (tools, mcp_task_service) = if config.tools.mcp_tasks.enabled {
        if !matches!(repos, EngineRepos::Surreal(_)) {
            return Err(
                "tools.mcp_tasks.enabled requires SurrealDB as the primary database".into(),
            );
        }
        let caller: Arc<dyn phoenix_mcp::tasks::McpTaskToolCaller> = Arc::new(tools.clone());
        let drivers = phoenix_mcp::tasks::McpTaskDriverRegistry::new();
        let mut configured = 0usize;
        for server in config
            .tools
            .mcp_servers
            .iter()
            .filter(|server| server.enabled)
        {
            let Some(task_tools) = server.task_tools.clone() else {
                continue;
            };
            let driver = phoenix_mcp::tasks::OrdinaryMcpTaskDriver::new(
                tools.mcp_registry(),
                server.id.clone(),
                task_tools,
            )
            .map_err(anyhow::Error::msg)?
            .with_caller(caller.clone());
            drivers
                .register(server.id.clone(), Arc::new(driver))
                .await
                .map_err(anyhow::Error::msg)?;
            configured += 1;
        }
        if configured == 0 {
            return Err("tools.mcp_tasks.enabled requires at least one enabled MCP server with task_tools configured".into());
        }
        let repository = repos.mcp_tasks();
        let service = Arc::new(
            phoenix_mcp::tasks::service::McpTaskService::new(
                repository,
                drivers,
                (&config.tools.mcp_tasks).into(),
            )
            .map_err(anyhow::Error::msg)?,
        );
        let tools = tools
            .with_runtime_service(service.clone())
            .map_err(std::io::Error::other)?;
        (tools, Some(service))
    } else {
        (tools, None)
    };
    setup::mount_additional_plugin(
        &mut plugin_host,
        &mut plugin_statuses,
        &config,
        Arc::new(phoenix_tools::plugin::ToolsPlugin::new(Arc::new(
            tools.clone(),
        ))),
        &["services.register", "routes.register"],
    )
    .await?;
    let tool_names = tools
        .specs()
        .into_iter()
        .map(|spec| spec.name)
        .collect::<Vec<_>>();
    let visible_tool_names = tools
        .visible_specs()
        .into_iter()
        .map(|spec| spec.name)
        .collect::<Vec<_>>();
    let deferred_tool_names = tools
        .tool_search_plan()
        .deferred
        .into_iter()
        .map(|spec| spec.name)
        .collect::<Vec<_>>();
    setup::mount_additional_plugin(
        &mut plugin_host,
        &mut plugin_statuses,
        &config,
        Arc::new(phoenix_evals::EvalDiagnosticsPlugin::new(
            phoenix_api::auth::build_policy(&config)?,
            tool_names,
            visible_tool_names,
            deferred_tool_names,
            usage_repository.clone(),
        )),
        &["routes.register"],
    )
    .await?;
    setup::mount_additional_plugin(
        &mut plugin_host,
        &mut plugin_statuses,
        &config,
        Arc::new(
            phoenix_agent::runs_surface::RunsSurfacePlugin::new(
                phoenix_api::auth::build_policy(&config)?,
                run_repository.clone(),
                repos.conversations(),
                tool_ledger_repository.clone(),
            )
            .with_stream_deadline(std::time::Duration::from_secs(
                config.agent.request_timeout_seconds,
            )),
        ),
        &["routes.register"],
    )
    .await?;
    let letta_plugin_enabled =
        configured_plugin_enabled(&config, phoenix_memory::letta::LettaPlugin::ID);
    let letta = if !config.letta.enabled || !letta_plugin_enabled {
        None
    } else {
        Some(
            (*plugin_host.service::<phoenix_memory::letta::LettaService>(
                phoenix_memory::letta::LettaPlugin::SERVICE,
            )?)
            .clone(),
        )
    };
    if let Some(service) = letta.as_ref() {
        tracing::info!(root = %service.memory_root().display(), "the stateful-agent layer is on");
    }
    if graph.is_some() {
        tracing::info!("the lifecycle-managed knowledge graph plugin is on");
    }
    tracing::info!(
        %address,
        database = %database,
        engine = repos.engine_label(),
        "Phoenix local workspace listening"
    );
    let mcp_task_worker = mcp_task_service
        .as_ref()
        .map(|service| service.clone().start(cancellation.clone()));
    let task_lease_recovery_worker = if config.database.engine == DatabaseEngine::Surreal {
        let repository = task_repository.clone();
        let shutdown = cancellation.clone();
        Some(spawn_supervised(
            "task-lease-recovery",
            shutdown.clone(),
            move || {
                let repository = repository.clone();
                let shutdown = shutdown.clone();
                Box::pin(async move {
                    let mut interval = tokio::time::interval(Duration::from_secs(15));
                    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                    loop {
                        tokio::select! {
                            _ = shutdown.cancelled() => break,
                            _ = interval.tick() => match repository.recover_expired_task_leases().await {
                                Ok(count) if count > 0 => tracing::warn!(count, "reclaimed expired task leases"),
                                Ok(_) => {},
                                Err(error) => tracing::error!(%error, "could not reclaim expired task leases"),
                            }
                        }
                    }
                })
            },
        ))
    } else {
        None
    };
    spawn_skill_curator(&config, cancellation.clone());
    if config.memory.consolidation_enabled {
        spawn_memory_lifecycle(
            &config,
            memory_repository.clone(),
            repos.proactive_candidate_repository(),
            cancellation.clone(),
        );
        match plugin_host.service::<phoenix_memory::ConsolidationService>(
            phoenix_memory::MemoryPlugin::CONSOLIDATION_ENGINE_SERVICE,
        ) {
            Ok(service) => spawn_memory_maintenance(
                &config,
                service
                    .as_ref()
                    .clone()
                    .with_policy(phoenix_memory::ConsolidationPolicy {
                        max_items_per_type: config.memory.max_items_per_type,
                        ..phoenix_memory::ConsolidationPolicy::default()
                    })
                    .with_retention_days(0),
                cancellation.clone(),
            ),
            Err(error) => tracing::warn!(
                %error,
                plugin = phoenix_memory::MemoryPlugin::CONSOLIDATION_PLUGIN,
                "memory maintenance plugin is unavailable; scheduled consolidation will not start"
            ),
        }
    }
    if config.memory.consolidation_enabled {
        match plugin_host.service::<phoenix_memory::Sentinel>("phoenix.memory.repair") {
            Ok(service) => {
                let memory = plugin_host.service::<phoenix_memory::MemoryService>(
                    phoenix_memory::MemoryPlugin::SERVICE,
                )?;
                let memory = memory
                    .as_ref()
                    .clone()
                    .with_retention_days(0)
                    .with_embedder(phoenix_memory::embedder_for(&config));
                let sentinel =
                    phoenix_memory::MemoryServiceBinding::bind_memory(service.as_ref(), memory);
                spawn_memory_sentinel(&config, sentinel, cancellation.clone());
            }
            Err(error) => tracing::warn!(
                %error,
                plugin = "phoenix.memory.repair",
                "memory repair plugin is unavailable; scheduled repair will not start"
            ),
        }
    }
    if proactive_plugin_enabled {
        if let Some(repository) = proactive_repository {
            let watch_board_ids = config
                .plugins
                .get(phoenix_proactive::ProactivePlugin::ID)
                .and_then(|activation| activation.settings.get("watch_board_ids"))
                .and_then(serde_json::Value::as_array)
                .map(|boards| {
                    boards
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(str::trim)
                        .filter(|board| !board.is_empty())
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            spawn_proactive_signal_worker(
                repository,
                kanban_service.clone(),
                watch_board_ids,
                proactive_owner.clone(),
                cancellation.clone(),
            );
        }
    }
    tracing::info!("startup checkpoint 1: background workers spawned");
    if automation_plugin_enabled {
        automation_service.set_executor(build_automation_executor_with_repositories(
            &config,
            store.clone(),
            AgentRepositories::from_engine(&repos, memory_repository.clone()),
            models.clone(),
            tools.clone(),
        ));
    }
    tracing::info!("startup checkpoint 2: automation service built");
    let automation_worker = automation_plugin_enabled
        .then(|| {
            spawn_automation_scheduler(
                automation_service.as_ref().clone(),
                config.automations.tick_seconds,
                cancellation.clone(),
            )
        })
        .flatten();
    tracing::info!(
        enabled = automation_plugin_enabled,
        "startup checkpoint 3: automation scheduler initialization completed"
    );
    let scheduled_jobs_worker = {
        let EngineRepos::Surreal(surreal_repos) = &repos;
        let scheduler_config = phoenix_scheduler::SchedulerConfig {
            max_parallel_jobs: config.scheduler.max_parallel_jobs.max(1),
            catch_up_missed: config.scheduler.catch_up_missed,
            catch_up_grace_seconds: config.scheduler.catch_up_grace_seconds,
            inactivity_timeout_seconds: config.scheduler.inactivity_timeout_seconds,
            tick_seconds: config.scheduler.tick_seconds.max(5),
        };
        let scheduler = phoenix_scheduler::Scheduler::with_repository(
            surreal_repos.scheduled_jobs.clone(),
            scheduler_config,
        );
        let agent = build_background_agent(
            &config,
            &store,
            AgentRepositories::from_engine(&repos, memory_repository.clone()),
            models.clone(),
            &tools,
        );
        let workspace = config
            .security
            .workspace_roots
            .first()
            .map(|root| root.display().to_string());
        spawn_scheduled_jobs_worker(
            scheduler,
            agent,
            store.clone(),
            workspace,
            config.scheduler.inactivity_timeout_seconds,
            config.scheduler.tick_seconds.max(5),
            cancellation.clone(),
        )
    };
    tracing::info!("startup checkpoint 4: scheduled-jobs worker spawned");
    // Cron jobs (`/api/cron/jobs`) run on their own scheduler. Without this
    // worker the jobs API is a CRUD shell: `/run` re-arms a timestamp and the
    // row is never read again. Same supervised pattern as every other worker.
    let cron_worker = {
        let EngineRepos::Surreal(surreal_repos) = &repos;
        let agent = build_background_agent(
            &config,
            &store,
            AgentRepositories::from_engine(&repos, memory_repository.clone()),
            models.clone(),
            &tools,
        );
        spawn_cron_scheduler(
            store.clone(),
            surreal_repos.cron.clone(),
            agent,
            CronSchedulerSettings {
                tick_seconds: config.scheduler.tick_seconds.max(5),
                max_parallel: config.scheduler.max_parallel_jobs.max(1),
                run_timeout_seconds: config.scheduler.inactivity_timeout_seconds,
                catch_up_missed: config.scheduler.catch_up_missed,
                catch_up_grace_seconds: config.scheduler.catch_up_grace_seconds,
            },
            cancellation.clone(),
        )
    };
    tracing::info!("startup checkpoint 4b: cron-scheduler worker spawned");
    let subagent_worker = if config.orchestrator.enable_subagents {
        let mut scheduler = phoenix_orchestrator::TaskScheduler::with_repository(
            task_repository.clone(),
            config.orchestrator.max_concurrency,
            Duration::from_secs(300),
        )?
        .with_auto_review(configured_auto_review(&config))?;
        tracing::info!(
            enabled = config.orchestrator.auto_review_enabled,
            min_age_secs = config.orchestrator.auto_review_min_age_secs,
            max_attempts = config.orchestrator.auto_review_max_attempts,
            "auto-review sweep configured for policy-gated tasks"
        );
        let collaboration =
            phoenix_orchestrator::CollaborationMode::parse(&config.orchestrator.collaboration)
                .map_err(|error| error.to_string())?;
        scheduler = scheduler.with_collaboration(collaboration);
        tracing::info!(mode = collaboration.as_str(), "collaboration mode");
        if config.orchestrator.guardian {
            let reviewer_models = models.clone();
            let reviewer = std::sync::Arc::new(phoenix_orchestrator::guardian::ModelReviewer::new(
                move |prompt: String| {
                    let models = reviewer_models.clone();
                    async move {
                        let model = models.default_model().ok_or_else(|| {
                            phoenix_core::PhoenixError::Config(
                                "the guardian reviewer needs a default model".into(),
                            )
                        })?;
                        let request = phoenix_models::ChatRequest::new(
                            model,
                            vec![phoenix_core::Message::user(prompt)],
                        );
                        let response = models.complete(&request).await?;
                        Ok(response.content)
                    }
                },
            ));
            scheduler = scheduler.with_guardian(reviewer);
            tracing::info!("guardian review is enabled for scheduled tasks");
        }
        let agent = phoenix_agent::AgentRunner::new_shared(
            store.clone(),
            Arc::clone(&config),
            models.clone(),
            tools.clone(),
        )
        .with_conversation_repository(repos.conversations())
        .with_cross_session_repository(repos.cross_session())
        .with_bot_repository(bot_repository.clone())
        .with_goal_repository(repos.goals())
        .with_run_repository(run_repository.clone())
        .with_routing_repository(repos.routing())
        .with_task_repository(task_repository.clone())
        .with_tool_ledger_repository(tool_ledger_repository.clone())
        .with_memory_repository(memory_repository.clone());
        let agent = match repos.scorecard() {
            Some(repository) => agent.with_scorecard_repository(repository),
            None => agent,
        };
        let executor = match plugin_host
            .service::<phoenix_orchestrator::acceptance::AcceptanceTaskVerifier>(
                phoenix_orchestrator::plugin::AcceptanceVerifierPlugin::SERVICE,
            ) {
            Ok(verifier) => {
                let verifier: Arc<dyn phoenix_orchestrator::TaskVerifier> = verifier;
                let executor =
                    phoenix_orchestrator::AgentTaskExecutor::new(agent, verifier, store.clone())
                        .with_task_repository(task_repository.clone())
                        .with_swarm_repository(repos.swarms());
                let executor = match repos.artifacts() {
                    Some(repository) => executor.with_artifact_repository(repository),
                    None => executor,
                };
                Some(Arc::new(executor.with_collaboration(collaboration)))
            }
            Err(error) => {
                tracing::warn!(
                    %error,
                    plugin = phoenix_orchestrator::plugin::AcceptanceVerifierPlugin::ID,
                    "the acceptance verifier plugin is unavailable; the subagent verification worker is disabled"
                );
                None
            }
        };
        let worker_shutdown = cancellation.clone();
        executor.map(|executor| {
            // Supervised: a panicked subagent worker must be restarted with
            // backoff, not left dead until the next server restart. The
            // summary is logged here because the supervised handle is ().
            // `executor` is already an Arc<AgentTaskExecutor>; cloning it per
            // (re)start is all the closure needs.
            spawn_supervised("local-subagent-worker", worker_shutdown.clone(), move || {
                let scheduler = scheduler.clone();
                let executor = executor.clone();
                let worker_shutdown = worker_shutdown.clone();
                Box::pin(async move {
                    match scheduler
                        .run_worker(
                            "phoenix-local-subagents",
                            Duration::from_secs(2),
                            worker_shutdown,
                            executor,
                        )
                        .await
                    {
                        Ok(summary) => {
                            tracing::info!(?summary, "local subagent worker stopped")
                        }
                        Err(error) => {
                            tracing::error!(%error, "local subagent worker stopped with an error")
                        }
                    }
                })
            })
        })
    } else {
        None
    };
    let autopilot_engine = if config.autonomy.enabled {
        let autopilot_agent = phoenix_agent::AgentRunner::new_shared(
            store.clone(),
            Arc::clone(&config),
            models.clone(),
            tools.clone(),
        )
        .with_conversation_repository(repos.conversations())
        .with_cross_session_repository(repos.cross_session())
        .with_bot_repository(bot_repository.clone())
        .with_goal_repository(repos.goals())
        .with_run_repository(run_repository.clone())
        .with_routing_repository(repos.routing())
        .with_task_repository(task_repository.clone())
        .with_tool_ledger_repository(tool_ledger_repository.clone())
        .with_memory_repository(memory_repository.clone());
        let autopilot_agent = match repos.scorecard() {
            Some(repository) => autopilot_agent.with_scorecard_repository(repository),
            None => autopilot_agent,
        };
        let autopilot_agent = match letta.clone() {
            Some(service) => autopilot_agent.with_letta(service),
            None => autopilot_agent,
        };
        let engine = std::sync::Arc::new(phoenix_orchestrator::goal_engine::GoalEngine::new(
            phoenix_orchestrator::goal_engine::GoalEngineParams {
                config: config.as_ref().clone(),
                store: Arc::new(store.clone()),
                tasks: task_repository.clone(),
                bots: bot_repository.clone(),
                conversations: repos.conversations(),
                contracts: Some(std::sync::Arc::new(store.clone())),
                agent: autopilot_agent,
                tool_names: tools.specs().into_iter().map(|spec| spec.name).collect(),
                toolsets: tools.toolsets().names(),
            },
        ));
        engine.spawn(cancellation.clone());
        tracing::info!(
            mode = %config.autonomy.mode,
            tick_seconds = config.autonomy.tick_seconds,
            "the goal autopilot is running"
        );
        Some(engine)
    } else {
        None
    };
    let mut extras = phoenix_api::Extras {
        automations: automation_plugin_enabled.then(|| automation_service.as_ref().clone()),
        capture: capture_sink,
        graph,
        letta,
        memory_service,
        autopilot: autopilot_engine.clone(),
        durable: durable_harness
            .clone()
            .map(|harness| phoenix_durable_api::DurableState::new(harness)),
        // The boot coordinator is the single runtime-config authority: the
        // API adapter reads its snapshot so watcher and admin-API reloads
        // reach routes without a restart.
        runtime_config: Some(std::sync::Arc::clone(
            runtime_config_boot.handle().coordinator(),
        )),
        // The admin reload endpoint re-reads the same targets through that
        // coordinator; without this hook it can only report `not_applied`.
        runtime_config_reload: Some(runtime_config_boot.admin_reload_hook()),
        ..Default::default()
    };
    extras.mcp_task_worker_available = mcp_task_service.is_some();
    extras.task_worker_available = subagent_worker.is_some();
    // The parity surface is disabled until the phoenix-api-parity route
    // extraction compiles again. phoenix-api already serves these routes;
    // enabling parity while it is broken would block the entire binary build
    // and leave the runtime unable to start. Re-enable once that crate builds.
    let plugin_health_checker = plugin_host
        .health_checker()
        .with_seam_inventory(plugin_host.kernel().seams.inventory());
    extras.plugin_health_checker = Some(match tools.external_plugin_health_checker() {
        Some(external) => plugin_health_checker.merge(external),
        None => plugin_health_checker,
    });
    for contribution in plugin_host.route_contributions() {
        let plugin_id = contribution.plugin_id().to_owned();
        let required = contribution.required();
        let mounted = phoenix_api::PluginApiRoutes::from_contribution(contribution)
            .and_then(|routes| extras.register_plugin_routes(routes));
        if let Err(error) = mounted {
            let reason = format!("its API route surface could not be mounted: {error}");
            if required {
                return Err(anyhow::anyhow!("plugin {plugin_id} is required but {reason}").into());
            }
            if let Some(status) = plugin_statuses.iter_mut().find(|s| s.id == plugin_id) {
                status.state = phoenix_plugins::PluginState::Failed;
                status.failure_reason = Some(reason.clone());
            }
            tracing::warn!(
                plugin = %plugin_id,
                %error,
                "an optional plugin route contribution was not mounted; the plugin is reported failed"
            );
        }
    }
    // F14: the canonical `/api/config/models` aliases cannot be contributed by
    // the plugin itself (the SDK rejects namespaces outside
    // `/api/plugins/<plugin-id>/`), so the host mounts them. They go through
    // this same plugin-route seam instead of being merged onto the finished
    // router: `router_with_extras` layers the API auth middleware around these
    // entries, while a merge afterwards bypassed authentication entirely.
    extras.plugin_routes.push(phoenix_api::PluginApiRoutes {
        plugin_id: setup::model_config_plugin::ID.to_string(),
        namespace: setup::model_config_plugin::CANONICAL_NAMESPACE.to_string(),
        router: setup::model_config_plugin::canonical_router(model_config_handle.clone()),
    });
    repos.configure_extras(&mut extras);

    let proactive_engine = if proactive_plugin_enabled {
        proactive_plugin.engine().await
    } else {
        None
    };

    let autonomous_agent = phoenix_agent::AgentRunner::new_shared(
        store.clone(),
        Arc::clone(&config),
        models.clone(),
        tools.clone(),
    )
    .with_memory_repository(memory_repository.clone())
    .with_conversation_repository(repos.conversations())
    .with_cross_session_repository(repos.cross_session())
    .with_bot_repository(bot_repository.clone())
    .with_goal_repository(repos.goals())
    .with_run_repository(run_repository.clone())
    .with_routing_repository(repos.routing())
    .with_task_repository(task_repository.clone())
    .with_tool_ledger_repository(tool_ledger_repository.clone())
    .with_audit_repository(audit_repository.clone());

    // The workflow run executor: `/api/workflows` runs execute their graph
    // against real tools and real agent turns instead of waiting for callers
    // to post every node result by hand. Constructed after `autonomous_agent`
    // because it reuses that runner to drive each node.
    extras.workflow_executor = Some(std::sync::Arc::new(
        phoenix_api::workflow_executor::WorkflowExecutor::new(
            {
                let EngineRepos::Surreal(surreal_repos) = &repos;
                surreal_repos.workflows.clone()
            },
            store.clone(),
            std::sync::Arc::new(autonomous_agent.clone()),
            tools.clone(),
        ),
    ));
    if let Some(executor) = extras.workflow_executor.as_ref() {
        phoenix_api::workflow_executor::spawn_recovery_sweep(executor, 10_000);
    }

    setup::mount_additional_plugin(
        &mut plugin_host,
        &mut plugin_statuses,
        &config,
        Arc::new(phoenix_agent::AgentRunnerPlugin::new(Arc::new(
            autonomous_agent.clone(),
        ))),
        &["services.register"],
    )
    .await?;
    if superagent_cfg.enabled {
        let service = plugin_host
            .service::<phoenix_agent::AgentLoopService>(phoenix_agent::AGENT_LOOP_SERVICE)?;
        for executor in &superagent_composition.executors {
            executor
                .attach(service.clone(), tools.clone())
                .map_err(std::io::Error::other)?;
        }
        let context_memory = tools.memory_service();
        let context_graph = if config.graph.enabled {
            Some(plugin_host.service::<phoenix_graph_engine::GraphEngine>(
                phoenix_graph_engine::GraphPlugin::SERVICE,
            )?)
        } else {
            None
        };
        for (coordinator, executor) in superagent_composition
            .coordinators
            .iter()
            .zip(&superagent_composition.executors)
        {
            coordinator
                .attach_context_provider(
                    executor.context_provider(context_memory.clone(), context_graph.clone()),
                )
                .map_err(std::io::Error::other)?;
        }
        if config
            .plugins
            .get(phoenix_decisions::DecisionsPlugin::ID)
            .is_none_or(|activation| activation.enabled)
        {
            let cache = plugin_host.service::<phoenix_decisions::DecisionCacheService>(
                phoenix_decisions::DecisionsPlugin::SERVICE,
            )?;
            let reuse = Arc::new(super::superagent_runtime::AdmissionReuseAdapter(cache));
            for coordinator in &superagent_composition.coordinators {
                coordinator
                    .attach_admission_reuse(reuse.clone())
                    .map_err(std::io::Error::other)?;
            }
        }
    }
    let checker = plugin_host
        .health_checker()
        .with_seam_inventory(plugin_host.kernel().seams.inventory());
    extras.plugin_health_checker = Some(match tools.external_plugin_health_checker() {
        Some(external) => checker.merge(external),
        None => checker,
    });

    let proactive_ticket_worker = if proactive_plugin_enabled {
        spawn_proactive_ticket_worker(
            kanban_service.clone(),
            proactive_engine.clone(),
            autonomous_agent.clone(),
            repos.conversations(),
            repos.runs(),
            cancellation.clone(),
        )
    } else {
        None
    };

    if let Some(ledger) = extras.capability_ledger.clone() {
        spawn_capability_ledger_worker(
            ledger,
            autonomous_agent,
            repos.conversations(),
            repos.group_graph(),
            repos.bots(),
            phoenix_messages::MessagesPluginRepository::scoped_to(
                messages_repo_for_turns.as_ref(),
                phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
            ),
            mention_timeout,
            cancellation.clone(),
        );
    }

    tracing::info!("startup checkpoint 5: extras configured");
    let control_plane = std::sync::Arc::new(
        phoenix_orchestrator::ControlPlane::new("local")
            .with_plan_evolution(repos.plan_evolution())
            .with_assessments(repos.assessments())
            .with_scopes(repos.scopes())
            .with_worktrees(repos.worktrees())
            .with_session_snapshots(repos.session_snapshots())
            .with_provider_diagnostics(repos.provider_diagnostics())
            .with_run_recovery(repos.run_recovery())
            .with_overnight_runs(repos.overnight_runs()),
    );
    control_plane
        .clone()
        .spawn_supervisor(Duration::from_secs(10), cancellation.clone());
    let surreal_changefeed_worker = {
        // Arc-wrapped: the supervised closure re-runs on restart and needs to
        // clone its captures per invocation; the workers are &self-step types.
        let worker = std::sync::Arc::new(
            phoenix_memory::lifecycle_jobs::changefeed_worker::IncrementalMemoryWorker::new(
                engine.clone(),
                "phoenix-server-memory-changefeed",
            ),
        );
        let community_worker = std::sync::Arc::new(
            phoenix_memory::lifecycle_jobs::changefeed_worker::IncrementalGraphCommunityWorker::new(
                engine.clone(),
                "phoenix-server-graph-community-changefeed",
            ),
        );
        let cancel = cancellation.clone();
        spawn_supervised("memory-graph-changefeed", cancel.clone(), move || {
            let worker = worker.clone();
            let community_worker = community_worker.clone();
            let cancel = cancel.clone();
            Box::pin(async move {
                let mut ticker = tokio::time::interval(Duration::from_secs(15));
                ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    tokio::select! {
                        _ = cancel.cancelled() => break,
                        _ = ticker.tick() => {
                            if let Err(error) = worker
                                .catch_up(
                                    phoenix_storage_surrealdb::changefeed::CatchUpBudget {
                                        page_limit: 32,
                                        ..Default::default()
                                    },
                                    cancel.cancelled(),
                                    |batches| async move {
                                        if !batches.is_empty() {
                                            tracing::debug!(
                                                batch_count = batches.len(),
                                                "processed memory_item changefeed batches"
                                            );
                                        }
                                        Ok(())
                                    },
                                )
                                .await
                            {
                                tracing::error!(%error, "memory changefeed catch-up failed");
                            }
                            if let Err(error) = community_worker
                                .step(32, |dirty_count| async move {
                                    tracing::debug!(
                                        dirty_count,
                                        "observed graph_entity/graph_edge changefeed batches for Leiden community refresh"
                                    );
                                    Ok(())
                                })
                                .await
                            {
                                tracing::error!(%error, "graph community changefeed step failed");
                            }
                        }
                    }
                }
            })
        })
    };
    let surreal_collab_watcher = {
        // engine cloned per (re)start: the supervised closure re-runs it after
        // a failure, so a watcher that dies (or a DB that was briefly down at
        // startup) recovers with backoff instead of staying dead forever.
        let engine = engine.clone();
        let cancel = cancellation.clone();
        spawn_supervised("surreal-collab-watcher", cancel.clone(), move || {
            let engine = engine.clone();
            let cancel = cancel.clone();
            Box::pin(async move {
                match phoenix_storage_surrealdb::live_hub::BotCollaborationWatcher::start(
                    &engine,
                    phoenix_storage_surrealdb::live_hub::LiveScopeFilter::default(),
                    128,
                )
                .await
                {
                    Ok(mut watcher) => {
                        let mut termination_watch = tokio::time::interval(Duration::from_secs(30));
                        loop {
                            tokio::select! {
                                _ = cancel.cancelled() => break,
                                maybe_event = watcher.events.recv() => {
                                    let Some(event) = maybe_event else { break };
                                    tracing::debug!(
                                        table = %event.table,
                                        action = ?event.action,
                                        "observed live multi-bot collaboration event"
                                    );
                                }
                                _ = termination_watch.tick() => {
                                    if let Some(reason) = collab_restart_reason(
                                        watcher.is_terminated(),
                                        watcher.terminal_error().as_deref(),
                                    ) {
                                        tracing::error!(
                                            reason = %reason,
                                            "live collaboration watcher terminated; restarting under supervision"
                                        );
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    Err(error) => {
                        tracing::warn!(%error, "could not start SurrealDB live collaboration watcher");
                    }
                }
            })
        })
    };
    tracing::info!("startup checkpoint 5b: control plane supervisor spawned");
    let router_started_at = std::time::Instant::now();
    tracing::info!("startup checkpoint 6: building router");
    // Seed the API-side desktop policy from the same `[tools]` mapping the
    // control session receives, so the two sides cannot drift to different
    // defaults. A failure leaves the historical default seed in place; the
    // session's own policy is unaffected and remains the execution authority.
    #[cfg(feature = "desktop")]
    {
        let safety = phoenix_host_composition::desktop_safety_policy(&config.tools);
        if let Err(error) = phoenix_api::routes::execution::operator::install_computer_policy(safety)
        {
            tracing::error!(
                %error,
                "the API-side desktop policy was not seeded from the [tools] configuration"
            );
        }
    }
    let router = phoenix_api::router_with_extras(
        store.clone(),
        config.as_ref().clone(),
        models,
        tools,
        plugin_statuses,
        extras,
    )
    .layer(axum::middleware::from_fn_with_state(
        autopilot_engine.clone(),
        health_signal_layer,
    ));
    // F14: the canonical model-config aliases are mounted through the plugin
    // route seam while `extras` is assembled above, inside the auth middleware.
    // Do not merge them onto this finished router: merged-after-layer routes
    // are outside authentication.
    tracing::info!(
        elapsed_ms = router_started_at.elapsed().as_millis() as u64,
        "startup checkpoint 7: router built"
    );
    if !api_router_publisher.publish(router) {
        return Err("the complete API router was already published during startup".into());
    }
    tracing::info!(
        startup_id = %startup.startup_id,
        process_to_ready_router_ms = process_started.elapsed().as_millis() as u64,
        serve_to_ready_router_ms = startup.started_at.elapsed().as_millis() as u64,
        "Phoenix core API router published"
    );
    // Reload watching is optional once the boot snapshot and its service have
    // been published. Resolve its files off the async workers after the API is
    // serving so filesystem discovery cannot lengthen readiness.
    let _model_config_watcher = match tokio::task::spawn_blocking(
        phoenix_config::model_config::discover,
    )
    .await
    {
        Ok(Ok(sources)) => Some(phoenix_config::model_config::spawn_watcher(
            sources,
            model_config_cancel.clone(),
            model_config_handle.clone(),
            phoenix_config::model_config::WatchParams::default(),
        )),
        Ok(Err(error)) => {
            tracing::warn!(
                %error,
                "runtime model config sources are unavailable; continuing with the boot snapshot"
            );
            None
        }
        Err(error) => {
            tracing::warn!(
                %error,
                "runtime model config discovery could not start; continuing with the boot snapshot"
            );
            None
        }
    };
    // Phoenix Link: announce the agent's profile so peers can find it by
    // handle without a manual command. One-shot and non-blocking — relay
    // latency must never delay startup; a failure still leaves the agent
    // reachable by npub.
    if config.phoenix_link.enabled {
        let link_key = config.phoenix_link.private_key.as_ref().and_then(|secret| {
            phoenix_security::Secret::resolve(secret.expose())
                .ok()
                .filter(|resolved| !resolved.is_empty())
                .map(|resolved| resolved.expose().to_string())
        });
        match link_key {
            Some(key) => {
                let client =
                    phoenix_link::PhoenixLinkClient::new(phoenix_link::PhoenixLinkConfig {
                        enabled: true,
                        relays: config.phoenix_link.relays.clone(),
                        private_key: Some(key),
                        name: config.phoenix_link.name.clone(),
                        board_topic: config.phoenix_link.board_topic.clone(),
                    });
                tokio::spawn(async move {
                    match client.announce().await {
                        Ok(value) => {
                            let accepted = value
                                .get("profile_relays_accepted")
                                .and_then(serde_json::Value::as_u64);
                            let failed = value
                                .get("profile_relays_failed")
                                .and_then(serde_json::Value::as_u64);
                            tracing::info!(
                                accepted = accepted.unwrap_or(0),
                                failed = failed.unwrap_or(0),
                                "phoenix link profile announced at startup"
                            );
                        }
                        Err(error) => {
                            tracing::warn!(%error, "phoenix link startup announce failed; identity remains reachable by npub")
                        }
                    }
                });
            }
            None => {
                tracing::warn!(
                    "phoenix_link enabled but private_key missing or unresolvable; startup announce skipped"
                );
            }
        }
    }
    tracing::info!("startup checkpoint 8: entering supervise");
    startup.complete_phase("workers spawned and router built", "serving");
    let server = async {
        match (&mut server_task).await {
            Ok(result) => result,
            Err(error) => Err(std::io::Error::other(error)),
        }
    };
    let shutdown_signal = async move {
        if let Err(error) = shutdown_signal_rx.await {
            tracing::debug!(%error, "shutdown signal task ended without notifying the server");
        }
    };
    let server_result = phoenix_runtime::supervise(
        server,
        shutdown_signal,
        cancellation.clone(),
        Duration::from_secs(30),
    )
    .await;
    // Workers observe the cancellation, but one wedged in an unbounded store
    // call must not keep the process alive past the supervisor's grace; the
    // same configured grace bounds every remaining shutdown await.
    let shutdown_deadline = tokio::time::Instant::now()
        + Duration::from_secs(config.service.shutdown_grace_seconds.max(1));
    if tokio::time::timeout_at(shutdown_deadline, runtime_config_boot.shutdown())
        .await
        .is_err()
    {
        tracing::warn!("runtime config boot did not stop before the shutdown deadline");
    }
    model_config_cancel.cancel();
    cancellation.cancel();
    join_worker_before(
        shutdown_deadline,
        "memory-graph-changefeed",
        surreal_changefeed_worker,
    )
    .await;
    join_worker_before(
        shutdown_deadline,
        "surreal-collab-watcher",
        surreal_collab_watcher,
    )
    .await;
    if let Some(worker) = proactive_ticket_worker {
        join_worker_before(shutdown_deadline, "proactive-ticket-worker", worker).await;
    }
    if let Some(worker) = automation_worker {
        join_worker_before(shutdown_deadline, "automation-scheduler", worker).await;
    }
    if let Some(worker) = scheduled_jobs_worker {
        join_worker_before(shutdown_deadline, "scheduled-jobs-worker", worker).await;
    }
    if let Some(worker) = cron_worker {
        join_worker_before(shutdown_deadline, "cron-scheduler", worker).await;
    }
    if let Some(worker) = task_lease_recovery_worker {
        join_worker_before(shutdown_deadline, "task-lease-recovery", worker).await;
    }
    if let Some(worker) = mcp_task_worker {
        join_worker_before(shutdown_deadline, "mcp-task-worker", worker).await;
    }
    if let Some(worker) = subagent_worker {
        join_worker_before(shutdown_deadline, "local-subagent-worker", worker).await;
    }
    let plugin_shutdown = plugin_host.shutdown().await;
    let storage_shutdown = repos.shutdown().await;
    if let Some(sidecar) = surreal_sidecar.take() {
        sidecar.shutdown().await;
    }
    server_result??;
    plugin_shutdown?;
    storage_shutdown?;
    if let Some(sidecar) = surreal_sidecar {
        sidecar.shutdown().await;
    }
    Ok(())
}

pub fn build_automation_service_with_repositories(
    config: &Config,
    store: phoenix_storage_surrealdb::Store,
    automation_repository: std::sync::Arc<dyn phoenix_storage_surrealdb::AutomationRepository>,
    repositories: AgentRepositories,
    models: phoenix_models::ModelRouter,
    tools: phoenix_tools::ToolRegistry,
) -> phoenix_scheduler::automations::AutomationService {
    let executor =
        build_automation_executor_with_repositories(config, store, repositories, models, tools);
    let endpoints = phoenix_scheduler::automations::local_endpoints(config);
    if !endpoints.is_empty() {
        tracing::info!(
            count = endpoints.len(),
            "the scheduler checks the local provider endpoints before a run"
        );
    }
    phoenix_scheduler::automations::AutomationService::new(automation_repository)
        .with_executor(executor)
        .with_preflight(endpoints)
}

/// Durable repositories shared by background agents and automation executors.
struct AgentRepositories {
    memory: std::sync::Arc<dyn phoenix_storage_surrealdb::MemoryRepository>,
    goal: std::sync::Arc<dyn phoenix_storage_surrealdb::GoalRepository>,
    run: std::sync::Arc<dyn phoenix_storage_surrealdb::RunRepository>,
    task: std::sync::Arc<dyn phoenix_storage_surrealdb::TaskRepository>,
    tool_ledger: std::sync::Arc<dyn phoenix_storage_surrealdb::ToolLedgerRepository>,
    audit: std::sync::Arc<dyn phoenix_storage_surrealdb::AuditReadRepository>,
}

impl AgentRepositories {
    fn from_engine(
        repos: &EngineRepos,
        memory: std::sync::Arc<dyn phoenix_storage_surrealdb::MemoryRepository>,
    ) -> Self {
        Self {
            memory,
            goal: repos.goals(),
            run: repos.runs(),
            task: repos.tasks(),
            tool_ledger: repos.tool_ledger(),
            audit: repos.audit(),
        }
    }
}

fn build_background_agent(
    config: &Config,
    store: &phoenix_storage_surrealdb::Store,
    repositories: AgentRepositories,
    models: phoenix_models::ModelRouter,
    tools: &phoenix_tools::ToolRegistry,
) -> phoenix_agent::AgentRunner {
    let AgentRepositories {
        memory,
        goal,
        run,
        task,
        tool_ledger,
        audit,
    } = repositories;
    let mut agent =
        phoenix_agent::AgentRunner::new(store.clone(), config.clone(), models, tools.clone())
            .with_memory_repository(memory)
            .with_goal_repository(goal)
            .with_run_repository(run)
            .with_task_repository(task)
            .with_tool_ledger_repository(tool_ledger);
    if tools
        .runtime_service::<phoenix_storage_surrealdb::AuditRecorder>()
        .is_none()
    {
        agent = agent.with_audit_repository(audit);
    }
    agent
}

fn build_automation_executor_with_repositories(
    config: &Config,
    store: phoenix_storage_surrealdb::Store,
    repositories: AgentRepositories,
    models: phoenix_models::ModelRouter,
    tools: phoenix_tools::ToolRegistry,
) -> std::sync::Arc<dyn phoenix_scheduler::automations::AutomationExecutor> {
    let agent = build_background_agent(config, &store, repositories, models, &tools);
    let workspace = config
        .security
        .workspace_roots
        .first()
        .map(|root| root.display().to_string());
    let executor = std::sync::Arc::new(crate::automation_runtime::RuntimeExecutor::new(
        store.clone(),
        agent,
        tools,
        workspace,
    ));
    executor
}

// A worker that survives this long has recovered; the next failure starts at
// the base delay instead of inheriting an old backoff streak.
const SUPERVISED_STABLE_RUNTIME: Duration = Duration::from_secs(30);

fn spawn_supervised<F>(
    name: &'static str,
    shutdown: tokio_util::sync::CancellationToken,
    mut worker: F,
) -> tokio::task::JoinHandle<()>
where
    F: FnMut() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> + Send + 'static,
{
    tokio::spawn(async move {
        let mut attempt: u32 = 0;
        loop {
            if shutdown.is_cancelled() {
                break;
            }
            let started_at = std::time::Instant::now();
            let result = std::panic::AssertUnwindSafe(worker()).catch_unwind().await;
            // A clean shutdown makes the worker return Ok; don't log a false
            // restart or bump the failure counter on the way out.
            if shutdown.is_cancelled() {
                break;
            }
            if started_at.elapsed() >= SUPERVISED_STABLE_RUNTIME {
                attempt = 0;
            }
            attempt = attempt.saturating_add(1);
            if result.is_ok() {
                tracing::error!(
                    worker = name,
                    attempt,
                    "a background worker stopped and is being restarted"
                );
            } else {
                tracing::error!(
                    worker = name,
                    attempt,
                    "a background worker panicked and is being restarted"
                );
            }
            let delay = Duration::from_millis((250u64.saturating_mul(attempt as u64)).min(30_000));
            tokio::select! {
                _ = shutdown.cancelled() => break,
                _ = tokio::time::sleep(delay) => {}
            }
        }
    })
}

/// Await a supervised worker's join handle at shutdown, but never past
/// `deadline`. A worker wedged in an unbounded store call must not keep the
/// process alive after the server stopped; the runtime drops what remains.
async fn join_worker_before(
    deadline: tokio::time::Instant,
    name: &'static str,
    worker: tokio::task::JoinHandle<()>,
) {
    match tokio::time::timeout_at(deadline, worker).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => tracing::error!(%error, worker = name, "a background worker panicked"),
        Err(_) => tracing::warn!(
            worker = name,
            "a background worker did not stop before the shutdown deadline"
        ),
    }
}

fn spawn_automation_scheduler(
    service: phoenix_scheduler::automations::AutomationService,
    tick_seconds: u64,
    shutdown: tokio_util::sync::CancellationToken,
) -> Option<tokio::task::JoinHandle<()>> {
    let tick_seconds = tick_seconds.clamp(1, 3600);
    Some(spawn_supervised(
        "automation-scheduler",
        shutdown.clone(),
        move || {
            let service = service.clone();
            let shutdown = shutdown.clone();
            Box::pin(async move {
                let tick = Duration::from_secs(tick_seconds);
                let mut ticker = tokio::time::interval(tick);
                ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                ticker.tick().await;
                loop {
                    tokio::select! {
                        _ = shutdown.cancelled() => break,
                        _ = ticker.tick() => {
                            match service.run_due(chrono::Utc::now()).await {
                                Ok(jobs) if !jobs.is_empty() => {
                                    tracing::info!(count = jobs.len(), "ran due automations");
                                }
                                Ok(_) => {}
                                Err(error) => tracing::warn!(%error, "the automation scheduler tick failed"),
                            }
                        }
                    }
                }
            })
        },
    ))
}

/// The cron scheduler executes `/api/cron/jobs` prompts on their schedule.
///
/// `CronScheduler::run` loops on its own tick and only exits on cancellation —
/// exactly the shape `spawn_supervised` expects: a panic or stall is restarted
/// with backoff, a clean shutdown is not logged as a false restart.
/// Timing and catch-up knobs for the cron scheduler worker.
struct CronSchedulerSettings {
    tick_seconds: u64,
    max_parallel: usize,
    run_timeout_seconds: i64,
    catch_up_missed: bool,
    catch_up_grace_seconds: i64,
}

fn spawn_cron_scheduler(
    store: phoenix_storage_surrealdb::Store,
    cron_repository: std::sync::Arc<dyn phoenix_storage_surrealdb::CronRepository>,
    agent: phoenix_agent::AgentRunner,
    options: CronSchedulerSettings,
    shutdown: tokio_util::sync::CancellationToken,
) -> Option<tokio::task::JoinHandle<()>> {
    let CronSchedulerSettings {
        tick_seconds,
        max_parallel,
        run_timeout_seconds,
        catch_up_missed,
        catch_up_grace_seconds,
    } = options;
    let settings = phoenix_orchestrator::scheduler::SchedulerSettings {
        tick: Duration::from_secs(tick_seconds.clamp(5, 3600)),
        max_concurrency: max_parallel.clamp(1, 32),
        run_timeout: if run_timeout_seconds > 0 {
            Duration::from_secs(run_timeout_seconds as u64)
        } else {
            Duration::from_secs(1800)
        },
        catch_up: catch_up_missed,
        max_catch_up_age: if catch_up_grace_seconds > 0 {
            Duration::from_secs(catch_up_grace_seconds as u64)
        } else {
            Duration::from_secs(3600)
        },
    };
    let scheduler = std::sync::Arc::new(
        phoenix_orchestrator::scheduler::CronScheduler::with_repository(
            store,
            cron_repository,
            std::sync::Arc::new(agent),
            settings,
        ),
    );
    Some(spawn_supervised(
        "cron-scheduler",
        shutdown.clone(),
        move || {
            let scheduler = scheduler.clone();
            let shutdown = shutdown.clone();
            Box::pin(async move { scheduler.run(shutdown).await })
        },
    ))
}

const SCHEDULED_JOB_DETAIL_BYTES: usize = 2_000;

/// Record a claimed occurrence's terminal outcome. A failed write leaves the
/// occurrence in flight (reconciliation later marks it interrupted), so the
/// failure is logged with the job, occurrence, outcome and run id instead of
/// being discarded.
async fn finish_scheduled_occurrence(
    scheduler: &phoenix_scheduler::Scheduler,
    job_id: &str,
    occurrence: &str,
    outcome: &str,
    run_id: Option<&str>,
    detail: &str,
) {
    if let Err(error) = scheduler
        .finish(job_id, occurrence, outcome, run_id, Some(detail))
        .await
    {
        log_scheduled_finish_failure(job_id, occurrence, outcome, run_id, &error);
    }
}

fn log_scheduled_finish_failure(
    job_id: &str,
    occurrence: &str,
    outcome: &str,
    run_id: Option<&str>,
    error: &phoenix_core::PhoenixError,
) {
    tracing::error!(
        job = job_id,
        occurrence,
        outcome,
        run_id = run_id.unwrap_or("none"),
        %error,
        "the scheduled-jobs worker could not record the occurrence outcome; the occurrence stays in flight until reconciliation"
    );
}

fn spawn_scheduled_jobs_worker(
    scheduler: phoenix_scheduler::Scheduler,
    agent: phoenix_agent::AgentRunner,
    store: phoenix_storage_surrealdb::Store,
    workspace: Option<String>,
    timeout_seconds: i64,
    tick_seconds: u64,
    shutdown: tokio_util::sync::CancellationToken,
) -> Option<tokio::task::JoinHandle<()>> {
    let tick_seconds = tick_seconds.clamp(1, 3600);
    let timeout = if timeout_seconds > 0 {
        Duration::from_secs(timeout_seconds as u64)
    } else {
        Duration::from_secs(1800)
    };
    Some(spawn_supervised(
        "scheduled-jobs-worker",
        shutdown.clone(),
        move || {
            let scheduler = scheduler.clone();
            let agent = agent.clone();
            let store = store.clone();
            let workspace = workspace.clone();
            let shutdown = shutdown.clone();
            Box::pin(async move {
                let stale_after_seconds = timeout.as_secs().min((i64::MAX - 30) as u64) as i64 + 30;
                let cutoff = (chrono::Utc::now() - chrono::Duration::seconds(stale_after_seconds))
                    .to_rfc3339();
                if let Err(error) = scheduler
                    .interrupt_stale_runs(
                        &cutoff,
                        "worker stopped before recording an outcome; this occurrence was not replayed",
                    )
                    .await
                {
                    tracing::warn!(%error, "the scheduled-jobs worker could not reconcile stale occurrences");
                }
                let tick = Duration::from_secs(tick_seconds);
                let mut ticker = tokio::time::interval(tick);
                ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                ticker.tick().await;
                loop {
                    tokio::select! {
                        _ = shutdown.cancelled() => break,
                        _ = ticker.tick() => {
                            let claimed = match scheduler.claim_due(chrono::Utc::now()).await {
                                Ok(claimed) => claimed,
                                Err(error) => {
                                    tracing::warn!(%error, "the scheduled-jobs worker could not claim due jobs");
                                    continue;
                                }
                            };
                            for occurrence in claimed {
                                let job = occurrence.job;
                                let owner_id = job.owner_id.as_deref().unwrap_or_else(|| store.owner_id());
                                let job_store = store.scoped_to(owner_id);
                                let job_agent = agent.clone().with_memory_owner(owner_id);
                                let prompt = match scheduler.build_prompt(&job).await {
                                    Ok(prompt) => prompt,
                                    Err(error) => {
                                        let detail =
                                            format!("could not build the job prompt: {error}");
                                        tracing::warn!(job = %job.id, %error, "scheduled job prompt build failed");
                                        finish_scheduled_occurrence(
                                            &scheduler,
                                            &job.id,
                                            &occurrence.instant,
                                            "failed",
                                            None,
                                            &detail,
                                        )
                                        .await;
                                        continue;
                                    }
                                };
                                let thread_id = crate::automation_runtime::deterministic_thread_id(
                                    &format!("scheduled-job: {}", job.id),
                                );
                                if let Err(error) = ensure_scheduled_thread(
                                    &job_store,
                                    thread_id,
                                    &job.name,
                                    workspace.as_deref(),
                                )
                                .await
                                {
                                    tracing::warn!(job = %job.id, %error, "scheduled job thread could not be created");
                                    finish_scheduled_occurrence(
                                        &scheduler,
                                        &job.id,
                                        &occurrence.instant,
                                        "failed",
                                        None,
                                        error.as_str(),
                                    )
                                    .await;
                                    continue;
                                }
                                let turn_cancellation = tokio_util::sync::CancellationToken::new();
                                let mut events = job_agent.execute_turn_stream_cancellable(
                                    thread_id,
                                    prompt,
                                    turn_cancellation.clone(),
                                );
                                let deadline = tokio::time::Instant::now() + timeout;
                                let mut run_id = None;
                                let mut answer = String::new();
                                let outcome = loop {
                                    tokio::select! {
                                        _ = shutdown.cancelled() => {
                                            turn_cancellation.cancel();
                                            break "interrupted";
                                        }
                                        _ = tokio::time::sleep_until(deadline) => {
                                            turn_cancellation.cancel();
                                            break "timed_out";
                                        }
                                        event = events.recv() => match event {
                                            Some(phoenix_agent::AgentStreamEvent::Started { run_id: id }) => run_id = Some(id),
                                            Some(phoenix_agent::AgentStreamEvent::TextDelta { text, .. }) => {
                                                let remaining = SCHEDULED_JOB_DETAIL_BYTES.saturating_sub(answer.len());
                                                if remaining > 0 { answer.push_str(&bounded_text(&text, remaining)); }
                                            }
                                            Some(phoenix_agent::AgentStreamEvent::Completed { run_id: id, .. }) => {
                                                run_id = Some(id);
                                                break "succeeded";
                                            }
                                            Some(phoenix_agent::AgentStreamEvent::Error { message, cancelled }) => {
                                                if cancelled {
                                                    answer = bounded_text(&message, SCHEDULED_JOB_DETAIL_BYTES);
                                                    break "interrupted";
                                                }
                                                answer = bounded_text(&format!("the agent turn failed: {message}"), SCHEDULED_JOB_DETAIL_BYTES);
                                                break "failed";
                                            }
                                            Some(_) => {}
                                            None => {
                                                answer = "the agent event stream ended without a terminal event".into();
                                                break "failed";
                                            }
                                        }
                                    }
                                };
                                let detail = match outcome {
                                    "interrupted" => format!("scheduled turn was cancelled during shutdown; {}", answer),
                                    "timed_out" => format!("scheduled job turn timed out after {} seconds", timeout.as_secs()),
                                    _ if answer.is_empty() => "the agent turn completed without text output".into(),
                                    _ => answer,
                                };
                                if outcome == "succeeded" {
                                    tracing::info!(job = %job.id, "a scheduled job ran");
                                } else {
                                    tracing::warn!(job = %job.id, outcome, "scheduled job turn did not complete successfully");
                                }
                                finish_scheduled_occurrence(
                                    &scheduler,
                                    &job.id,
                                    &occurrence.instant,
                                    outcome,
                                    run_id.as_deref(),
                                    &bounded_text(&detail, SCHEDULED_JOB_DETAIL_BYTES),
                                )
                                .await;
                                if outcome == "interrupted" {
                                    break;
                                }
                            }
                        }
                    }
                }
            })
        },
    ))
}

async fn ensure_scheduled_thread(
    store: &phoenix_storage_surrealdb::Store,
    thread_id: phoenix_core::ThreadId,
    job_name: &str,
    workspace: Option<&str>,
) -> Result<(), String> {
    let existing = store
        .get_thread(thread_id)
        .await
        .map_err(|error| error.to_string())?;
    if existing.is_some() {
        return Ok(());
    }
    store
        .create_thread(
            thread_id,
            Some(&format!("scheduled job: {job_name}")),
            workspace,
        )
        .await
        .map_err(|error| error.to_string())
}

fn bounded_text(text: &str, budget: usize) -> String {
    if text.len() <= budget {
        return text.to_string();
    }
    let mut end = budget;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

fn deterministic_worker_thread_id(seed: &str) -> phoenix_core::ThreadId {
    let mut hash: u64 = 1469598103934665603;
    for byte in seed.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1099511628211);
    }
    let bytes = hash.to_be_bytes();
    let mut raw = [0u8; 16];
    raw[..8].copy_from_slice(&bytes);
    raw[6] = (raw[6] & 0x0f) | 0x50;
    raw[8] = (raw[8] & 0x3f) | 0x80;
    phoenix_core::ThreadId::from_uuid(uuid::Uuid::from_bytes(raw))
}

struct ServerAutonomousTicketExecutor {
    agent: phoenix_agent::AgentRunner,
    conversations: Arc<dyn phoenix_storage_surrealdb::ConversationRepository>,
}

/// Owner-scoped adapter from the host's durable run store to the ticket
/// worker's receipt verifier. The receipt is read from the same `run`/
/// `run_event` rows the agent loop writes; it is never synthesised here.
struct HostRunReceiptStore {
    runs: Arc<dyn phoenix_storage_surrealdb::RunRepository>,
    conversations: Arc<dyn phoenix_storage_surrealdb::ConversationRepository>,
}

#[async_trait::async_trait]
impl phoenix_bot::ticket_worker::DurableRunReceiptStore for HostRunReceiptStore {
    async fn load_receipt(
        &self,
        owner_id: &str,
        run_id: &phoenix_core::RunId,
    ) -> Result<Option<phoenix_bot::ticket_worker::DurableRunReceipt>, String> {
        let runs = self.runs.scoped_to(owner_id);
        let conversations = self.conversations.scoped_to(owner_id);
        let run = runs
            .get_run(*run_id)
            .await
            .map_err(|error| format!("could not read the durable run receipt: {error}"))?;
        let Some(run) = run else {
            return Ok(None);
        };
        let assistant_steps = conversations
            .list_run_messages(&run_id.to_string(), 64)
            .await
            .unwrap_or_default()
            .iter()
            .filter(|message| message.role == "assistant")
            .count() as u32;
        Ok(Some(phoenix_bot::ticket_worker::DurableRunReceipt {
            run_id: *run_id,
            state: run.state.clone(),
            terminal: matches!(run.state.as_str(), "completed" | "failed" | "cancelled"),
            prompt_digest: phoenix_bot::ticket_worker::prompt_digest(&run.input),
            assistant_steps,
        }))
    }
}

#[async_trait::async_trait]
impl phoenix_bot::ticket_worker::TicketExecutor for ServerAutonomousTicketExecutor {
    async fn execute(
        &self,
        ticket: &phoenix_bot::ticket_worker::WorkerTicket,
    ) -> phoenix_bot::ticket_worker::WorkerReport {
        use phoenix_bot::ticket_worker::{WorkerOutcome, WorkerReport};

        let prompt = phoenix_bot::ticket_worker::ticket_execution_prompt(ticket);
        let thread_id = deterministic_worker_thread_id(&format!("kanban:{}", ticket.card_id));
        if self
            .conversations
            .get_thread(thread_id)
            .await
            .ok()
            .flatten()
            .is_none()
        {
            let _ = self
                .conversations
                .create_thread(thread_id, Some(&format!("ticket: {}", ticket.title)), None)
                .await;
        }
        let failed = |reason: String| WorkerReport {
            outcome: WorkerOutcome::Failed,
            summary: reason,
            evidence: ticket.evidence.clone(),
            progress: None,
        };
        match tokio::time::timeout(
            Duration::from_secs(90),
            self.agent.execute_turn(thread_id, &prompt),
        )
        .await
        {
            Ok(Ok(row)) => {
                let text = serde_json::from_str::<serde_json::Value>(&row.parts)
                    .ok()
                    .and_then(|val| {
                        val.as_array()
                            .and_then(|parts| parts.first().cloned())
                            .and_then(|part| {
                                part.get("text").and_then(|t| t.as_str()).map(String::from)
                            })
                    })
                    .unwrap_or_else(|| row.parts.clone());
                if text.trim().is_empty() {
                    return failed("the agent turn produced no textual result".into());
                }
                let Some(run_id) = row.run_id.filter(|id| !id.trim().is_empty()) else {
                    return failed("the agent turn completed without a durable run id".into());
                };
                let mut evidence_val = ticket
                    .evidence
                    .as_deref()
                    .and_then(|e| serde_json::from_str::<serde_json::Value>(e).ok())
                    .unwrap_or_else(|| serde_json::json!({}));
                if let Some(obj) = evidence_val.as_object_mut() {
                    obj.insert("thread_id".into(), serde_json::json!(thread_id.to_string()));
                    obj.insert("run_id".into(), serde_json::json!(run_id));
                }
                WorkerReport {
                    outcome: WorkerOutcome::Ready,
                    summary: text,
                    evidence: serde_json::to_string(&evidence_val)
                        .ok()
                        .or_else(|| ticket.evidence.clone()),
                    progress: None,
                }
            }
            Ok(Err(error)) => failed(format!("the agent turn failed: {error}")),
            Err(_) => failed("the agent turn timed out after 90 seconds".into()),
        }
    }
}

fn spawn_proactive_ticket_worker(
    kanban_service: Arc<phoenix_kanban::KanbanService>,
    proactive_engine: Option<Arc<phoenix_proactive::ProactiveEngine>>,
    agent: phoenix_agent::AgentRunner,
    conversations: Arc<dyn phoenix_storage_surrealdb::ConversationRepository>,
    runs: Arc<dyn phoenix_storage_surrealdb::RunRepository>,
    shutdown: tokio_util::sync::CancellationToken,
) -> Option<tokio::task::JoinHandle<()>> {
    Some(spawn_supervised(
        "proactive-ticket-worker",
        shutdown.clone(),
        move || {
            let kanban = kanban_service.clone();
            let engine = proactive_engine.clone();
            let agent = agent.clone();
            let conversations = conversations.clone();
            let runs = runs.clone();
            let shutdown = shutdown.clone();
            Box::pin(async move {
                let executor = Arc::new(ServerAutonomousTicketExecutor {
                    agent,
                    conversations: conversations.clone(),
                });
                let verifier = phoenix_bot::ticket_worker::DurableReceiptTicketReportVerifier::new(
                    phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
                    Arc::new(HostRunReceiptStore {
                        runs,
                        conversations,
                    }),
                );
                let worker = phoenix_bot::ticket_worker::TicketWorker::new(
                    kanban,
                    phoenix_bot::ticket_worker::TicketWorkerConfig {
                        board_id: "default".into(),
                        bot_name: "phoenix.bot.worker".into(),
                        poll_seconds: 15,
                        claim_unassigned: true,
                        proactive_only: true,
                    },
                    executor,
                    engine,
                )
                .with_report_verifier(Arc::new(verifier));
                let mut ticker = tokio::time::interval(Duration::from_secs(15));
                ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                ticker.tick().await;
                loop {
                    tokio::select! {
                        _ = shutdown.cancelled() => break,
                        _ = ticker.tick() => {
                            if let Err(error) = worker.work_next().await {
                                tracing::warn!(%error, "proactive ticket worker iteration failed");
                            }
                        }
                    }
                }
            })
        },
    ))
}

fn spawn_capability_ledger_worker(
    ledger: Arc<dyn phoenix_storage_surrealdb::CapabilityLedger>,
    agent: phoenix_agent::AgentRunner,
    conversations: Arc<dyn phoenix_storage_surrealdb::ConversationRepository>,
    groups: Arc<dyn phoenix_storage_surrealdb::GroupGraphRepository>,
    bots: Arc<dyn phoenix_storage_surrealdb::BotRepository>,
    replies: Arc<dyn phoenix_messages::MessagesPluginRepository>,
    turn_timeout: Duration,
    shutdown: tokio_util::sync::CancellationToken,
) {
    spawn_supervised("capability-ledger-worker", shutdown.clone(), move || {
        let ledger = ledger.scoped_to(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
        let agent = agent.clone();
        let conversations = conversations.clone();
        let groups = groups.clone();
        let bots = bots.clone();
        let replies = replies.clone();
        let shutdown = shutdown.clone();
        Box::pin(async move {
            let turn_deps = GroupTurnDeps {
                owner: phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE.to_string(),
                groups,
                bots,
                replies,
                agent: agent.clone(),
                conversations: conversations.clone(),
                timeout: turn_timeout,
            };
            let collections = [
                "background_job",
                "mission",
                "group_run",
                "project_perpetual",
                "arena_run",
                "multimodal_request",
                "evolution_candidate",
            ];
            let mut ticker = tokio::time::interval(Duration::from_secs(20));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            ticker.tick().await;
            loop {
                tokio::select! {
                    _ = shutdown.cancelled() => break,
                    _ = ticker.tick() => {
                        for collection in &collections {
                            let Ok(queued) = ledger.list(collection, Some("queued"), 10).await else {
                                continue;
                            };
                            for record in queued {
                                // Group bot turns are plugin work: the plugin
                                // decides, this runner executes and settles
                                // the record. A malformed turn is settled as
                                // failed and never executed as generic work.
                                if *collection == phoenix_groupchat::GROUP_RUN_COLLECTION
                                    && handle_group_bot_turn(&turn_deps, &ledger, &record).await
                                {
                                    continue;
                                }
                                let title = record
                                    .body
                                    .get("title")
                                    .or_else(|| record.body.get("name"))
                                    .or_else(|| record.body.get("prompt"))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or(&record.record_id)
                                    .to_string();
                                let prompt = format!(
                                    "Execute capability ledger work item in collection '{collection}' (id: {}).\nPayload:\n{}",
                                    record.record_id,
                                    record.body
                                );
                                let thread_id = deterministic_worker_thread_id(&format!(
                                    "ledger:{collection}:{}",
                                    record.record_id
                                ));
                                if conversations.get_thread(thread_id).await.ok().flatten().is_none() {
                                    let _ = conversations
                                        .create_thread(thread_id, Some(&format!("{collection}: {title}")), None)
                                        .await;
                                }
                                let outcome = match tokio::time::timeout(
                                    Duration::from_secs(60),
                                    agent.execute_turn(thread_id, &prompt),
                                )
                                .await
                                {
                                    Ok(Ok(row)) => {
                                        let text = serde_json::from_str::<serde_json::Value>(&row.parts)
                                            .ok()
                                            .and_then(|val| {
                                                val.as_array()
                                                    .and_then(|parts| parts.first().cloned())
                                                    .and_then(|part| part.get("text").and_then(|t| t.as_str()).map(String::from))
                                            })
                                            .unwrap_or_else(|| row.parts.clone());
                                        match row.run_id.filter(|id| !id.trim().is_empty()) {
                                            Some(run_id) if !text.trim().is_empty() => {
                                                serde_json::json!({
                                                    "state": "completed",
                                                    "summary": text,
                                                    "run_id": run_id,
                                                })
                                            }
                                            Some(_) => serde_json::json!({
                                                "state": "blocked",
                                                "reason": "the agent turn produced no textual result",
                                            }),
                                            None => serde_json::json!({
                                                "state": "blocked",
                                                "reason": "the agent turn completed without a durable run id",
                                            }),
                                        }
                                    }
                                    Ok(Err(error)) => serde_json::json!({
                                        "state": "failed",
                                        "reason": format!("the agent turn failed: {error}"),
                                    }),
                                    Err(_) => serde_json::json!({
                                        "state": "failed",
                                        "reason": "the agent turn timed out after 60 seconds",
                                    }),
                                };
                                let state = outcome
                                    .get("state")
                                    .and_then(serde_json::Value::as_str)
                                    .unwrap_or("failed")
                                    .to_string();
                                let mut updated_body = record.body.clone();
                                if let Some(obj) = updated_body.as_object_mut() {
                                    obj.insert("executor".into(), serde_json::json!("phoenix.agent"));
                                    obj.insert("state_only".into(), serde_json::json!(false));
                                    for (key, value) in outcome
                                        .as_object()
                                        .expect("the outcome is always a JSON object")
                                    {
                                        obj.insert(key.clone(), value.clone());
                                    }
                                    if state == "completed" {
                                        obj.insert("completed_at".into(), serde_json::json!(chrono::Utc::now().to_rfc3339()));
                                    }
                                }
                                let _ = ledger
                                    .put_and_append_event(
                                        collection,
                                        &record.record_id,
                                        &state,
                                        updated_body,
                                        Some(record.version),
                                        &state,
                                        serde_json::json!({
                                            "executor": "phoenix.agent",
                                            "outcome": outcome,
                                        }),
                                    )
                                    .await;
                            }
                        }
                    }
                }
            }
        })
    });
}

/// Whether a room may dispatch bot work.
///
/// Keep in sync with `room_is_active` in
/// `phoenix-api-collaboration/src/collaboration/groups.rs`: only the literal
/// `active` state is active. Paused, archived and any state this build does
/// not know are conservatively refused; an unknown state is never read as
/// active, and the raw value is reported in the notice.
fn room_is_active(room: &phoenix_storage_surrealdb::GroupRow) -> bool {
    room.archived_at.is_none() && room_state_is_active(&room.state)
}

fn room_state_is_active(state: &str) -> bool {
    state.trim().eq_ignore_ascii_case("active")
}

/// Human label for a non-active room; an unknown state is reported raw.
fn room_state_label(state: &str) -> String {
    let raw = state.trim();
    match raw.to_ascii_lowercase().as_str() {
        "paused" => "paused".into(),
        "archived" => "archived".into(),
        "" => "not active (no state recorded)".into(),
        _ => format!("not active (state: {raw})"),
    }
}

/// Concrete dependencies one queued group bot turn needs. The decision rules
/// themselves live in `phoenix_groupchat::bot_turns`.
struct GroupTurnDeps {
    owner: String,
    groups: Arc<dyn phoenix_storage_surrealdb::GroupGraphRepository>,
    bots: Arc<dyn phoenix_storage_surrealdb::BotRepository>,
    replies: Arc<dyn phoenix_messages::MessagesPluginRepository>,
    agent: phoenix_agent::AgentRunner,
    conversations: Arc<dyn phoenix_storage_surrealdb::ConversationRepository>,
    timeout: Duration,
}

/// Execute a queued group bot turn.
///
/// Returns true when the record belonged to the bot-turn path and was settled
/// here; false leaves an ordinary `group_run` to the generic runner.
async fn handle_group_bot_turn(
    deps: &GroupTurnDeps,
    ledger: &Arc<dyn phoenix_storage_surrealdb::CapabilityLedger>,
    record: &phoenix_storage_surrealdb::capability_ledger::LedgerRecord,
) -> bool {
    let turn = match phoenix_groupchat::BotTurn::from_body(&record.body) {
        Ok(Some(turn)) => turn,
        Ok(None) => return false,
        Err(error) => {
            reject_group_bot_turn(ledger, record, &error).await;
            return true;
        }
    };
    execute_group_bot_turn(deps, ledger, record, &turn).await;
    true
}

/// Settle a malformed bot-turn record as failed instead of letting the generic
/// runner execute a half-written payload.
async fn reject_group_bot_turn(
    ledger: &Arc<dyn phoenix_storage_surrealdb::CapabilityLedger>,
    record: &phoenix_storage_surrealdb::capability_ledger::LedgerRecord,
    error: &str,
) {
    let mut body = record.body.clone();
    if let Some(object) = body.as_object_mut() {
        object.insert("rejected".into(), serde_json::json!(error));
    }
    if let Err(put_error) = ledger
        .put_and_append_event(
            phoenix_groupchat::GROUP_RUN_COLLECTION,
            &record.record_id,
            "failed",
            body,
            Some(record.version),
            "group_bot_turn_rejected",
            serde_json::json!({ "error": error }),
        )
        .await
    {
        tracing::warn!(%put_error, record = %record.record_id, "could not settle a malformed group bot turn");
    }
}

async fn execute_group_bot_turn(
    deps: &GroupTurnDeps,
    ledger: &Arc<dyn phoenix_storage_surrealdb::CapabilityLedger>,
    record: &phoenix_storage_surrealdb::capability_ledger::LedgerRecord,
    turn: &phoenix_groupchat::BotTurn,
) {
    let canonical =
        phoenix_messages::BotReplyAdmission::new(&turn.group_id, &turn.message_id, &turn.bot);
    if let Err(error) = turn.validate_admission_key(&canonical.ledger_key()) {
        settle_group_bot_turn(
            ledger,
            record,
            phoenix_groupchat::BotTurnOutcome::Failed { reason: error },
        )
        .await;
        return;
    }
    let claimed = match ledger
        .put(
            phoenix_groupchat::GROUP_RUN_COLLECTION,
            &record.record_id,
            "running",
            record.body.clone(),
            Some(record.version),
        )
        .await
    {
        Ok(claimed) => claimed,
        Err(error) => {
            tracing::debug!(%error, record = %record.record_id, "another worker already claimed the group bot turn");
            return;
        }
    };
    let room = match deps
        .groups
        .get_group_by_name_for_owner(&turn.group_name, &deps.owner)
        .await
    {
        Ok(Some(room)) if room.id == turn.group_id => room,
        Ok(Some(_)) => {
            fail_group_bot_turn(
                deps,
                ledger,
                &claimed,
                None,
                None,
                &turn.bot,
                "the room id does not match the queued turn".into(),
            )
            .await;
            return;
        }
        Ok(None) => {
            fail_group_bot_turn(
                deps,
                ledger,
                &claimed,
                None,
                None,
                &turn.bot,
                "the room no longer exists".into(),
            )
            .await;
            return;
        }
        Err(error) => {
            fail_group_bot_turn(
                deps,
                ledger,
                &claimed,
                None,
                None,
                &turn.bot,
                format!("could not read the room: {error}"),
            )
            .await;
            return;
        }
    };
    let source = match deps
        .groups
        .get_group_message_for_owner(&turn.message_id, &deps.owner, None)
        .await
    {
        Ok(Some(message)) if message.group_id == room.id => message,
        Ok(Some(_)) => {
            fail_group_bot_turn(
                deps,
                ledger,
                &claimed,
                Some(&room),
                None,
                &turn.bot,
                "the source message belongs to another room".into(),
            )
            .await;
            return;
        }
        Ok(None) => {
            fail_group_bot_turn(
                deps,
                ledger,
                &claimed,
                Some(&room),
                None,
                &turn.bot,
                "the source message no longer exists".into(),
            )
            .await;
            return;
        }
        Err(error) => {
            fail_group_bot_turn(
                deps,
                ledger,
                &claimed,
                Some(&room),
                None,
                &turn.bot,
                format!("could not read the source message: {error}"),
            )
            .await;
            return;
        }
    };
    run_claimed_group_bot_turn(deps, ledger, &claimed, &room, &source, turn).await;
}

async fn run_claimed_group_bot_turn(
    deps: &GroupTurnDeps,
    ledger: &Arc<dyn phoenix_storage_surrealdb::CapabilityLedger>,
    claimed: &phoenix_storage_surrealdb::capability_ledger::LedgerRecord,
    room: &phoenix_storage_surrealdb::GroupRow,
    source: &phoenix_storage_surrealdb::GroupMessageRow,
    turn: &phoenix_groupchat::BotTurn,
) {
    // The room decides before the bot does: a paused or archived room takes no
    // work even for an eligible bot. One deterministic notice says so, and the
    // turn is settled instead of staying queued forever.
    if !room_is_active(room) {
        post_room_pause_notice(deps, room, source).await;
        settle_group_bot_turn(
            ledger,
            claimed,
            phoenix_groupchat::BotTurnOutcome::Skipped {
                reason: format!("the room is {}", room_state_label(&room.state)),
            },
        )
        .await;
        return;
    }
    let members = match deps.groups.list_group_members(&room.id).await {
        Ok(members) => members,
        Err(error) => {
            fail_group_bot_turn(
                deps,
                ledger,
                claimed,
                Some(room),
                Some(source),
                &turn.bot,
                format!("could not read the room members: {error}"),
            )
            .await;
            return;
        }
    };
    let active = members
        .iter()
        .filter(|member| member.state == "active")
        .map(|member| member.bot_name.clone())
        .collect::<Vec<_>>();
    let plan =
        phoenix_groupchat::plan_bot_turns(&room.policy, &source.from_bot, &source.content, &active);
    if !plan
        .targets
        .iter()
        .any(|target| target.eq_ignore_ascii_case(&turn.bot))
    {
        settle_group_bot_turn(
            ledger,
            claimed,
            phoenix_groupchat::BotTurnOutcome::Skipped {
                reason: plan.skip_reason(&turn.bot),
            },
        )
        .await;
        return;
    }
    let bot = match deps.bots.get_bot_by_name(&turn.bot).await {
        Ok(Some(bot)) => bot,
        Ok(None) => {
            fail_group_bot_turn(
                deps,
                ledger,
                claimed,
                Some(room),
                Some(source),
                &turn.bot,
                "the bot is not registered".into(),
            )
            .await;
            return;
        }
        Err(error) => {
            fail_group_bot_turn(
                deps,
                ledger,
                claimed,
                Some(room),
                Some(source),
                &turn.bot,
                format!("could not read the bot profile: {error}"),
            )
            .await;
            return;
        }
    };
    if let phoenix_groupchat::BotTurnEligibility::Skipped { reason } =
        phoenix_groupchat::bot_turn_eligibility(
            &bot.state,
            bot.paused_reason.as_deref(),
            bot.archived_at.as_deref(),
        )
    {
        settle_group_bot_turn(
            ledger,
            claimed,
            phoenix_groupchat::BotTurnOutcome::Skipped { reason },
        )
        .await;
        return;
    }
    let runner = match deps.agent.specialize_for_bot(&bot) {
        Ok(runner) => runner,
        Err(error) => {
            fail_group_bot_turn(
                deps,
                ledger,
                claimed,
                Some(room),
                Some(source),
                &turn.bot,
                format!("the bot runner could not be prepared: {error}"),
            )
            .await;
            return;
        }
    };
    let thread_id = deterministic_worker_thread_id(&format!("group-room:{}:{}", room.id, turn.bot));
    match deps.conversations.get_thread(thread_id).await {
        Ok(Some(_)) => {}
        Ok(None) => {
            if let Err(error) = deps
                .conversations
                .create_thread(
                    thread_id,
                    Some(&format!("#{}: @{}", room.name, turn.bot)),
                    None,
                )
                .await
            {
                fail_group_bot_turn(
                    deps,
                    ledger,
                    claimed,
                    Some(room),
                    Some(source),
                    &turn.bot,
                    format!("could not create the bot room thread: {error}"),
                )
                .await;
                return;
            }
        }
        Err(error) => {
            fail_group_bot_turn(
                deps,
                ledger,
                claimed,
                Some(room),
                Some(source),
                &turn.bot,
                format!("could not read the bot room thread: {error}"),
            )
            .await;
            return;
        }
    }
    let prompt = turn.prompt(&room.name, &source.from_bot, &source.content);
    let executed =
        match tokio::time::timeout(deps.timeout, runner.execute_turn(thread_id, &prompt)).await {
            Ok(Ok(row)) => {
                let text = assistant_text(&row);
                match row.run_id.filter(|run_id| !run_id.trim().is_empty()) {
                    Some(run_id) if !text.trim().is_empty() => Ok((run_id, text)),
                    Some(_) => Err("the agent turn produced no textual result".to_string()),
                    None => Err("the agent turn completed without a durable run id".to_string()),
                }
            }
            Ok(Err(error)) => Err(format!("the agent turn failed: {error}")),
            Err(_) => Err(format!(
                "the agent turn timed out after {} seconds",
                deps.timeout.as_secs()
            )),
        };
    let (run_id, text) = match executed {
        Ok(answer) => answer,
        Err(reason) => {
            fail_group_bot_turn(
                deps,
                ledger,
                claimed,
                Some(room),
                Some(source),
                &turn.bot,
                reason,
            )
            .await;
            return;
        }
    };
    let reply = phoenix_messages::ChatMessage::new("pending", &turn.bot, &text, "bot_reply")
        .in_room(&room.name)
        .with_reply_to(&turn.message_id);
    match deps
        .replies
        .admit_room_bot_reply(&room.name, &turn.message_id, &turn.bot, reply)
        .await
    {
        Ok(Some(reply)) => {
            tracing::info!(
                room = %room.name,
                bot = %turn.bot,
                run_id = %run_id,
                reply = %reply.id,
                "group bot turn answered the room"
            );
            settle_group_bot_turn(
                ledger,
                claimed,
                phoenix_groupchat::BotTurnOutcome::Completed {
                    reply_id: Some(reply.id),
                    run_id: Some(run_id),
                    summary: bounded_text(&text, 2_000),
                },
            )
            .await;
        }
        Ok(None) => {
            tracing::info!(
                room = %room.name,
                bot = %turn.bot,
                run_id = %run_id,
                "group bot turn reply was already admitted"
            );
            settle_group_bot_turn(
                ledger,
                claimed,
                phoenix_groupchat::BotTurnOutcome::Completed {
                    reply_id: None,
                    run_id: Some(run_id),
                    summary: "a reply for this mention was already admitted".into(),
                },
            )
            .await;
        }
        Err(error) => {
            fail_group_bot_turn(
                deps,
                ledger,
                claimed,
                Some(room),
                Some(source),
                &turn.bot,
                format!("could not persist the reply: {error}"),
            )
            .await;
        }
    }
}

/// Record a terminal failure on the turn and show it in the room. The notice
/// id is derived from the reply admission, so a replayed notice upserts the
/// same row instead of stacking duplicates.
async fn fail_group_bot_turn(
    deps: &GroupTurnDeps,
    ledger: &Arc<dyn phoenix_storage_surrealdb::CapabilityLedger>,
    claimed: &phoenix_storage_surrealdb::capability_ledger::LedgerRecord,
    room: Option<&phoenix_storage_surrealdb::GroupRow>,
    source: Option<&phoenix_storage_surrealdb::GroupMessageRow>,
    bot: &str,
    reason: String,
) {
    tracing::warn!(room = ?room.map(|room| room.id.as_str()), bot, reason = %reason, "group bot turn failed");
    if let Some(room) = room {
        post_group_turn_notice(deps, room, source, bot, &reason).await;
    }
    settle_group_bot_turn(
        ledger,
        claimed,
        phoenix_groupchat::BotTurnOutcome::Failed { reason },
    )
    .await;
}

async fn post_group_turn_notice(
    deps: &GroupTurnDeps,
    room: &phoenix_storage_surrealdb::GroupRow,
    source: Option<&phoenix_storage_surrealdb::GroupMessageRow>,
    bot: &str,
    reason: &str,
) {
    let source_id = source
        .map(|message| message.id.as_str())
        .unwrap_or("unknown");
    let admission = phoenix_messages::BotReplyAdmission::new(&room.id, source_id, bot);
    let reason = bounded_text(reason, 1_000);
    let notice = phoenix_storage_surrealdb::GroupMessageRow {
        id: format!("bot-turn-failed-{}", admission.reply_id()),
        group_id: room.id.clone(),
        from_bot: "system".into(),
        to_bot: source.map(|message| message.from_bot.clone()),
        kind: "bot_turn_failed".into(),
        content: format!("@{bot} could not answer: {reason}"),
        payload: serde_json::json!({ "bot": bot, "reason": reason }).to_string(),
        correlation_id: source.and_then(|message| message.correlation_id.clone()),
        reply_to: source.map(|message| message.id.clone()),
        status: "unread".into(),
        pinned: false,
        read_at: None,
        acked_at: None,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    if let Err(error) = deps.groups.insert_group_message(&notice).await {
        tracing::warn!(%error, room = %room.id, bot, "could not post the group bot turn failure");
        return;
    }
    if let Err(error) = deps
        .groups
        .append_group_event(&phoenix_storage_surrealdb::GroupEventRow {
            id: format!("gevt_{}", uuid::Uuid::now_v7().simple()),
            group_id: room.id.clone(),
            seq: 0,
            kind: "bot_turn.failed".into(),
            actor: Some("system".into()),
            message: Some(reason),
            payload: serde_json::json!({
                "bot": bot,
                "reply_to": source.map(|message| message.id.clone()),
            })
            .to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
        })
        .await
    {
        tracing::warn!(%error, room = %room.id, "could not append the group bot turn failure event");
    }
}

/// One honest pause notice for a refused room dispatch.
///
/// The id is derived from the source message, so every refused turn of that
/// message upserts the same row: one notice, never a stack.
async fn post_room_pause_notice(
    deps: &GroupTurnDeps,
    room: &phoenix_storage_surrealdb::GroupRow,
    source: &phoenix_storage_surrealdb::GroupMessageRow,
) {
    let state = if room.archived_at.is_some() {
        "archived"
    } else {
        room.state.as_str()
    };
    let notice = phoenix_storage_surrealdb::GroupMessageRow {
        id: format!("notice-paused-{}", source.id),
        group_id: room.id.clone(),
        from_bot: "system".into(),
        to_bot: Some(source.from_bot.clone()),
        kind: "system_notice".into(),
        content: format!(
            "No bot work will run in #{}: the room is {}.",
            room.name,
            room_state_label(state)
        ),
        payload: serde_json::json!({ "system": true, "room_state": state }).to_string(),
        correlation_id: source.correlation_id.clone(),
        reply_to: Some(source.id.clone()),
        status: "unread".into(),
        pinned: false,
        read_at: None,
        acked_at: None,
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    if let Err(error) = deps.groups.insert_group_message(&notice).await {
        tracing::warn!(%error, room = %room.id, "could not post the room pause notice");
    }
}

/// Terminal ledger write. The record is claimed, so `record.version` is the
/// version this worker owns; a failed write is logged, never retried here.
async fn settle_group_bot_turn(
    ledger: &Arc<dyn phoenix_storage_surrealdb::CapabilityLedger>,
    record: &phoenix_storage_surrealdb::capability_ledger::LedgerRecord,
    outcome: phoenix_groupchat::BotTurnOutcome,
) {
    let state = outcome.state();
    let outcome_json = outcome.as_json();
    let mut body = record.body.clone();
    if let Some(object) = body.as_object_mut() {
        object.insert("outcome".into(), outcome_json.clone());
        object.insert(
            "finished_at".into(),
            serde_json::json!(chrono::Utc::now().to_rfc3339()),
        );
    }
    if let Err(error) = ledger
        .put_and_append_event(
            phoenix_groupchat::GROUP_RUN_COLLECTION,
            &record.record_id,
            state,
            body,
            Some(record.version),
            "group_bot_turn_finished",
            outcome_json,
        )
        .await
    {
        tracing::warn!(%error, record = %record.record_id, "could not record the group bot turn outcome");
    }
}

/// The textual answer of an agent turn, falling back to the raw parts payload.
fn assistant_text(row: &phoenix_storage_surrealdb::MessageRow) -> String {
    serde_json::from_str::<serde_json::Value>(&row.parts)
        .ok()
        .and_then(|value| {
            value
                .as_array()
                .and_then(|parts| parts.first())
                .and_then(|part| part.get("text"))
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| row.parts.clone())
}

fn spawn_memory_maintenance(
    config: &Config,
    consolidation: phoenix_memory::ConsolidationService,
    shutdown: tokio_util::sync::CancellationToken,
) {
    if !config.memory.consolidation_enabled {
        return;
    }
    let interval = Duration::from_secs(
        config
            .memory
            .consolidation_interval_hours
            .clamp(1, 24 * 365)
            * 3600,
    );
    let scope = config.memory.scope_name();
    let consolidation = consolidation.clone();
    spawn_supervised("memory-maintenance", shutdown.clone(), move || {
        let consolidation = consolidation.clone();
        let scope = scope.clone();
        let shutdown = shutdown.clone();
        Box::pin(async move {
            let mut ticker = tokio::time::interval(interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            ticker.tick().await;
            loop {
                tokio::select! {
                    _ = shutdown.cancelled() => break,
                    _ = ticker.tick() => {
                        match consolidation.consolidate(&scope).await {
                            Ok(report) => tracing::info!(
                                scope=%scope,
                                expired=report.expired,
                                deduplicated=report.deduplicated,
                                promoted=report.promoted.len(),
                                conflicts=report.conflicts.len(),
                                trimmed=report.trimmed,
                                "memory maintenance pass finished"
                            ),
                            Err(error) => tracing::warn!(%error, scope=%scope, "memory maintenance pass failed"),
                        }
                    }
                }
            }
        })
    });
}

fn spawn_memory_lifecycle(
    config: &Config,
    repository: std::sync::Arc<dyn phoenix_storage_surrealdb::MemoryRepository>,
    proactive_repo: Option<
        std::sync::Arc<dyn phoenix_storage_surrealdb::ProactiveCandidateRepository>,
    >,
    shutdown: tokio_util::sync::CancellationToken,
) {
    if !config.memory.consolidation_enabled {
        return;
    }
    let interval = Duration::from_secs(
        config
            .memory
            .consolidation_interval_hours
            .clamp(1, 24 * 365)
            * 3600,
    );
    let workspace = config.memory.scope_name();
    let owners = if config.memory.maintenance_owners.is_empty() {
        vec![phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE.to_string()]
    } else {
        config.memory.maintenance_owners.clone()
    };
    spawn_supervised("memory-substrate-lifecycle", shutdown.clone(), move || {
        let repository = repository.clone();
        let proactive_repo = proactive_repo.clone();
        let workspace = workspace.clone();
        let owners = owners.clone();
        let shutdown = shutdown.clone();
        Box::pin(async move {
            let mut ticker = tokio::time::interval(interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let mut reactive_ticker = tokio::time::interval(Duration::from_secs(60));
            reactive_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            ticker.tick().await;
            reactive_ticker.tick().await;
            loop {
                let is_reactive = tokio::select! {
                    _ = shutdown.cancelled() => break,
                    _ = ticker.tick() => false,
                    _ = reactive_ticker.tick() => true,
                };
                for owner in &owners {
                    let owner = owner.trim();
                    if owner.is_empty() {
                        continue;
                    }
                    let scoped = repository.clone().scoped_to(owner);
                    if is_reactive {
                        let triggered =
                            phoenix_memory::lifecycle_jobs::runner::should_trigger_reactive_pass(
                                scoped.clone(),
                                owner,
                                &workspace,
                                5,
                            )
                            .await
                            .unwrap_or(false);
                        if !triggered {
                            continue;
                        }
                    }
                    let synth =
                        phoenix_memory::lifecycle_jobs::runner::GroundedExtractiveSynthesizer;
                    match phoenix_memory::lifecycle_jobs::runner::run_owner_pass_with_synthesizer(
                        scoped.clone(),
                        owner,
                        &workspace,
                        Some(&synth),
                    )
                    .await
                    {
                        Ok(report) => {
                            if let (Some(proactive), Some(substrate)) =
                                (proactive_repo.as_ref(), scoped.memory_substrate())
                            {
                                for id in &report.dispatched_intention_ids {
                                    if let Ok(Some(rec)) = substrate.get_record(owner, id).await {
                                        let input =
                                            phoenix_storage_surrealdb::ProactiveCandidateInput {
                                                owner_id: owner.to_string(),
                                                dedup_key: format!("prospective:{id}"),
                                                source: "memory.prospective".into(),
                                                source_event_id: Some(id.clone()),
                                                title: phoenix_memory::truncate_utf8(
                                                    &rec.content,
                                                    100,
                                                )
                                                .to_string(),
                                                summary: rec
                                                    .summary
                                                    .unwrap_or_else(|| rec.content.clone()),
                                                evidence: serde_json::json!({
                                                    "record_id": id,
                                                    "about": rec.about,
                                                    "trigger_when": rec.trigger_when,
                                                }),
                                                confidence: rec.confidence.clamp(0.0, 1.0),
                                                urgency: rec.salience.clamp(0.0, 1.0),
                                                impact: rec.trust.clamp(0.0, 1.0),
                                                risk: 0.2,
                                                goal_id: None,
                                                expires_at: rec.valid_until,
                                            };
                                        let _ = proactive.upsert(&input).await;
                                    }
                                }
                            }
                            tracing::info!(
                                workspace = %workspace,
                                owner = %owner,
                                reactive = is_reactive,
                                merged = report.dream.duplicates_merged,
                                forgotten = report.forgetting.forgotten,
                                summaries_rebuilt = report.dream.summaries_rebuilt,
                                beliefs = report.consolidation.beliefs_written,
                                elaborated = report.elaborated_records,
                                reflection_candidates = report.reflection_candidates,
                                reflections_committed = report.reflections_committed,
                                due_intentions = report.due_intentions,
                                dispatched_intentions = report.dispatched_intention_ids.len(),
                                open_uncertainties = report.open_uncertainties,
                                watermark_saved = report.watermark_saved,
                                "substrate memory lifecycle pass completed"
                            );
                        }
                        Err(error) => {
                            tracing::warn!(%error, workspace = %workspace, owner = %owner, "substrate memory lifecycle pass failed")
                        }
                    }
                }
            }
        })
    });
}

fn spawn_proactive_signal_worker(
    repository: Arc<dyn phoenix_storage_surrealdb::ProactiveCandidateRepository>,
    kanban_service: Arc<phoenix_kanban::KanbanService>,
    watch_board_ids: Vec<String>,
    owner_id: String,
    shutdown: tokio_util::sync::CancellationToken,
) {
    if watch_board_ids.is_empty() {
        tracing::warn!(
            plugin = phoenix_proactive::ProactivePlugin::ID,
            "watch_board_ids is empty, so no Kanban board is watched; blocked-card harvesting stays idle instead of assuming a default board"
        );
    }
    spawn_supervised("proactive-signal-inbox", shutdown.clone(), move || {
        let repository = repository.clone();
        let kanban = kanban_service.clone();
        let watch_board_ids = watch_board_ids.clone();
        let owner_id = owner_id.clone();
        let shutdown = shutdown.clone();
        Box::pin(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(30));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            ticker.tick().await;
            loop {
                tokio::select! {
                    _ = shutdown.cancelled() => break,
                    _ = ticker.tick() => {
                        // The sweep is reconciliation only: queued signals are
                        // processed inside the proactive plugin, and every
                        // deduplication below is owned by the repository.
                        match repository.reconcile_candidates().await {
                            Ok(report) if report.expired > 0 || report.unsnoozed > 0 => tracing::info!(expired=report.expired, unsnoozed=report.unsnoozed, "reconciled proactive candidates"),
                            Ok(_) => {},
                            Err(error) => tracing::warn!(%error, "proactive candidate reconciliation failed"),
                        }
                        for board_id in &watch_board_ids {
                            let cards = match kanban.list_cards(board_id, Some("blocked"), None).await {
                                Ok(cards) => cards,
                                Err(error) => {
                                    tracing::warn!(%error, board = %board_id, "blocked Kanban cards could not be listed");
                                    continue;
                                }
                            };
                            for card in cards {
                                let input = phoenix_storage_surrealdb::ProactiveCandidateInput {
                                    owner_id: owner_id.clone(),
                                    dedup_key: format!("kanban:blocked:{}", card.id),
                                    source: "phoenix_kanban".into(),
                                    source_event_id: Some(format!("blocked-card:{}", card.id)),
                                    title: phoenix_memory::truncate_utf8(
                                        if card.title.trim().is_empty() {
                                            "Blocked Kanban card"
                                        } else {
                                            card.title.trim()
                                        },
                                        240,
                                    )
                                    .to_string(),
                                    summary: phoenix_memory::truncate_utf8(
                                        &card
                                            .description
                                            .clone()
                                            .unwrap_or_else(|| "Card is blocked and requires review".into()),
                                        4000,
                                    )
                                    .to_string(),
                                    evidence: serde_json::json!([{
                                        "kind": "blocked_kanban_card",
                                        "trust": "untrusted_evidence",
                                        "card_id": card.id.clone(),
                                        "board_id": board_id,
                                        "project_id": card.project_id.clone(),
                                        "blocked_reason": card.blocked_reason.clone(),
                                    }]),
                                    confidence: 0.85,
                                    urgency: 0.6,
                                    impact: 0.5,
                                    risk: 0.1,
                                    goal_id: None,
                                    expires_at: None,
                                };
                                if let Err(error) = repository.enqueue_signal(&input).await {
                                    tracing::warn!(%error, card = %card.id, board = %board_id, "blocked Kanban card could not be enqueued as a proactive signal");
                                }
                            }
                        }
                    }
                }
            }
        })
    });
}

fn spawn_memory_sentinel(
    config: &Config,
    sentinel: phoenix_memory::Sentinel,
    shutdown: tokio_util::sync::CancellationToken,
) {
    if !config.memory.consolidation_enabled {
        return;
    }
    let interval = Duration::from_secs(
        config
            .memory
            .consolidation_interval_hours
            .clamp(1, 24 * 365)
            * 3600,
    );
    let scope = config.memory.scope_name();
    let sentinel = std::sync::Arc::new(sentinel);
    spawn_supervised("memory-sentinel", shutdown.clone(), move || {
        let sentinel = sentinel.clone();
        let scope = scope.clone();
        let shutdown = shutdown.clone();
        Box::pin(async move {
            let mut ticker = tokio::time::interval(interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            ticker.tick().await;
            loop {
                tokio::select! {
                    _ = shutdown.cancelled() => break,
                    _ = ticker.tick() => {
                        match sentinel.repair(&scope).await {
                            Ok(report) if !report.is_clean() => {
                                tracing::info!(scope=%scope, "{}", report.summary());
                            }
                            Ok(_) => {}
                            Err(error) => {
                                tracing::warn!(%error, scope=%scope, "the memory sentinel pass failed");
                            }
                        }
                    }
                }
            }
        })
    });
}

fn spawn_skill_curator(config: &Config, shutdown: tokio_util::sync::CancellationToken) {
    if !config.learning.curator_enabled {
        return;
    }
    let interval = Duration::from_secs(config.learning.curator_interval_hours.clamp(1, 720) * 3600);
    let stale_days = config.learning.curator_stale_after_days.clamp(1, 3650);
    let mut roots = phoenix_skills::default_skill_dirs(None)
        .into_iter()
        .take(1)
        .collect::<Vec<_>>();
    roots.extend(
        config
            .security
            .workspace_roots
            .iter()
            .map(|root| root.join(".phoenix").join("skills")),
    );
    roots.sort();
    roots.dedup();
    spawn_supervised("skill-curator", shutdown.clone(), move || {
        let roots = roots.clone();
        let shutdown = shutdown.clone();
        Box::pin(async move {
            let mut ticker = tokio::time::interval(interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            ticker.tick().await;
            loop {
                tokio::select! {_ = shutdown.cancelled()=>break,_ = ticker.tick()=>{
                    for root in &roots {
                        let library=phoenix_skills::SkillLibrary::new(root.clone(),None);
                        let result=tokio::task::spawn_blocking(move||library.archive_stale(chrono::Duration::days(stale_days as i64),chrono::Utc::now())).await;
                        match result {Ok(Ok(items)) if !items.is_empty()=>tracing::info!(root=%root.display(),count=items.len(),"curated stale agent-managed skills"),Ok(Ok(_))=>{},Ok(Err(error))=>tracing::warn!(%error,root=%root.display(),"skill curator pass failed"),Err(error)=>tracing::warn!(%error,"skill curator worker failed")}
                    }
                }}
            }
        })
    });
}

enum EngineRepos {
    Surreal(Arc<phoenix_storage_surrealdb::SurrealRepositories>),
}

impl EngineRepos {
    fn engine_label(&self) -> &'static str {
        match self {
            Self::Surreal(_) => "surreal",
        }
    }

    fn proactive_candidate_repository(
        &self,
    ) -> Option<Arc<dyn phoenix_storage_surrealdb::ProactiveCandidateRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.proactive_candidates.clone()),
        }
    }

    fn memory(&self) -> Arc<dyn phoenix_storage_surrealdb::MemoryRepository> {
        match self {
            Self::Surreal(repos) => repos.memory.clone(),
        }
    }

    fn conversations(&self) -> Arc<dyn phoenix_storage_surrealdb::ConversationRepository> {
        match self {
            Self::Surreal(repos) => repos.conversations.clone(),
        }
    }

    fn cross_session(&self) -> Arc<dyn phoenix_storage_surrealdb::CrossSessionRepository> {
        match self {
            Self::Surreal(repos) => repos.cross_session.clone(),
        }
    }

    fn session_search(
        &self,
    ) -> Option<Arc<dyn phoenix_storage_surrealdb::SessionSearchRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.session_search.clone()),
        }
    }

    fn artifacts(&self) -> Option<Arc<dyn phoenix_storage_surrealdb::ArtifactRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.artifacts.clone()),
        }
    }

    fn file_intents(&self) -> Option<Arc<dyn phoenix_storage_surrealdb::FileIntentRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.file_intents.clone()),
        }
    }

    fn plan_evolution(
        &self,
    ) -> Option<Arc<dyn phoenix_storage_surrealdb::PlanEvolutionRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.plan_evolution.clone()),
        }
    }

    fn assessments(&self) -> Option<Arc<dyn phoenix_storage_surrealdb::AssessmentRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.assessments.clone()),
        }
    }

    fn scopes(&self) -> Option<Arc<dyn phoenix_storage_surrealdb::ScopeRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.scopes.clone()),
        }
    }

    fn worktrees(&self) -> Option<Arc<dyn phoenix_storage_surrealdb::WorktreeRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.worktrees.clone()),
        }
    }

    fn session_snapshots(
        &self,
    ) -> Option<Arc<dyn phoenix_storage_surrealdb::SessionSnapshotRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.session_snapshots.clone()),
        }
    }

    fn provider_diagnostics(
        &self,
    ) -> Option<Arc<dyn phoenix_storage_surrealdb::ProviderDiagnosticsRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.provider_diagnostics.clone()),
        }
    }

    fn run_recovery(&self) -> Option<Arc<dyn phoenix_storage_surrealdb::RunRecoveryRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.run_recovery.clone()),
        }
    }

    fn overnight_runs(&self) -> Option<Arc<dyn phoenix_storage_surrealdb::OvernightRunRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.overnight_runs.clone()),
        }
    }

    fn runs(&self) -> Arc<dyn phoenix_storage_surrealdb::RunRepository> {
        match self {
            Self::Surreal(repos) => repos.runs.clone(),
        }
    }

    fn bots(&self) -> Arc<dyn phoenix_storage_surrealdb::BotRepository> {
        match self {
            Self::Surreal(repos) => repos.bots.clone(),
        }
    }

    fn delegation(&self) -> Arc<dyn phoenix_storage_surrealdb::DelegationRepository> {
        match self {
            Self::Surreal(repos) => repos.delegation.clone(),
        }
    }

    fn bot_config(&self) -> Arc<dyn phoenix_storage_surrealdb::BotConfigRepository> {
        match self {
            Self::Surreal(repos) => repos.bot_config.clone(),
        }
    }

    /// The roster surface shares the installation's engine; it is scoped to the
    /// local owner exactly like the bot, settings and message repositories the
    /// plugin service is built from above.
    fn bot_roster(&self) -> Arc<dyn phoenix_storage_surrealdb::BotRosterRepository> {
        match self {
            Self::Surreal(repos) => Arc::new(
                phoenix_storage_surrealdb::repositories::bot_roster_repository::SurrealBotRosterRepository::new(
                    repos.core.clone(),
                    phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
                ),
            ),
        }
    }

    fn agent_messages(&self) -> Arc<dyn phoenix_storage_surrealdb::AgentMessageRepository> {
        match self {
            Self::Surreal(repos) => repos.agent_messages.clone(),
        }
    }

    fn experts(&self) -> Arc<dyn phoenix_storage_surrealdb::ExpertRepository> {
        match self {
            Self::Surreal(repos) => repos.experts.clone(),
        }
    }

    fn tasks(&self) -> Arc<dyn phoenix_storage_surrealdb::TaskRepository> {
        match self {
            Self::Surreal(repos) => repos.tasks.clone(),
        }
    }

    fn mcp_tasks(&self) -> Arc<dyn phoenix_storage_surrealdb::McpTaskRepository> {
        match self {
            Self::Surreal(repos) => repos.mcp_tasks.clone(),
        }
    }

    fn war_rooms(&self) -> Arc<dyn phoenix_storage_surrealdb::WarRoomRepository> {
        match self {
            Self::Surreal(repos) => repos.war_rooms.clone(),
        }
    }

    fn swarms(&self) -> Arc<dyn phoenix_storage_surrealdb::SwarmRepository> {
        match self {
            Self::Surreal(repos) => repos.swarms.clone(),
        }
    }

    fn routing(&self) -> Arc<dyn phoenix_storage_surrealdb::RoutingRepository> {
        match self {
            Self::Surreal(repos) => repos.routing.clone(),
        }
    }

    fn goals(&self) -> Arc<dyn phoenix_storage_surrealdb::GoalRepository> {
        match self {
            Self::Surreal(repos) => repos.goals.clone(),
        }
    }

    fn group_graph(&self) -> Arc<dyn phoenix_storage_surrealdb::GroupGraphRepository> {
        match self {
            Self::Surreal(repos) => repos.group_graph.clone(),
        }
    }

    fn tool_ledger(&self) -> Arc<dyn phoenix_storage_surrealdb::ToolLedgerRepository> {
        match self {
            Self::Surreal(repos) => repos.tool_ledger.clone(),
        }
    }

    fn usage(&self) -> Arc<dyn phoenix_storage_surrealdb::UsageRepository> {
        match self {
            Self::Surreal(repos) => repos.usage.clone(),
        }
    }

    fn audit(&self) -> Arc<dyn phoenix_storage_surrealdb::AuditReadRepository> {
        match self {
            Self::Surreal(repos) => repos.audit.clone(),
        }
    }

    fn automations(&self) -> Arc<dyn phoenix_storage_surrealdb::AutomationRepository> {
        match self {
            Self::Surreal(repos) => repos.automations.clone(),
        }
    }

    fn company_os(&self) -> Option<Arc<dyn phoenix_storage_surrealdb::CompanyOsRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.company_os.clone()),
        }
    }

    fn scorecard(&self) -> Option<Arc<dyn phoenix_storage_surrealdb::ScorecardRepository>> {
        match self {
            Self::Surreal(repos) => Some(repos.scorecards.clone()),
        }
    }

    fn configure_extras(&self, extras: &mut phoenix_api::Extras) {
        extras.company_os_repository = self.company_os();
        extras.memory_repository = Some(self.memory());
        extras.artifact_repository = self.artifacts();
        extras.file_intent_repository = self.file_intents();
        extras.cross_session_repository = Some(self.cross_session());
        extras.session_search_repository = self.session_search();
        extras.run_repository = Some(self.runs());
        extras.routing_repository = Some(self.routing());
        extras.bot_repository = Some(self.bots());
        // The typed delegation repository used to be left None, so
        // GET /api/runs/{id}/delegations always returned an empty list.
        extras.delegation_repository = Some(self.delegation());
        extras.task_repository = Some(self.tasks());
        extras.mcp_task_repository = Some(match self {
            Self::Surreal(repos) => repos.mcp_tasks.clone(),
        });
        extras.war_room_repository = Some(self.war_rooms());
        extras.swarm_repository = Some(match self {
            Self::Surreal(repos) => repos.swarms.clone(),
        });
        extras.goal_repository = Some(self.goals());
        extras.tool_ledger_repository = Some(self.tool_ledger());
        extras.usage_repository = Some(self.usage());
        extras.audit_repository = Some(self.audit());
        match self {
            Self::Surreal(repos) => {
                extras.capability_ledger = Some(repos.capability_ledger.clone());
                extras.conversation_repository = Some(repos.conversations.clone());
                extras.context_window_repository = Some(repos.context_windows.clone());
                extras.agent_message_repository = Some(repos.agent_messages.clone());
                extras.bot_config_repository = Some(repos.bot_config.clone());
                extras.managed_subagent_repository = Some(repos.managed_subagents.clone());
                extras.goal_contract_repository = Some(repos.goal_contracts.clone());
                extras.approval_repository = Some(repos.approvals.clone());
                extras.identity_repository = Some(repos.identity.clone());
                extras.ownership_repository = Some(repos.ownership.clone());
                extras.scheduled_job_repository = Some(repos.scheduled_jobs.clone());
                extras.cron_repository = Some(repos.cron.clone());
                extras.notification_repository = Some(repos.notifications.clone());
                extras.operations_repository = Some(repos.operations.clone());
                extras.repair_repository = Some(repos.repair.clone());
                extras.estop_repository = Some(repos.estops.clone());
                extras.mod_repository = Some(repos.mods.clone());
                extras.skill_repository = Some(repos.skills.clone());
                extras.assistant_repository = Some(repos.assistants.clone());
                extras.evolution_repository = Some(repos.evolution.clone());
                extras.capability_repository = Some(repos.capabilities.clone());
                extras.learning_repository = Some(repos.learning.clone());
                extras.workflow_repository = Some(repos.workflows.clone());
                extras.group_graph_repository = Some(repos.group_graph.clone());
                extras.project_repository = Some(repos.projects.clone());
                extras.proactive_candidate_repository = self.proactive_candidate_repository();
                extras.peer_repository = Some(repos.peers.clone());
                extras.health_repository = Some(repos.health.clone());
                extras.scorecard_repository = Some(repos.scorecards.clone());
                extras.plan_evolution_repository = self.plan_evolution();
                extras.assessment_repository = self.assessments();
                extras.scope_repository = self.scopes();
                extras.worktree_repository = self.worktrees();
                extras.session_snapshot_repository = self.session_snapshots();
                extras.provider_diagnostics_repository = self.provider_diagnostics();
                extras.run_recovery_repository = self.run_recovery();
                extras.overnight_run_repository = self.overnight_runs();
            }
        }
    }

    async fn shutdown(&self) -> Result<(), phoenix_storage_surrealdb::SurrealError> {
        match self {
            Self::Surreal(repositories) => repositories.engine.shutdown().await,
        }
    }
}

struct ModelRouterGraphLlm {
    models: phoenix_models::ModelRouter,
}

#[async_trait::async_trait]
impl phoenix_graph_engine::GraphLlm for ModelRouterGraphLlm {
    async fn complete(&self, system: &str, user: &str) -> phoenix_core::Result<String> {
        let model_id = self
            .models
            .default_model()
            .ok_or_else(|| {
                phoenix_core::PhoenixError::Config(
                    "no default model configured for graph LLM".into(),
                )
            })?
            .to_string();
        let req = phoenix_models::ChatRequest::new(
            model_id.clone(),
            vec![
                phoenix_core::Message::system(system),
                phoenix_core::Message::user(user),
            ],
        )
        .with_max_tokens(1024);
        let resp = self
            .models
            .complete_auxiliary(&req, Some(model_id.as_str()))
            .await?;
        Ok(resp.content)
    }
}

async fn build_graph_engine(
    _config: &Config,
    repos: &EngineRepos,
    models: &phoenix_models::ModelRouter,
) -> Result<phoenix_graph_engine::GraphEngine, String> {
    match repos {
        EngineRepos::Surreal(repositories) => phoenix_graph_engine::GraphEngine::offline(
            phoenix_storage_surrealdb::SurrealGraphRepository::from_engine(
                repositories.engine.clone(),
            ),
        )
        .map(|engine| {
            engine.with_llm(Arc::new(ModelRouterGraphLlm {
                models: models.clone(),
            }))
        })
        .map_err(|error| error.to_string()),
    }
}

#[cfg(test)]
mod health_signal_tests {
    use super::*;
    use axum::response::IntoResponse;

    #[test]
    fn only_health_routes_are_augmented() {
        for route in HEALTH_ROUTES {
            assert!(is_health_route(route), "{route} must carry the signal");
        }
        for route in [
            "/api/live",
            "/api/vitals",
            "/api/status",
            "/api/health/extra",
        ] {
            assert!(!is_health_route(route), "{route} is not a health route");
        }
    }

    #[tokio::test]
    async fn health_payload_carries_the_live_autopilot_signal() {
        let response = axum::response::Json(serde_json::json!({
            "status": "ok",
            "version": "test"
        }))
        .into_response();
        let augmented = augment_health_response(response, true).await;
        let content_length = augmented
            .headers()
            .get(axum::http::header::CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<usize>().ok())
            .expect("content length must be refreshed with the new payload");
        let bytes = axum::body::to_bytes(augmented.into_body(), 64 * 1024)
            .await
            .expect("health body");
        assert_eq!(bytes.len(), content_length);
        let value: serde_json::Value =
            serde_json::from_slice(&bytes).expect("health payload stays JSON");
        assert_eq!(value["status"], "ok");
        assert_eq!(value["autopilot_suppressed"], serde_json::Value::Bool(true));
    }

    #[tokio::test]
    async fn a_timed_out_health_status_fails_closed() {
        // A status future that never resolves must yield the fail-closed
        // fallback instead of hanging the health route.
        let suppressed = run_bounded(
            Duration::from_millis(10),
            std::future::pending::<bool>(),
            true,
        )
        .await;
        assert!(suppressed, "a timed-out status reports suppressed");
        // A ready future returns its real value untouched.
        let ready = run_bounded(Duration::from_secs(5), async { false }, true).await;
        assert!(!ready, "a timely status is honoured");
    }

    #[test]
    fn a_terminated_watcher_requests_a_supervised_restart() {
        assert_eq!(collab_restart_reason(false, Some("killed")), None);
        assert_eq!(
            collab_restart_reason(true, Some("stream killed")),
            Some("stream killed".to_string())
        );
        assert_eq!(collab_restart_reason(true, None), Some(String::new()));
    }

    #[tokio::test]
    async fn a_health_body_that_never_finishes_does_not_hold_the_probe() {
        // A streaming body that never yields must not keep /api/ready open:
        // the augmentation gives up at the bound and preserves the status.
        let stream = futures_util::stream::pending::<Result<axum::body::Bytes, std::io::Error>>();
        let response = axum::response::Response::builder()
            .status(axum::http::StatusCode::OK)
            .body(axum::body::Body::from_stream(stream))
            .expect("response");
        let started = std::time::Instant::now();
        let augmented =
            augment_health_response_bounded(response, true, Duration::from_millis(10)).await;
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "the health body read is bounded"
        );
        assert_eq!(augmented.status(), axum::http::StatusCode::OK);
        assert!(
            augmented
                .headers()
                .get(axum::http::header::CONTENT_LENGTH)
                .is_none(),
            "a stale content length must not outlive the dropped body"
        );
        let bytes = axum::body::to_bytes(augmented.into_body(), 64 * 1024)
            .await
            .expect("the timed-out body is empty");
        assert!(bytes.is_empty());
    }

    #[tokio::test]
    async fn a_non_json_health_body_is_left_untouched() {
        let response = axum::response::Response::builder()
            .body(axum::body::Body::from("not json"))
            .expect("response");
        let augmented = augment_health_response(response, true).await;
        let bytes = axum::body::to_bytes(augmented.into_body(), 64 * 1024)
            .await
            .expect("body");
        assert_eq!(&bytes[..], b"not json");
    }
}

#[cfg(test)]
mod bounded_work_tests {
    use super::*;

    #[tokio::test]
    async fn a_stalled_mention_call_is_bounded() {
        let admission = Arc::new(tokio::sync::Semaphore::new(1));
        let started = std::time::Instant::now();
        let result = run_admitted(
            admission,
            Duration::from_millis(10),
            std::future::pending::<u8>(),
        )
        .await;
        assert_eq!(result, AdmittedCall::TimedOut);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "the mention call is bounded"
        );
    }

    #[tokio::test]
    async fn a_closed_admission_queue_is_not_reported_as_a_timeout() {
        let admission = Arc::new(tokio::sync::Semaphore::new(1));
        admission.close();
        let result = run_admitted(admission, Duration::from_secs(30), async { 7u8 }).await;
        assert_eq!(result, AdmittedCall::NotAdmitted);
    }

    #[tokio::test]
    async fn a_provider_error_is_preserved_for_the_caller() {
        let admission = Arc::new(tokio::sync::Semaphore::new(1));
        let result = run_admitted(admission, Duration::from_secs(30), async {
            Err::<u8, phoenix_core::PhoenixError>(phoenix_core::PhoenixError::provider(
                "acme",
                "upstream exploded",
            ))
        })
        .await;
        match result {
            AdmittedCall::Ran(Err(error)) => {
                assert_eq!(error.class(), phoenix_core::ErrorClass::Provider);
                assert_eq!(provider_of(&error), "acme");
            }
            other => panic!("the provider error must reach the caller, got {other:?}"),
        }
    }

    #[test]
    fn a_failed_mention_fallback_never_claims_processing() {
        for failure in [
            MentionFailure::NoModel,
            MentionFailure::NotAdmitted,
            MentionFailure::TimedOut,
            MentionFailure::Provider,
            MentionFailure::EmptyResponse,
        ] {
            let reply = mention_fallback_reply("Ada", "Iris (engineer)", failure);
            assert!(reply.contains("could not answer"), "{reply}");
            assert!(!reply.contains("Acknowledged"), "{reply}");
            assert!(!reply.contains("processing"), "{reply}");
        }
    }

    #[test]
    fn a_failed_mention_log_names_the_context_and_failure_class() {
        let error = phoenix_core::PhoenixError::provider("acme", "upstream exploded");
        let events = phoenix_observability::capture(|| {
            log_mention_failure(
                MentionFailure::Provider,
                Some(&error),
                "model-x",
                "room-1",
                "bot-7",
                "msg-3",
            );
        });
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].level, tracing::Level::WARN);
        assert_eq!(events[0].fields["provider"], "acme");
        assert_eq!(events[0].fields["model"], "model-x");
        assert_eq!(events[0].fields["room"], "room-1");
        assert_eq!(events[0].fields["bot"], "bot-7");
        assert_eq!(events[0].fields["message"], "msg-3");
        assert_eq!(events[0].fields["failure"], "provider_error");
        assert_eq!(events[0].fields["error_class"], "provider");
    }

    #[test]
    fn a_failed_scheduled_finish_log_names_the_occurrence_and_outcome() {
        let error = phoenix_core::PhoenixError::Storage("write failed".into());
        let events = phoenix_observability::capture(|| {
            log_scheduled_finish_failure(
                "job-1",
                "2026-12-18T10:00:00Z",
                "succeeded",
                Some("run-9"),
                &error,
            );
        });
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].level, tracing::Level::ERROR);
        assert_eq!(events[0].fields["job"], "job-1");
        assert_eq!(events[0].fields["occurrence"], "2026-12-18T10:00:00Z");
        assert_eq!(events[0].fields["outcome"], "succeeded");
        assert_eq!(events[0].fields["run_id"], "run-9");
    }

    #[tokio::test]
    async fn mention_fan_out_waits_for_admission() {
        let admission = Arc::new(tokio::sync::Semaphore::new(1));
        let held = admission
            .clone()
            .acquire_owned()
            .await
            .expect("the first permit");
        let waiting = tokio::spawn({
            let admission = admission.clone();
            async move { run_admitted(admission, Duration::from_secs(30), async { 7u8 }).await }
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(
            !waiting.is_finished(),
            "the second call must wait for admission"
        );
        drop(held);
        assert_eq!(waiting.await.expect("task"), AdmittedCall::Ran(7));
    }

    #[tokio::test]
    async fn a_wedged_worker_does_not_outlive_the_shutdown_deadline() {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(10);
        let wedged = tokio::spawn(std::future::pending::<()>());
        let started = std::time::Instant::now();
        join_worker_before(deadline, "wedged-worker", wedged).await;
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "the worker join is bounded"
        );
    }

    #[tokio::test]
    async fn a_finished_worker_is_joined_without_waiting() {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        let finished = tokio::spawn(async {});
        join_worker_before(deadline, "finished-worker", finished).await;
    }
}

#[cfg(test)]
mod auto_review_wiring_tests {
    use super::*;

    #[test]
    fn operator_keys_are_forwarded_to_the_scheduler_policy() {
        let config = Config::default();
        let policy = configured_auto_review(&config);
        assert!(policy.enabled);
        assert_eq!(policy.min_age_secs, 900);
        assert_eq!(policy.max_attempts, 2);
        assert!(policy.validate().is_ok());

        let mut overridden = Config::default();
        overridden.orchestrator.auto_review_enabled = false;
        overridden.orchestrator.auto_review_min_age_secs = 60;
        overridden.orchestrator.auto_review_max_attempts = 10;
        let policy = configured_auto_review(&overridden);
        assert!(!policy.enabled);
        assert_eq!(policy.min_age_secs, 60);
        assert_eq!(policy.max_attempts, 10);
        assert!(policy.validate().is_ok());

        let mut invalid = Config::default();
        invalid.orchestrator.auto_review_min_age_secs = 59;
        assert!(configured_auto_review(&invalid).validate().is_err());
        let mut invalid = Config::default();
        invalid.orchestrator.auto_review_max_attempts = 11;
        assert!(configured_auto_review(&invalid).validate().is_err());
    }
}

#[cfg(test)]
mod evolution_model_resolution_tests {
    use super::*;

    #[test]
    fn stale_evolution_model_uses_the_configured_default() {
        let configured = vec!["provider/model-a".to_owned()];
        let mut evolution = phoenix_evolution::EvolutionConfig {
            eval_model: "default-chat".into(),
            ..Default::default()
        };

        resolve_evolution_models(&mut evolution, &configured, "provider/model-a")
            .expect("configured default resolves stale optional model setting");

        assert_eq!(evolution.eval_model, "provider/model-a");
        assert_eq!(evolution.optimizer_model(), "provider/model-a");
        assert_eq!(evolution.judge_model(), "provider/model-a");
    }

    #[test]
    fn unavailable_default_is_reported_instead_of_inventing_a_model_id() {
        let mut evolution = phoenix_evolution::EvolutionConfig::default();

        let error = resolve_evolution_models(&mut evolution, &[], "provider/model-a")
            .expect_err("an absent default must not be fabricated");

        assert!(error.contains("missing from the model catalog"));
    }
}

#[cfg(test)]
mod startup_phase_tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};

    /// One tracing event captured by [`StartupEventCapture`]: its fields.
    #[derive(Clone, Debug)]
    struct CapturedEvent {
        fields: BTreeMap<String, String>,
    }

    /// Visitor that stringifies every recorded field (mirrors the
    /// phoenix-api `SpanCapture` precedent): plain strings via `record_str`,
    /// `%`-formatted and numeric values via `record_debug`.
    struct FieldCapture<'a>(&'a mut BTreeMap<String, String>);

    impl tracing::field::Visit for FieldCapture<'_> {
        fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
            self.0.insert(field.name().to_string(), value.to_string());
        }

        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            self.0
                .insert(field.name().to_string(), format!("{value:?}"));
        }
    }

    #[derive(Default)]
    struct StartupEventCaptureInner {
        events: Mutex<Vec<CapturedEvent>>,
    }

    /// Minimal in-memory `tracing` subscriber capturing events only, so
    /// startup phase logs can be asserted on without a subscriber dependency.
    /// Installed once as the global default (a test binary allows only one);
    /// events from sibling tests are captured too and filtered by `phase`.
    #[derive(Clone, Default)]
    struct StartupEventCapture {
        inner: Arc<StartupEventCaptureInner>,
    }

    static NEXT_CAPTURED_SPAN_ID: AtomicU64 = AtomicU64::new(1);
    static STARTUP_EVENT_CAPTURE: OnceLock<StartupEventCapture> = OnceLock::new();

    impl StartupEventCapture {
        fn captured_startup_events(&self) -> Vec<CapturedEvent> {
            self.inner
                .events
                .lock()
                .unwrap()
                .iter()
                .filter(|event| event.fields.contains_key("phase"))
                .cloned()
                .collect()
        }
    }

    impl tracing::Subscriber for StartupEventCapture {
        fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
            *metadata.level() <= tracing::Level::INFO
        }

        fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(NEXT_CAPTURED_SPAN_ID.fetch_add(1, Ordering::Relaxed))
        }

        fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}

        fn record_follows_from(
            &self,
            _span: &tracing::span::Id,
            _follows_from: &tracing::span::Id,
        ) {
        }

        fn event(&self, event: &tracing::Event<'_>) {
            let mut fields = BTreeMap::new();
            event.record(&mut FieldCapture(&mut fields));
            self.inner
                .events
                .lock()
                .unwrap()
                .push(CapturedEvent { fields });
        }

        fn enter(&self, _span: &tracing::span::Id) {}

        fn exit(&self, _span: &tracing::span::Id) {}

        fn try_close(&self, _id: tracing::span::Id) -> bool {
            true
        }
    }

    /// Install the shared capture (first install wins) and return the events
    /// captured so far. Must run before driving a tracker so its callsites
    /// are interested in this subscriber.
    fn captured_startup_events() -> Vec<CapturedEvent> {
        let capture = STARTUP_EVENT_CAPTURE.get_or_init(|| StartupEventCapture::default());
        let _ = tracing::subscriber::set_global_default(capture.clone());
        // Sibling tests may have evaluated tracing callsites before this
        // subscriber existed; force interest to re-evaluate.
        tracing::callsite::rebuild_interest_cache();
        capture.captured_startup_events()
    }

    #[tokio::test]
    async fn startup_cancellation_is_graceful_but_listener_exit_is_an_error(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let cancellation = tokio_util::sync::CancellationToken::new();
        cancellation.cancel();
        let server = tokio::spawn(async { Ok::<(), std::io::Error>(()) });
        assert!(!ensure_startup_active(&cancellation, &server)?);
        server.abort();

        let active = tokio_util::sync::CancellationToken::new();
        let mut stopped_server = tokio::spawn(async { Ok::<(), std::io::Error>(()) });
        (&mut stopped_server).await??;
        assert!(ensure_startup_active(&active, &stopped_server).is_err());
        Ok(())
    }

    #[test]
    fn every_startup_phase_event_names_its_outcome() {
        // Install the capture before emitting anything.
        let _ = captured_startup_events();
        let mut startup =
            StartupPhaseTracker::new("req_startup_test".to_string(), "test sidecar startup");
        startup.complete_phase("test sidecar startup", "test repositories opened");

        for event in captured_startup_events() {
            assert!(event.fields.contains_key("startup_id"), "{event:?}");
            assert!(event.fields.contains_key("outcome"), "{event:?}");
            assert!(event.fields.contains_key("phase_ms"), "{event:?}");
            assert!(event.fields.contains_key("total_ms"), "{event:?}");
        }
        let completed = captured_startup_events()
            .into_iter()
            .find(|event| {
                event.fields.get("phase").map(String::as_str) == Some("test sidecar startup")
            })
            .expect("the completed test phase must be captured");
        assert_eq!(
            completed.fields.get("startup_id").map(String::as_str),
            Some("req_startup_test")
        );
        assert_eq!(
            completed.fields.get("outcome").map(String::as_str),
            Some("ok")
        );
    }

    #[test]
    fn a_failed_startup_phase_names_its_outcome_and_cause() {
        // Install the capture before emitting anything.
        let _ = captured_startup_events();
        let startup =
            StartupPhaseTracker::new("req_startup_failed_test".to_string(), "test failing phase");
        startup.fail_phase(&"test startup cause");

        let failed = captured_startup_events()
            .into_iter()
            .find(|event| {
                event.fields.get("phase").map(String::as_str) == Some("test failing phase")
            })
            .expect("the failed test phase must be captured");
        assert_eq!(
            failed.fields.get("outcome").map(String::as_str),
            Some("failed")
        );
        assert_eq!(
            failed.fields.get("startup_id").map(String::as_str),
            Some("req_startup_failed_test")
        );
        assert_eq!(
            failed.fields.get("error").map(String::as_str),
            Some("test startup cause")
        );
    }
}

#[cfg(test)]
mod scheduled_jobs_worker_tests {
    use super::*;
    use async_trait::async_trait;
    use phoenix_core::{FinishReason, ProviderKind};
    use phoenix_models::{
        ChatChunk, ChatProvider, ChatRequest, ChatResponse, ChatStream, ModelRegistry,
        UpstreamModel,
    };

    struct ScheduledWorkerProvider;

    struct StalledScheduledWorkerProvider {
        started: Arc<tokio::sync::Notify>,
    }

    #[async_trait]
    impl ChatProvider for ScheduledWorkerProvider {
        fn id(&self) -> &str {
            "scheduled-worker-test"
        }

        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }

        async fn complete(&self, request: &ChatRequest) -> phoenix_core::Result<ChatResponse> {
            Ok(ChatResponse {
                content: "scheduled worker completed".into(),
                tool_calls: Vec::new(),
                reasoning_content: None,
                finish_reason: FinishReason::Stop,
                usage: Default::default(),
                model: request.model.clone(),
                latency_ms: 0,
                raw_finish: None,
            })
        }

        async fn stream(&self, _request: ChatRequest) -> phoenix_core::Result<ChatStream> {
            Ok(Box::pin(futures_util::stream::iter(vec![Ok(ChatChunk {
                delta_text: "scheduled worker completed".into(),
                finish_reason: Some(FinishReason::Stop),
                ..Default::default()
            })])))
        }

        async fn list_models(&self) -> phoenix_core::Result<Vec<UpstreamModel>> {
            Ok(Vec::new())
        }

        async fn embeddings(
            &self,
            _model: &str,
            _texts: &[String],
        ) -> phoenix_core::Result<Vec<Vec<f32>>> {
            Ok(Vec::new())
        }
    }

    #[async_trait]
    impl ChatProvider for StalledScheduledWorkerProvider {
        fn id(&self) -> &str {
            "scheduled-worker-stalled-test"
        }

        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }

        async fn complete(&self, _request: &ChatRequest) -> phoenix_core::Result<ChatResponse> {
            futures_util::future::pending().await
        }

        async fn stream(&self, _request: ChatRequest) -> phoenix_core::Result<ChatStream> {
            self.started.notify_one();
            Ok(Box::pin(futures_util::stream::pending()))
        }

        async fn list_models(&self) -> phoenix_core::Result<Vec<UpstreamModel>> {
            Ok(Vec::new())
        }

        async fn embeddings(
            &self,
            _model: &str,
            _texts: &[String],
        ) -> phoenix_core::Result<Vec<Vec<f32>>> {
            Ok(Vec::new())
        }
    }

    #[tokio::test]
    async fn a_due_scheduled_job_is_claimed_attempted_and_finished() {
        let owner = "scheduled-worker-test";
        let repositories = phoenix_storage_surrealdb::SurrealRepositories::open_isolated(owner)
            .await
            .expect("SurrealDB test repositories");
        let store = repositories.store_for_owner(owner);
        let mut config = phoenix_config::Config::default();
        config.default_model = Some("scheduled-worker-model".into());
        config.providers.push(phoenix_config::ProviderConfig {
            id: "scheduled-worker-test".into(),
            kind: ProviderKind::OpenAiCompatible,
            ..Default::default()
        });
        config.models.push(phoenix_config::ModelConfig {
            id: "scheduled-worker-model".into(),
            provider: "scheduled-worker-test".into(),
            model: "test-model".into(),
            ..Default::default()
        });
        let models = phoenix_models::ModelRouter::new(
            vec![Arc::new(ScheduledWorkerProvider)],
            ModelRegistry::build(&config.models, &config.providers),
            None,
            None,
        );
        let tools = phoenix_tools::ToolRegistry::new(&[], false, &[]).expect("tool registry");
        let agent = build_background_agent(
            &config,
            &store,
            AgentRepositories {
                memory: repositories.memory.clone(),
                goal: repositories.goals.clone(),
                run: repositories.runs.clone(),
                task: repositories.tasks.clone(),
                tool_ledger: repositories.tool_ledger.clone(),
                audit: repositories.audit.clone(),
            },
            models,
            &tools,
        );
        let scheduler_config = phoenix_scheduler::SchedulerConfig {
            tick_seconds: 5,
            ..Default::default()
        };
        let scheduler = phoenix_scheduler::Scheduler::with_repository(
            repositories.scheduled_jobs.clone(),
            scheduler_config,
        );
        let abandoned_instant = chrono::Utc::now() - chrono::Duration::hours(2);
        let abandoned = phoenix_storage_surrealdb::scheduled::NewScheduledJob {
            id: "worker-restart-abandoned".into(),
            name: "abandoned occurrence".into(),
            prompt: "this occurrence was claimed before restart".into(),
            schedule: "one time after restart".into(),
            schedule_kind: "once".into(),
            schedule_interval_seconds: None,
            schedule_instant: Some(abandoned_instant.to_rfc3339()),
            schedule_cron: None,
            next_run_at: abandoned_instant.to_rfc3339(),
            model: None,
            provider: None,
            workdir: None,
            context_from: None,
            owner_id: Some(owner.into()),
        };
        repositories
            .scheduled_jobs
            .create_scheduled_job(&abandoned)
            .await
            .expect("abandoned job");
        repositories
            .scheduled_jobs
            .claim_due_occurrence(&abandoned.id, &abandoned_instant.to_rfc3339(), None)
            .await
            .expect("the old occurrence is claimable")
            .expect("the old occurrence is claimed");
        let request = phoenix_scheduler::JobRequest {
            name: "worker-loop-test".to_string(),
            prompt: "report one line of status".to_string(),
            schedule: (chrono::Utc::now() + chrono::Duration::seconds(5))
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            model: None,
            provider: None,
            workdir: None,
            context_from: None,
        };
        let job = scheduler
            .create_job(&request, Some(owner))
            .await
            .expect("job");

        let shutdown = tokio_util::sync::CancellationToken::new();
        let worker = spawn_scheduled_jobs_worker(
            scheduler.clone(),
            agent,
            store.clone(),
            None,
            30,
            1,
            shutdown.clone(),
        )
        .expect("worker handle");

        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
        let runs = loop {
            let runs = scheduler.list_runs(&job.id, 5).await.expect("run history");
            if runs
                .iter()
                .any(|run| run.status == "succeeded" || run.status == "failed")
            {
                break runs;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "the worker never finished the claimed occurrence; runs: {runs:?}"
            );
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        };
        shutdown.cancel();
        let _ = worker.await;

        let terminal: Vec<_> = runs
            .iter()
            .filter(|run| run.status == "succeeded" || run.status == "failed")
            .collect();
        assert_eq!(
            terminal.len(),
            1,
            "one claimed occurrence, one terminal run"
        );
        assert!(
            terminal[0].detail.is_some(),
            "the outcome text is recorded on the run history"
        );
        assert_eq!(terminal[0].status, "succeeded");
        assert!(
            terminal[0]
                .run_id
                .as_deref()
                .is_some_and(|id| !id.is_empty()),
            "the scheduled run links to its durable agent run"
        );
        assert!(
            terminal[0]
                .detail
                .as_deref()
                .is_some_and(|detail| detail.contains("scheduled worker completed")),
            "the successful provider response is retained"
        );
        let abandoned_runs = scheduler
            .list_runs(&abandoned.id, 5)
            .await
            .expect("recovered run history");
        assert_eq!(
            abandoned_runs[0].status, "interrupted",
            "worker startup makes an abandoned claim visible"
        );
        let thread_id = crate::automation_runtime::deterministic_thread_id(&format!(
            "scheduled-job: {}",
            job.id
        ));
        assert!(
            store.get_thread(thread_id).await.expect("thread").is_some(),
            "the per-job thread was created"
        );
        let updated = scheduler.get_job(&job.id).await.expect("job").expect("job");
        assert_ne!(
            updated.last_status.as_deref(),
            None,
            "the job records its last run status"
        );
    }

    #[tokio::test]
    async fn shutdown_cancels_an_in_flight_scheduled_turn() {
        let owner = "scheduled-worker-cancel-test";
        let repositories = phoenix_storage_surrealdb::SurrealRepositories::open_isolated(owner)
            .await
            .expect("SurrealDB test repositories");
        let store = repositories.store_for_owner(owner);
        let started = Arc::new(tokio::sync::Notify::new());
        let mut config = phoenix_config::Config::default();
        config.default_model = Some("scheduled-worker-stalled-model".into());
        config.providers.push(phoenix_config::ProviderConfig {
            id: "scheduled-worker-stalled-test".into(),
            kind: ProviderKind::OpenAiCompatible,
            ..Default::default()
        });
        config.models.push(phoenix_config::ModelConfig {
            id: "scheduled-worker-stalled-model".into(),
            provider: "scheduled-worker-stalled-test".into(),
            model: "stalled-test-model".into(),
            ..Default::default()
        });
        let models = phoenix_models::ModelRouter::new(
            vec![Arc::new(StalledScheduledWorkerProvider {
                started: started.clone(),
            })],
            ModelRegistry::build(&config.models, &config.providers),
            None,
            None,
        );
        let tools = phoenix_tools::ToolRegistry::new(&[], false, &[]).expect("tool registry");
        let agent = build_background_agent(
            &config,
            &store,
            AgentRepositories {
                memory: repositories.memory.clone(),
                goal: repositories.goals.clone(),
                run: repositories.runs.clone(),
                task: repositories.tasks.clone(),
                tool_ledger: repositories.tool_ledger.clone(),
                audit: repositories.audit.clone(),
            },
            models,
            &tools,
        );
        let scheduler = phoenix_scheduler::Scheduler::with_repository(
            repositories.scheduled_jobs.clone(),
            phoenix_scheduler::SchedulerConfig {
                tick_seconds: 1,
                ..Default::default()
            },
        );
        let request = phoenix_scheduler::JobRequest {
            name: "shutdown-cancellation-test".into(),
            prompt: "wait for the provider response".into(),
            schedule: (chrono::Utc::now() + chrono::Duration::seconds(3))
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            model: None,
            provider: None,
            workdir: None,
            context_from: None,
        };
        let job = scheduler
            .create_job(&request, Some(owner))
            .await
            .expect("scheduled job");
        let shutdown = tokio_util::sync::CancellationToken::new();
        let worker = spawn_scheduled_jobs_worker(
            scheduler.clone(),
            agent.clone(),
            store.clone(),
            None,
            30,
            1,
            shutdown.clone(),
        )
        .expect("worker");

        tokio::time::timeout(std::time::Duration::from_secs(15), started.notified())
            .await
            .expect("scheduled turn reached the stalled provider");
        shutdown.cancel();
        tokio::time::timeout(std::time::Duration::from_secs(10), worker)
            .await
            .expect("worker exits after cancelling its active turn")
            .expect("worker task joins");

        let runs = scheduler.list_runs(&job.id, 5).await.expect("run history");
        assert_eq!(runs.len(), 1, "the one claimed occurrence is recorded");
        assert_eq!(runs[0].status, "interrupted");
        assert!(runs[0]
            .detail
            .as_deref()
            .is_some_and(|detail| detail.contains("cancelled during shutdown")));
        assert!(runs[0]
            .run_id
            .as_deref()
            .is_some_and(|run_id| !run_id.is_empty()));

        let timeout_request = phoenix_scheduler::JobRequest {
            name: "timeout-cancellation-test".into(),
            prompt: "wait for the provider response until timeout".into(),
            schedule: (chrono::Utc::now() + chrono::Duration::seconds(3))
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            model: None,
            provider: None,
            workdir: None,
            context_from: None,
        };
        let timeout_job = scheduler
            .create_job(&timeout_request, Some(owner))
            .await
            .expect("timeout job");
        let timeout_shutdown = tokio_util::sync::CancellationToken::new();
        let timeout_worker = spawn_scheduled_jobs_worker(
            scheduler.clone(),
            agent,
            store,
            None,
            1,
            1,
            timeout_shutdown.clone(),
        )
        .expect("timeout worker");
        tokio::time::timeout(std::time::Duration::from_secs(15), started.notified())
            .await
            .expect("timeout turn reached the stalled provider");

        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        let timeout_runs = loop {
            let runs = scheduler
                .list_runs(&timeout_job.id, 5)
                .await
                .expect("timeout run history");
            if runs.iter().any(|run| run.status == "timed_out") {
                break runs;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "the stalled turn did not reach its configured timeout: {runs:?}"
            );
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        };
        timeout_shutdown.cancel();
        tokio::time::timeout(std::time::Duration::from_secs(10), timeout_worker)
            .await
            .expect("timeout worker exits on shutdown")
            .expect("timeout worker task joins");
        assert_eq!(timeout_runs.len(), 1, "the timeout occurrence is unique");
        assert_eq!(timeout_runs[0].status, "timed_out");
        assert!(timeout_runs[0]
            .detail
            .as_deref()
            .is_some_and(|detail| detail.contains("timed out after 1 seconds")));
        assert!(timeout_runs[0]
            .run_id
            .as_deref()
            .is_some_and(|run_id| !run_id.is_empty()));
    }
}

#[cfg(test)]
mod mention_admission_tests {
    use super::{answer_mention_once, room_state_is_active, room_state_label};
    use async_trait::async_trait;
    use phoenix_core::Result;
    use phoenix_messages::{BotReplyAdmission, ChatMessage, ReplyAdmissionLedger};
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct MemoryLedger {
        entries: Mutex<HashMap<String, String>>,
    }

    #[async_trait]
    impl ReplyAdmissionLedger for MemoryLedger {
        async fn admission_get(&self, key: &str) -> Result<Option<String>> {
            Ok(self
                .entries
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(key)
                .cloned())
        }

        async fn admission_set(&self, key: &str, value: &str) -> Result<()> {
            self.entries
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(key.to_owned(), value.to_owned());
            Ok(())
        }

        async fn admission_delete(&self, key: &str) -> Result<()> {
            self.entries
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(key);
            Ok(())
        }
    }

    /// V-22: the admission is claimed before the model call, so a retried
    /// mention is refused instead of spending a second model call and only
    /// then being skipped as a duplicate.
    #[tokio::test]
    async fn a_second_mention_run_is_refused_before_the_model_call() {
        let ledger = MemoryLedger::default();
        let admission = BotReplyAdmission::new("grp_a", "gmsg_1", "alice");
        let runs = Arc::new(AtomicUsize::new(0));

        let first_runs = runs.clone();
        let first = answer_mention_once(&ledger, &admission, move |reply_id| async move {
            first_runs.fetch_add(1, Ordering::SeqCst);
            Ok(ChatMessage::new(reply_id, "alice", "answer", "bot_reply"))
        })
        .await
        .expect("the first run is admitted");
        assert!(first.is_some(), "the first run must answer");

        let retry_runs = runs.clone();
        let retry = answer_mention_once(&ledger, &admission, move |reply_id| async move {
            retry_runs.fetch_add(1, Ordering::SeqCst);
            Ok(ChatMessage::new(reply_id, "alice", "answer", "bot_reply"))
        })
        .await
        .expect("a replay is refused, not failed");
        assert!(retry.is_none(), "the replay must not answer twice");
        assert_eq!(runs.load(Ordering::SeqCst), 1, "the model must run once");
    }

    /// V-23: only the literal active state dispatches; an unknown state is
    /// conservatively refused and reported raw instead of read as active.
    #[test]
    fn only_the_literal_active_state_dispatches() {
        assert!(room_state_is_active("active"));
        assert!(!room_state_is_active("paused"));
        assert!(!room_state_is_active("archived"));
        assert!(!room_state_is_active("hyperdrive"));
        assert_eq!(
            room_state_label("hyperdrive"),
            "not active (state: hyperdrive)"
        );
    }
}
