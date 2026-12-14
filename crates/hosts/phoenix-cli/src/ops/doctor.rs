use std::path::{Path, PathBuf};

use phoenix_config::{Config, ConfigError, ConfigLoadOptions};
use phoenix_security::PathJail;
use phoenix_storage_surrealdb::Store;
use serde::Serialize;

use crate::cli::DoctorArgs;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum CheckStatus {
    Ok,
    Warning,
    Fail,
}

impl CheckStatus {
    fn label(self) -> &'static str {
        match self {
            CheckStatus::Ok => "ok",
            CheckStatus::Warning => "warn",
            CheckStatus::Fail => "fail",
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DoctorCheck {
    id: String,
    category: String,
    status: CheckStatus,
    summary: String,
    details: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    remediation: Option<String>,
}

impl DoctorCheck {
    fn new(id: &str, category: &str, status: CheckStatus, summary: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            category: category.into(),
            status,
            summary: summary.into(),
            details: Vec::new(),
            remediation: None,
        }
    }

    fn detail(mut self, detail: impl Into<String>) -> Self {
        self.details.push(detail.into());
        self
    }

    fn with_summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = summary.into();
        self
    }

    fn with_status(mut self, status: CheckStatus) -> Self {
        self.status = status;
        self
    }

    fn remediation(mut self, remediation: impl Into<String>) -> Self {
        self.remediation = Some(remediation.into());
        self
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DoctorReport {
    schema_version: u32,
    phoenix_version: String,
    generated_at: String,
    overall_status: CheckStatus,
    checks: Vec<DoctorCheck>,
}

pub async fn run(args: &DoctorArgs) -> anyhow::Result<i32> {
    let config_result = Config::load_with_options(ConfigLoadOptions::default());
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let report = build_report(&config_result, &cwd).await;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print!("{}", render_human(&report));
    }
    Ok(if report.overall_status == CheckStatus::Fail {
        1
    } else {
        0
    })
}

async fn build_report(config_result: &Result<Config, ConfigError>, cwd: &Path) -> DoctorReport {
    let config = config_result.as_ref().ok();
    let checks = vec![
        check_config(config_result),
        check_workspace(config, cwd),
        check_storage(config, cwd).await,
        check_models(config),
        check_models_reachable(config).await,
        check_server(config),
        check_identity(config, cwd).await,
        check_automations(config, cwd).await,
        check_plugin_registry(config).await,
        check_credentials(),
        check_service(config),
    ];
    DoctorReport {
        schema_version: 1,
        phoenix_version: env!("CARGO_PKG_VERSION").to_string(),
        generated_at: chrono::Utc::now().to_rfc3339(),
        overall_status: overall_status(&checks),
        checks,
    }
}

fn check_service(config: Option<&Config>) -> DoctorCheck {
    let Some(config) = config else {
        return DoctorCheck::new(
            "service.state",
            "service",
            CheckStatus::Warning,
            "the always-on service cannot be read without a configuration",
        )
        .remediation("Fix the configuration, then rerun `phoenix doctor`.");
    };
    let paths = crate::service::service_paths(config);
    let report = phoenix_supervisor::ServiceReport::read(&paths, config.service.autostart);
    let mut check = DoctorCheck::new(
        "service.state",
        "service",
        match report.state {
            phoenix_supervisor::ServiceState::Running => CheckStatus::Ok,
            phoenix_supervisor::ServiceState::CrashLooped => CheckStatus::Fail,
            phoenix_supervisor::ServiceState::Unknown => CheckStatus::Fail,
            phoenix_supervisor::ServiceState::Registered => CheckStatus::Warning,
            phoenix_supervisor::ServiceState::Stopped => CheckStatus::Warning,
        },
        format!("the always-on service is {}", report.state.as_str()),
    )
    .detail(format!("the journal is at {}", report.journal_path))
    .detail(format!("the logs are at {}", report.log_dir));
    if let Some(pid) = report.supervisor_pid {
        check = check.detail(format!("the supervisor is pid {pid}"));
    }
    if let Some(exit) = &report.last_exit {
        check = check.detail(format!(
            "the last server exit was {} after {}s",
            exit.describe(),
            exit.ran_seconds
        ));
    }
    if let Some(crash_loop) = &report.crash_loop {
        check = check.remediation(format!(
            "the server is in a crash loop: {}. Fix the cause, then run `phoenix service start`.",
            crash_loop.summary
        ));
    } else if report.state == phoenix_supervisor::ServiceState::Registered {
        check = check
            .remediation("The service is registered but not running. Run `phoenix service start`.");
    } else if report.state == phoenix_supervisor::ServiceState::Stopped {
        check = check.remediation(
            "The service is not running. Run `phoenix service install` to make it start by itself.",
        );
    }
    check
}

fn check_config(config_result: &Result<Config, ConfigError>) -> DoctorCheck {
    match config_result {
        Err(error) => DoctorCheck::new(
            "config.load",
            "config",
            CheckStatus::Fail,
            "configuration could not be loaded",
        )
        .detail(error.to_string())
        .remediation("Fix the reported configuration problem, then rerun `phoenix doctor`."),
        Ok(config) if config.providers.is_empty() => DoctorCheck::new(
            "config.load",
            "config",
            CheckStatus::Fail,
            "configuration loaded but no enabled providers are configured",
        )
        .detail("providers: <none>")
        .remediation("Add at least one [[providers]] entry with enabled = true."),
        Ok(config) => DoctorCheck::new(
            "config.load",
            "config",
            CheckStatus::Ok,
            "configuration loaded",
        )
        .detail(format!(
            "default model: {}",
            config.default_model.as_deref().unwrap_or("<none>")
        ))
        .detail(format!(
            "providers: {}",
            display_list(config.providers.iter().map(|p| p.id.as_str()))
        ))
        .detail(format!(
            "database: {}",
            config
                .database
                .surreal
                .endpoint
                .as_deref()
                .map(|endpoint| format!("endpoint {endpoint}"))
                .unwrap_or_else(|| format!(
                    "path {}",
                    config.database.surreal.path.as_deref().unwrap_or("<unset>")
                ))
        ))
        .detail(format!(
            "server: {}:{}",
            config.server.bind, config.server.port
        ))
        .detail(format!(
            "security: read_only={}, allow_shell={}, workspace_roots={}",
            config.security.read_only,
            config.security.allow_shell,
            config.security.workspace_roots.len()
        )),
    }
}

fn check_workspace(config: Option<&Config>, cwd: &Path) -> DoctorCheck {
    let mut check = DoctorCheck::new("workspace.roots", "workspace", CheckStatus::Ok, "");
    match std::fs::canonicalize(cwd) {
        Ok(canonical) => {
            check = check.detail(format!("working directory: {}", canonical.display()))
        }
        Err(error) => {
            return DoctorCheck::new(
                "workspace.roots",
                "workspace",
                CheckStatus::Fail,
                "working directory cannot be resolved",
            )
            .detail(format!("{}: {error}", cwd.display()))
            .remediation("Run phoenix from a directory that exists and is readable.");
        }
    }
    let roots = config
        .map(|config| config.security.workspace_roots.clone())
        .unwrap_or_default();
    if roots.is_empty() {
        return check
            .with_summary("no workspace roots configured (filesystem tools stay disabled)");
    }
    match PathJail::new(roots.clone()) {
        Ok(_) => {
            check = check.with_summary(format!("{} workspace root(s) jailed", roots.len()));
            for root in roots {
                check = check.detail(format!("root: {}", root.display()));
            }
            check
        }
        Err(error) => DoctorCheck::new(
            "workspace.roots",
            "workspace",
            CheckStatus::Fail,
            "workspace roots cannot be jailed",
        )
        .detail(error.to_string())
        .remediation("Point security.workspace_roots at existing directories and rerun."),
    }
}

fn datastore_is_held(error: &phoenix_storage_surrealdb::SurrealError) -> bool {
    matches!(error, phoenix_storage_surrealdb::SurrealError::Locked(_))
}

async fn check_storage(config: Option<&Config>, cwd: &Path) -> DoctorCheck {
    if let Some(config) = config {
        if config.database.engine == phoenix_config::DatabaseEngine::Surreal {
            let surreal = match phoenix_storage_surrealdb::SurrealConfig::from_settings(
                &config.database.surreal,
            ) {
                Ok(surreal) => surreal,
                Err(error) => {
                    return DoctorCheck::new(
                        "storage.open",
                        "storage",
                        CheckStatus::Fail,
                        "SurrealDB configuration is invalid",
                    )
                    .detail(error);
                }
            };
            return match phoenix_storage_surrealdb::SurrealEngine::open(&surreal).await {
                Ok(_) => DoctorCheck::new(
                    "storage.open",
                    "storage",
                    CheckStatus::Ok,
                    "SurrealDB connected and Phoenix schema is current",
                )
                .detail(format!("endpoint: {}", surreal.endpoint.as_url()))
                .detail(format!(
                    "namespace/database: {}/{}",
                    surreal.namespace, surreal.database
                )),
                Err(error) if datastore_is_held(&error) => DoctorCheck::new(
                    "storage.open",
                    "storage",
                    CheckStatus::Warning,
                    "the embedded datastore is held by another Phoenix process",
                )
                .detail(format!("endpoint: {}", surreal.endpoint.as_url()))
                .detail(error.to_string())
                .remediation(
                    "This is expected while `phoenix serve` runs: a SurrealKV directory allows \
                     exactly one process. Stop the service to inspect it from this command, or \
                     configure a shared SurrealDB server endpoint for concurrent access.",
                ),
                Err(error) => {
                    let remediation = match &error {
                        phoenix_storage_surrealdb::SurrealError::Connect(_) => {
                            "Check that the SurrealDB server is running and reachable, that a \
                             non-loopback endpoint uses wss:// with database.surreal username and \
                             password, and that the namespace and database exist."
                        }
                        _ => {
                            "Check the local datastore path or SurrealDB endpoint and credentials."
                        }
                    };
                    DoctorCheck::new(
                        "storage.open",
                        "storage",
                        CheckStatus::Fail,
                        "SurrealDB could not be opened",
                    )
                    .detail(error.to_string())
                    .remediation(remediation)
                }
            };
        }
    }
    let configured = config
        .map(|config| config.database.url.clone())
        .unwrap_or_else(|| "phoenix.db".to_string());
    let path = PathBuf::from(&configured);
    let path = if path.is_absolute() {
        path
    } else {
        cwd.join(path)
    };
    let check = DoctorCheck::new("storage.open", "storage", CheckStatus::Ok, "")
        .detail(format!("path: {}", path.display()));
    if !path.exists() {
        return check
            .with_status(CheckStatus::Warning)
            .with_summary("database does not exist yet; the first run creates it");
    }
    match Store::new(&path) {
        Ok(_) => check.with_summary("database opened and migrations applied"),
        Err(error) => DoctorCheck::new(
            "storage.open",
            "storage",
            CheckStatus::Fail,
            "database could not be opened",
        )
        .detail(format!("path: {}", path.display()))
        .detail(error.to_string())
        .remediation("Check that the database file and its directory are writable."),
    }
}

fn check_models(config: Option<&Config>) -> DoctorCheck {
    let Some(config) = config else {
        return DoctorCheck::new(
            "models.default",
            "models",
            CheckStatus::Warning,
            "skipped: configuration could not be loaded",
        );
    };
    let check = DoctorCheck::new("models.default", "models", CheckStatus::Ok, "")
        .detail(format!("models configured: {}", config.models.len()));
    match config.default_model.as_deref() {
        None => check
            .with_status(CheckStatus::Warning)
            .with_summary("no default model configured; pass -m/--model per run"),
        Some(id) => match config.models.iter().find(|model| model.id == id) {
            Some(model) => check.with_summary(format!(
                "default model `{}` routed through provider `{}`",
                model.id, model.provider
            )),
            None => DoctorCheck::new(
                "models.default",
                "models",
                CheckStatus::Fail,
                format!("default model `{id}` is not in the models list"),
            )
            .remediation("Fix `default_model` or add the matching [[models]] entry."),
        },
    }
}

/// This probe reads each provider's model catalogue (`GET /models`); it never
/// exercises inference (`chat/completions`). The label and every summary must
/// say so, otherwise `ok` is mistaken for "ready to serve runs".
const MODELS_CATALOGUE_CHECK_ID: &str = "models.catalogue_reachable";
const MODELS_CHECK_SCOPE: &str = "catalogue read only; inference (chat/completions) is not probed";

fn models_catalogue_check(status: CheckStatus, summary: impl Into<String>) -> DoctorCheck {
    DoctorCheck::new(MODELS_CATALOGUE_CHECK_ID, "models", status, summary)
        .detail(MODELS_CHECK_SCOPE)
}

async fn check_models_reachable(config: Option<&Config>) -> DoctorCheck {
    let Some(config) = config else {
        return models_catalogue_check(
            CheckStatus::Warning,
            "skipped: configuration could not be loaded",
        );
    };
    let enabled_providers: Vec<&phoenix_config::ProviderConfig> = config
        .providers
        .iter()
        .filter(|provider| provider.enabled)
        .collect();
    if enabled_providers.is_empty() {
        return models_catalogue_check(
            CheckStatus::Warning,
            "no provider is enabled; no catalogue can be read",
        );
    }
    let router = match phoenix_models::build_router(config, None, None) {
        Ok(router) => router,
        Err(error) => {
            return models_catalogue_check(
                CheckStatus::Fail,
                "the model router could not be built from the configuration",
            )
            .detail(error.to_string());
        }
    };
    let discovery = match tokio::time::timeout(
        std::time::Duration::from_secs(20),
        router.discover_provider_models(),
    )
    .await
    {
        Ok(discovery) => discovery,
        Err(_) => {
            return models_catalogue_check(
                CheckStatus::Warning,
                "the providers did not answer the catalogue read within 20s",
            )
            .remediation(
                "Rerun doctor when the catalogue read completes; inference is not probed.",
            );
        }
    };
    let mut reachable = Vec::new();
    let mut unreachable = Vec::new();
    for entry in &discovery {
        if entry.ok {
            reachable.push(format!(
                "{} ({} models)",
                entry.provider,
                entry.models.len()
            ));
        } else {
            unreachable.push(format!(
                "{}: {}",
                entry.provider,
                entry.error.as_deref().unwrap_or("unreachable")
            ));
        }
    }
    let check = models_catalogue_check(CheckStatus::Ok, "")
        .detail(format!("reachable: {}", reachable.join(", ")));
    if unreachable.is_empty() {
        return check.with_summary("every enabled provider answered its catalogue read");
    }
    if reachable.is_empty() {
        return models_catalogue_check(
            CheckStatus::Fail,
            "no enabled provider answered its catalogue read",
        )
        .detail(format!("unreachable: {}", unreachable.join("; ")))
        .remediation("Check the provider status page or the API keys, then rerun doctor; inference is not probed.");
    }
    check
        .with_status(CheckStatus::Warning)
        .with_summary("some providers did not answer their catalogue read")
        .detail(format!("unreachable: {}", unreachable.join("; ")))
}

async fn check_identity(config: Option<&Config>, cwd: &Path) -> DoctorCheck {
    let Some(config) = config else {
        return DoctorCheck::new(
            "identity.accounts",
            "identity",
            CheckStatus::Warning,
            "skipped: configuration could not be loaded",
        );
    };
    let check = DoctorCheck::new("identity.accounts", "identity", CheckStatus::Ok, "")
        .detail(format!("authentication enabled: {}", config.auth.enabled));
    if !config.auth.enabled {
        return check.with_status(CheckStatus::Warning).with_summary(
            "authentication is disabled; every API caller is treated as the operator",
        );
    }
    if config.database.engine == phoenix_config::DatabaseEngine::Surreal {
        let surreal =
            match phoenix_storage_surrealdb::SurrealConfig::from_settings(&config.database.surreal)
            {
                Ok(surreal) => surreal,
                Err(error) => {
                    return DoctorCheck::new(
                        "identity.accounts",
                        "identity",
                        CheckStatus::Fail,
                        "SurrealDB configuration is invalid",
                    )
                    .detail(error);
                }
            };
        let repositories = match phoenix_storage_surrealdb::SurrealRepositories::open(
            &surreal,
            phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
        )
        .await
        {
            Ok(repositories) => repositories,
            Err(error) if datastore_is_held(&error) => {
                return check
                        .with_status(CheckStatus::Warning)
                        .with_summary(
                            "the identity store is held by another Phoenix process; stop the service to inspect accounts here",
                        )
                        .detail(error.to_string());
            }
            Err(error) => {
                return DoctorCheck::new(
                    "identity.accounts",
                    "identity",
                    CheckStatus::Fail,
                    "the identity store could not be opened",
                )
                .detail(error.to_string());
            }
        };
        let users = match repositories.identity.list_users().await {
            Ok(users) => users,
            Err(error) => {
                return DoctorCheck::new(
                    "identity.accounts",
                    "identity",
                    CheckStatus::Fail,
                    "the account list could not be read",
                )
                .detail(error.to_string());
            }
        };
        return identity_accounts_result(check, users);
    }
    let configured = config.database.url.clone();
    let path = PathBuf::from(&configured);
    let path = if path.is_absolute() {
        path
    } else {
        cwd.join(path)
    };
    if !path.exists() {
        return check.with_status(CheckStatus::Warning).with_summary(
            "database does not exist yet; run `phoenix auth init` after the first start",
        );
    }
    let store = match Store::new(&path) {
        Ok(store) => store,
        Err(error) => {
            return DoctorCheck::new(
                "identity.accounts",
                "identity",
                CheckStatus::Fail,
                "the identity store could not be opened",
            )
            .detail(error.to_string());
        }
    };
    let users = match store.list_users().await {
        Ok(users) => users,
        Err(error) => {
            return DoctorCheck::new(
                "identity.accounts",
                "identity",
                CheckStatus::Fail,
                "the account list could not be read",
            )
            .detail(error.to_string());
        }
    };
    identity_accounts_result(check, users)
}

fn identity_accounts_result(
    check: DoctorCheck,
    users: Vec<phoenix_storage_surrealdb::UserRow>,
) -> DoctorCheck {
    if users.is_empty() {
        return check
            .with_status(CheckStatus::Fail)
            .with_summary(
                "authentication is enabled but no account exists; every request will be rejected",
            )
            .remediation("Run `phoenix auth init` to create the first owner account.");
    }
    check
        .with_summary(format!("{} account(s) registered", users.len()))
        .detail(format!(
            "roles: {}",
            users
                .iter()
                .flat_map(|user| user.roles.iter())
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ))
}

fn check_server(config: Option<&Config>) -> DoctorCheck {
    let Some(config) = config else {
        return DoctorCheck::new(
            "server.bind",
            "server",
            CheckStatus::Warning,
            "skipped: configuration could not be loaded",
        );
    };
    let bind = config.server.bind.trim();
    let loopback = match bind.parse::<std::net::IpAddr>() {
        Ok(ip) => ip.is_loopback(),
        Err(_) => bind.eq_ignore_ascii_case("localhost"),
    };
    let check = DoctorCheck::new("server.bind", "server", CheckStatus::Ok, "")
        .detail(format!("bind: {bind}:{}", config.server.port))
        .detail(format!(
            "api token configured: {}",
            config.server.api_token.is_some()
        ));
    if loopback {
        check.with_summary("server binds to loopback")
    } else {
        DoctorCheck::new(
            "server.bind",
            "server",
            CheckStatus::Warning,
            "server bind is not loopback",
        )
        .detail(format!("bind: {bind}:{}", config.server.port))
        .remediation("Bind to 127.0.0.1 unless HTTP authentication and owner isolation exist.")
    }
}

async fn check_automations(config: Option<&Config>, cwd: &Path) -> DoctorCheck {
    let Some(config) = config else {
        return DoctorCheck::new(
            "automations.scheduler",
            "automations",
            CheckStatus::Warning,
            "skipped: configuration could not be loaded",
        );
    };
    let check = DoctorCheck::new("automations.scheduler", "automations", CheckStatus::Ok, "")
        .detail(format!("scheduler enabled: {}", config.automations.enabled))
        .detail(format!(
            "tick interval: {} second(s)",
            config.automations.tick_seconds
        ));
    if !config.automations.enabled {
        return check
            .with_status(CheckStatus::Warning)
            .with_summary("the automation scheduler is disabled; scheduled work will not run");
    }
    if config.database.engine == phoenix_config::DatabaseEngine::Surreal {
        let surreal =
            match phoenix_storage_surrealdb::SurrealConfig::from_settings(&config.database.surreal)
            {
                Ok(surreal) => surreal,
                Err(error) => {
                    return DoctorCheck::new(
                        "automations.scheduler",
                        "automations",
                        CheckStatus::Fail,
                        "SurrealDB configuration is invalid",
                    )
                    .detail(error);
                }
            };
        let repositories = match phoenix_storage_surrealdb::SurrealRepositories::open(
            &surreal,
            phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
        )
        .await
        {
            Ok(repositories) => repositories,
            Err(error) if datastore_is_held(&error) => {
                return check
                        .with_status(CheckStatus::Warning)
                        .with_summary(
                            "the automation store is held by another Phoenix process; stop the service to read the schedule here",
                        )
                        .detail(error.to_string());
            }
            Err(error) => {
                return DoctorCheck::new(
                    "automations.scheduler",
                    "automations",
                    CheckStatus::Fail,
                    "the automation store could not be opened",
                )
                .detail(error.to_string());
            }
        };
        let jobs = match repositories
            .automations
            .list_automations(None, true, 500)
            .await
        {
            Ok(jobs) => jobs,
            Err(error) => {
                return DoctorCheck::new(
                    "automations.scheduler",
                    "automations",
                    CheckStatus::Fail,
                    "the scheduled automations could not be read",
                )
                .detail(error.to_string());
            }
        };
        return automation_check_result(check, jobs);
    }
    let configured = config.database.url.clone();
    let path = PathBuf::from(&configured);
    let path = if path.is_absolute() {
        path
    } else {
        cwd.join(path)
    };
    if !path.exists() {
        return check.with_summary("the scheduler is on; no automations are scheduled yet");
    }
    let store = match Store::new(&path) {
        Ok(store) => store,
        Err(error) => {
            return DoctorCheck::new(
                "automations.scheduler",
                "automations",
                CheckStatus::Fail,
                "the automation store could not be opened",
            )
            .detail(error.to_string());
        }
    };
    let jobs = match store.list_automations(None, true, 500).await {
        Ok(jobs) => jobs,
        Err(error) => {
            return DoctorCheck::new(
                "automations.scheduler",
                "automations",
                CheckStatus::Fail,
                "the scheduled automations could not be read",
            )
            .detail(error.to_string());
        }
    };
    automation_check_result(check, jobs)
}

fn automation_check_result(
    check: DoctorCheck,
    jobs: Vec<phoenix_storage_surrealdb::AutomationRow>,
) -> DoctorCheck {
    let enabled = jobs.iter().filter(|job| job.enabled).count();
    let auto_disabled = jobs
        .iter()
        .filter(|job| !job.enabled && job.state_json.contains("auto_disabled"))
        .count();
    let mut check = check.with_summary(format!(
        "{enabled} of {} automation(s) are scheduled",
        jobs.len()
    ));
    for job in jobs.iter().filter(|job| !job.enabled) {
        check = check.detail(format!("disabled: {} ({})", job.name, job.id));
    }
    if auto_disabled > 0 {
        check = check.with_status(CheckStatus::Warning).detail(format!(
            "{auto_disabled} automation(s) were auto-disabled after repeated failures"
        ));
    }
    check
}

async fn check_plugin_registry(config: Option<&Config>) -> DoctorCheck {
    let Some(config) = config else {
        return DoctorCheck::new(
            "plugins.registry",
            "plugins",
            CheckStatus::Warning,
            "the plugin registry cannot be read without a configuration",
        )
        .remediation("Fix the configuration, then rerun `phoenix doctor`.");
    };
    // Activations and grants are canonical SurrealDB state; package artifacts
    // stay on disk under `<registry_root>/packages/<id>`.
    let (store, _cleanup) = match crate::exec::open_store(config, false).await {
        Ok(opened) => opened,
        Err(error) => {
            return DoctorCheck::new(
                "plugins.registry",
                "plugins",
                CheckStatus::Warning,
                "the plugin registry state is not reachable",
            )
            .detail(error.to_string())
            .remediation("Start the shared SurrealDB service, then rerun `phoenix doctor`.");
        }
    };
    let state_store = std::sync::Arc::new(
        phoenix_storage_surrealdb::SurrealPluginStateStore::new(
            store.repositories().unification.clone(),
            phoenix_config::local_owner_scope(),
            tokio::runtime::Handle::current(),
        ),
    );
    let registry = phoenix_plugins::Registry::new(crate::plugins::registry_root(), state_store);
    let mut check = DoctorCheck::new("plugins.registry", "plugins", CheckStatus::Ok, "")
        .detail(format!("registry: {}", registry.root().display()));
    let packages = match registry.packages() {
        Ok(packages) => packages,
        Err(error) => {
            return DoctorCheck::new(
                "plugins.registry",
                "plugins",
                CheckStatus::Fail,
                "the plugin registry could not be read",
            )
            .detail(error.to_string())
            .remediation("Check that the plugin state in SurrealDB is readable.");
        }
    };
    let enabled = packages.iter().filter(|package| package.enabled).count();
    for package in &packages {
        check = check.detail(format!(
            "package: {} (version {}, {})",
            package.manifest.id,
            package.manifest.version,
            if package.enabled {
                "enabled"
            } else {
                "disabled"
            }
        ));
    }
    check.with_summary(format!(
        "{enabled} of {} plugin package(s) are enabled",
        packages.len()
    ))
}

fn check_credentials() -> DoctorCheck {
    let mut check = DoctorCheck::new("models.credentials", "models", CheckStatus::Ok, "");
    let detected = crate::onboard::detected_credential_sources();
    for (env, provider) in &detected {
        check = check.detail(format!("{provider}: {env} is set"));
    }
    if detected.is_empty() {
        return check
            .with_status(CheckStatus::Warning)
            .with_summary("no provider credential was found in the environment");
    }
    check.with_summary(format!(
        "{} provider credential(s) available",
        detected.len()
    ))
}

fn overall_status(checks: &[DoctorCheck]) -> CheckStatus {
    if checks.iter().any(|check| check.status == CheckStatus::Fail) {
        CheckStatus::Fail
    } else if checks
        .iter()
        .any(|check| check.status == CheckStatus::Warning)
    {
        CheckStatus::Warning
    } else {
        CheckStatus::Ok
    }
}

fn render_human(report: &DoctorReport) -> String {
    let mut out = String::new();
    out.push_str(&format!("phoenix doctor (v{})\n\n", report.phoenix_version));
    for check in &report.checks {
        out.push_str(&format!(
            "{:<5} {:<20} {}\n",
            check.status.label(),
            check.id,
            check.summary
        ));
        for detail in &check.details {
            out.push_str(&format!("      - {detail}\n"));
        }
        if let Some(remediation) = &check.remediation {
            out.push_str(&format!("      -> {remediation}\n"));
        }
    }
    let counts = |status: CheckStatus| report.checks.iter().filter(|c| c.status == status).count();
    out.push_str(&format!(
        "\noverall: {} ({} ok, {} warnings, {} failed)\n",
        report.overall_status.label(),
        counts(CheckStatus::Ok),
        counts(CheckStatus::Warning),
        counts(CheckStatus::Fail)
    ));
    out
}

fn display_list<'a>(items: impl Iterator<Item = &'a str>) -> String {
    let items = items.collect::<Vec<_>>();
    if items.is_empty() {
        "<none>".to_string()
    } else {
        items.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_config::ports;

    fn test_config(dir: &Path) -> Config {
        Config {
            providers: vec![phoenix_config::ProviderConfig {
                id: "local".into(),
                enabled: true,
                ..Default::default()
            }],
            models: vec![phoenix_config::ModelConfig {
                id: "test-model".into(),
                provider: "local".into(),
                model: "test-model".into(),
                ..Default::default()
            }],
            default_model: Some("test-model".into()),
            database: phoenix_config::DatabaseConfig {
                url: dir.join("phoenix.db").display().to_string(),
                ..Default::default()
            },
            server: phoenix_config::ServerConfig {
                bind: "127.0.0.1".into(),
                port: ports::phoenix_port(),
                ..Default::default()
            },
            ..Config::default()
        }
    }

    fn status_of<'a>(report: &'a DoctorReport, id: &str) -> &'a DoctorCheck {
        report
            .checks
            .iter()
            .find(|check| check.id == id)
            .unwrap_or_else(|| panic!("missing check {id}"))
    }
    #[tokio::test]
    async fn healthy_environment_reports_no_failures() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = test_config(dir.path());
        config.security.workspace_roots = vec![dir.path().to_path_buf()];
        config.database.surreal.path =
            Some(dir.path().join("healthy.surrealdb").display().to_string());
        config.database.surreal.endpoint = None;

        let report = build_report(&Ok(config), dir.path()).await;
        assert_ne!(report.overall_status, CheckStatus::Fail);
        for id in [
            "config.load",
            "workspace.roots",
            "storage.open",
            "models.default",
            "server.bind",
        ] {
            assert_eq!(status_of(&report, id).status, CheckStatus::Ok, "{id}");
        }
        assert!(status_of(&report, "workspace.roots")
            .summary
            .contains("workspace root(s) jailed"));
        assert!(status_of(&report, "storage.open")
            .summary
            .contains("SurrealDB connected"));
    }
    #[tokio::test]
    async fn missing_configuration_fails_the_report() {
        let dir = tempfile::tempdir().unwrap();
        let error = ConfigError::NotFound(vec![PathBuf::from("phoenix.toml")]);
        let report = build_report(&Err(error), dir.path()).await;

        assert_eq!(report.overall_status, CheckStatus::Fail);
        assert_eq!(status_of(&report, "config.load").status, CheckStatus::Fail);
        assert_eq!(
            status_of(&report, "storage.open").status,
            CheckStatus::Warning
        );
        assert_eq!(
            status_of(&report, "models.default").status,
            CheckStatus::Warning
        );
        assert_eq!(
            status_of(&report, "server.bind").status,
            CheckStatus::Warning
        );
        assert_eq!(
            status_of(&report, "workspace.roots").status,
            CheckStatus::Ok
        );
    }
    #[tokio::test]
    async fn non_loopback_server_bind_warns() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = test_config(dir.path());
        config.server.bind = "0.0.0.0".into();
        let report = build_report(&Ok(config), dir.path()).await;
        assert_eq!(
            status_of(&report, "server.bind").status,
            CheckStatus::Warning
        );
        assert_ne!(report.overall_status, CheckStatus::Fail);
    }
    #[tokio::test]
    async fn json_report_is_camel_cased_and_schema_versioned() {
        let dir = tempfile::tempdir().unwrap();
        let report = build_report(&Ok(test_config(dir.path())), dir.path()).await;
        let value = serde_json::to_value(&report).unwrap();
        assert_eq!(value["schemaVersion"], 1);
        assert!(value["generatedAt"].is_string());
        assert!(value["phoenixVersion"].is_string());
        assert!(value["overallStatus"].is_string());
        let first = &value["checks"][0];
        assert!(first["id"].is_string());
        assert!(first["category"].is_string());
        assert!(first["status"].is_string());
        assert!(first["summary"].is_string());
        assert!(first["details"].is_array());
        assert_eq!(first["id"], "config.load");
    }
    #[tokio::test]
    async fn human_output_lists_checks_and_overall_counts() {
        let dir = tempfile::tempdir().unwrap();
        let report = build_report(&Ok(test_config(dir.path())), dir.path()).await;
        let text = render_human(&report);
        assert!(text.starts_with("phoenix doctor (v"));
        for id in [
            "config.load",
            "workspace.roots",
            "storage.open",
            "models.default",
            "server.bind",
        ] {
            assert!(text.contains(id), "missing {id} in: {text}");
        }
        assert!(text.contains("overall:"));
    }
    #[tokio::test]
    async fn models_check_label_matches_a_catalogue_probe() {
        let missing = check_models_reachable(None).await;
        assert_eq!(missing.id, MODELS_CATALOGUE_CHECK_ID);
        assert!(
            missing.id.contains("catalogue"),
            "the id must name the probe actually performed: {}",
            missing.id
        );
        assert!(
            missing
                .details
                .iter()
                .any(|detail| detail == MODELS_CHECK_SCOPE),
            "the check must declare its limited scope: {:?}",
            missing.details
        );

        let config = Config {
            providers: Vec::new(),
            ..Config::default()
        };
        let disabled = check_models_reachable(Some(&config)).await;
        assert_eq!(disabled.id, MODELS_CATALOGUE_CHECK_ID);
        assert!(
            disabled.summary.contains("catalogue"),
            "the summary must name the probe: {}",
            disabled.summary
        );
        assert!(
            !disabled.summary.contains("run"),
            "the summary must not assert run readiness: {}",
            disabled.summary
        );
    }
}
