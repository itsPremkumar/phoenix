use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::Result;
use phoenix_config::Config;
use phoenix_storage_surrealdb::BoardRepository;
use serde_json::json;
use tokio::process::Command;

const CLI_PROBE_TIMEOUT: Duration = Duration::from_secs(90);

const API_PROBE_TIMEOUT: Duration = Duration::from_secs(15);

const DEEP_PROBE_TIMEOUT: Duration = Duration::from_secs(240);

const AUTOMATION_WINDOW: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Ok,
    Off,
    Skip,
    Fail,
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Status::Ok => "working",
            Status::Off => "off",
            Status::Skip => "skipped",
            Status::Fail => "FAIL",
        }
    }
}

struct Row {
    layer: &'static str,
    name: String,
    status: Status,
    detail: String,
    elapsed: Duration,
}

impl Row {
    fn new(
        layer: &'static str,
        name: impl AsRef<str>,
        status: Status,
        detail: impl Into<String>,
        elapsed: Duration,
    ) -> Self {
        Self {
            layer,
            name: name.as_ref().to_string(),
            status,
            detail: detail.into(),
            elapsed,
        }
    }

    fn print(&self) {
        println!(
            "{:<5} {:<28} {:<9} {:>7.1}s  {}",
            self.layer,
            self.name,
            self.status.label(),
            self.elapsed.as_secs_f32(),
            first_line(&self.detail),
        );
    }

    fn json(&self) -> serde_json::Value {
        json!({
            "layer": self.layer,
            "name": self.name,
            "status": self.status.label(),
            "elapsed_ms": self.elapsed.as_millis() as u64,
            "detail": self.detail,
        })
    }
}

fn first_line(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let mut end = line
        .char_indices()
        .map(|(index, _)| index)
        .nth(160)
        .unwrap_or(line.len());
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    line[..end].to_string()
}

const CLI_PROBES: &[&[&str]] = &[
    &["features"],
    &["models", "list"],
    &["plugins", "list"],
    &["mcp", "list"],
    &["threads", "list"],
    &["sessions", "list"],
    &["jobs", "list"],
    QUEUE_PROBE_ARGS,
    &["automations", "list"],
    &["kanban", "list"],
    &["board", "list"],
    &["skills", "list"],
    &["memory", "list"],
    &["artifacts", "list"],
    &["effects", "list"],
    &["estop", "status"],
    &["audit", "list"],
    &["evolution", "list"],
    &["captures", "list"],
    &["worktree", "list"],
    &["checkpoint", "list"],
    &["sandbox", "status"],
    &["service", "status"],
];

const API_PROBES: &[&str] = &[
    "/api/features",
    "/api/ops/status",
    "/api/ops/readiness",
    "/api/ops/runtime",
    "/api/ops/event-loop",
    "/api/system/vitals",
    "/api/system/capabilities",
    "/api/system/alerts",
    "/api/threads",
    "/api/goals",
    "/api/proactive/candidates",
    "/api/memory/records",
    "/api/automations",
    "/api/runs",
    "/api/tools",
    "/api/brain/files",
];

const DELIBERATE_OFF: &[(&str, &str)] = &[
    (
        "image_generation",
        "reaches a paid provider; deliberately off",
    ),
    ("tts", "sends audio to a provider; deliberately off"),
    ("stt", "sends audio to a provider; deliberately off"),
    (
        "otel",
        "no collector endpoint configured; enable when traces are wanted",
    ),
    ("channels", "messaging channels were not ported, by request"),
];

struct Service {
    base: String,
    client: reqwest::Client,
    /// Bearer credential resolved through the CLI's existing mechanism
    /// (`server.api_token`, else the stored `phoenix auth login` session).
    credential: Option<String>,
    auth_required: bool,
}

impl Service {
    fn api(&self, path: &str) -> String {
        format!("{}{}", self.base, path)
    }

    /// Every request goes through here so no probe can bypass the credential.
    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let request = self.client.request(method, self.api(path));
        match self.credential.as_deref() {
            Some(token) => request.bearer_auth(token),
            None => request,
        }
    }

    /// Read a JSON body, keeping the HTTP status and body on failure so an
    /// unreadable answer is never mistaken for an absent or empty one.
    async fn get_json(&self, path: &str) -> Result<serde_json::Value, String> {
        let response = self
            .request(reqwest::Method::GET, path)
            .send()
            .await
            .map_err(|error| format!("the request did not reach the service: {error}"))?;
        let status = response.status();
        let body = response.text().await.map_err(|error| {
            format!("HTTP {status}: the answer body could not be read: {error}")
        })?;
        if !status.is_success() {
            return Err(format!("HTTP {status}: {}", first_line(&body)));
        }
        serde_json::from_str(&body)
            .map_err(|error| format!("the answer was not JSON ({error}): {}", first_line(&body)))
    }
}

/// Why the HTTP-backed probes can or cannot run, kept distinct so an
/// authentication refusal is never reported as an unreachable service.
enum ServiceDiscovery {
    Answering(Service),
    Unauthorized,
    Unreachable(String),
}

async fn discover_service(config: &Config) -> Result<ServiceDiscovery> {
    let base = crate::config::server_base_url(config);
    let credential = crate::config::api_credential(config)?;
    let client = match reqwest::Client::builder()
        .timeout(API_PROBE_TIMEOUT)
        .build()
    {
        Ok(client) => client,
        Err(error) => {
            return Ok(ServiceDiscovery::Unreachable(format!(
                "cannot build the HTTP client: {error}"
            )))
        }
    };
    let service = Service {
        base,
        client,
        credential,
        auth_required: config.auth.enabled,
    };
    Ok(
        match service
            .request(reqwest::Method::GET, "/api/ops/status")
            .send()
            .await
        {
            Ok(response) if response.status().is_success() => ServiceDiscovery::Answering(service),
            Ok(response) if matches!(response.status().as_u16(), 401 | 403) => {
                ServiceDiscovery::Unauthorized
            }
            Ok(response) => ServiceDiscovery::Unreachable(format!(
                "the service answered HTTP {}",
                response.status()
            )),
            Err(error) => ServiceDiscovery::Unreachable(error.to_string()),
        },
    )
}

fn service_auth_note(service: &Service) -> String {
    if service.credential.is_some() {
        "the always-on service answers (the CLI sent its resolved credential)".to_string()
    } else if service.auth_required {
        "the always-on service answers but this CLI holds no credential".to_string()
    } else {
        "the always-on service answers ([auth] is disabled, so no credential was needed)"
            .to_string()
    }
}

async fn newest_thread_from_store(config: &Config) -> Option<String> {
    let surreal =
        phoenix_storage_surrealdb::SurrealConfig::from_settings(&config.database.surreal).ok()?;
    let repositories = phoenix_storage_surrealdb::SurrealRepositories::open(
        &surreal,
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
    )
    .await
    .ok()?;
    let threads = repositories.conversations.list_threads(1).await.ok()?;
    threads.into_iter().next().map(|thread| thread.id)
}

/// Names of the probes that write to the target service. They only run when
/// the operator acknowledges that the target is disposable staging.
const MUTATING_PROBES: &[&str] = &[
    "memory-roundtrip",
    "memory-reinforcement",
    "thread-roundtrip",
];

const MUTATING_DEEP_PROBES: &[&str] = &["automation-fires", "agent-turn"];

/// The board probe writes through the shared datastore, so it is gated by the
/// same acknowledgement but reported by `probe_store_and_board`.
const MUTATING_BOARD_PROBE: &str = "board-roundtrip";

const MUTATING_ACK: &str = "mutating probe; pass --allow-mutating-probes after confirming the target is disposable staging";

/// Record one SKIPPED row per mutating probe instead of running it.
fn skip_mutating_probes(rows: &mut Vec<Row>, names: &[&str]) {
    for name in names {
        rows.push(Row::new(
            "probe",
            *name,
            Status::Skip,
            MUTATING_ACK,
            Duration::ZERO,
        ));
    }
}

pub async fn run(json: bool, deep: bool, allow_mutating_probes: bool) -> Result<i32> {
    // An unreadable phoenix.toml is an error, not "use the defaults": the
    // probes would then check the wrong port, paths and tool switches.
    let config = crate::config::load_config()?;
    let mut rows: Vec<Row> = Vec::new();

    let service = match discover_service(&config).await? {
        ServiceDiscovery::Answering(service) => {
            let note = service_auth_note(&service);
            rows.push(Row::new("api", "service", Status::Ok, note, Duration::ZERO));
            Some(service)
        }
        ServiceDiscovery::Unauthorized => {
            rows.push(Row::new(
                "api",
                "service",
                Status::Skip,
                "the service answers but refused this CLI (HTTP 401/403): run `phoenix auth login` or configure server.api_token",
                Duration::ZERO,
            ));
            rows.push(Row::new(
                "api",
                "http-probes",
                Status::Skip,
                "the service requires a credential this CLI does not hold",
                Duration::ZERO,
            ));
            None
        }
        ServiceDiscovery::Unreachable(reason) => {
            rows.push(Row::new(
                "api",
                "service",
                Status::Fail,
                format!(
                    "the always-on service is not answering ({reason}); start it with `phoenix service start`"
                ),
                Duration::ZERO,
            ));
            rows.push(Row::new(
                "api",
                "http-probes",
                Status::Skip,
                "the service is not answering, so no HTTP probe could run",
                Duration::ZERO,
            ));
            None
        }
    };

    let probe_thread = newest_thread_from_store(&config).await;

    probe_cli_surfaces(&config, probe_thread.as_deref(), &mut rows).await;
    if let Some(service) = &service {
        probe_api_families(service, &mut rows).await;
        probe_tool_families(service, &config, &mut rows).await;
        probe_feature_report(service, &config, &mut rows).await;
        if allow_mutating_probes {
            probe_memory_roundtrip(service, &mut rows).await;
            probe_memory_reinforcement(service, &mut rows).await;
            probe_thread_roundtrip(service, &mut rows).await;
        } else {
            skip_mutating_probes(&mut rows, MUTATING_PROBES);
        }
        if deep {
            if allow_mutating_probes {
                probe_automation_fires(service, &mut rows).await;
                probe_agent_turn(service, &mut rows).await;
            } else {
                skip_mutating_probes(&mut rows, MUTATING_DEEP_PROBES);
            }
        }
    }
    probe_store_and_board(&config, allow_mutating_probes, &mut rows).await;

    let failed = rows.iter().filter(|row| row.status == Status::Fail).count();
    let off = rows.iter().filter(|row| row.status == Status::Off).count();
    let skipped = rows.iter().filter(|row| row.status == Status::Skip).count();

    if json {
        let payload = json!({
            "probes": rows.len(),
            "failed": failed,
            "skipped": skipped,
            "off": off,
            "rows": rows.iter().map(Row::json).collect::<Vec<_>>(),
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
    } else {
        for row in &rows {
            row.print();
        }
        println!(
            "\n{} probes, {} failed, {} skipped, {} off on purpose",
            rows.len(),
            failed,
            skipped,
            off
        );
    }
    Ok(if failed > 0 { 1 } else { 0 })
}

async fn probe_cli_surfaces(config: &Config, probe_thread: Option<&str>, rows: &mut Vec<Row>) {
    let program = match std::env::current_exe() {
        Ok(program) => program,
        Err(error) => {
            rows.push(Row::new(
                "cli",
                "cli-surfaces",
                Status::Fail,
                format!("cannot locate this binary: {error}"),
                Duration::ZERO,
            ));
            return;
        }
    };
    for probe in CLI_PROBES {
        let started = Instant::now();
        if *probe == QUEUE_PROBE_ARGS {
            let Some(thread) = probe_thread else {
                rows.push(Row::new(
                    "cli",
                    "queue",
                    Status::Off,
                    "no thread exists to read the queue of",
                    started.elapsed(),
                ));
                continue;
            };
            let arguments = vec![
                "queue".to_string(),
                thread.to_string(),
                "--list".to_string(),
            ];
            let (status, detail) = run_cli_probe(&program, &arguments).await;
            rows.push(Row::new("cli", "queue", status, detail, started.elapsed()));
            continue;
        }
        let arguments: Vec<String> = probe.iter().map(|arg| (*arg).to_string()).collect();
        let (status, detail) = run_cli_probe(&program, &arguments).await;
        rows.push(Row::new(
            "cli",
            probe.join(" "),
            status,
            detail,
            started.elapsed(),
        ));
    }
    let _ = config;
}

const QUEUE_PROBE_ARGS: &[&str] = &["queue"];

async fn run_cli_probe(program: &std::path::Path, arguments: &[String]) -> (Status, String) {
    let mut command = Command::new(program);
    command
        .args(arguments)
        .kill_on_drop(true)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return (Status::Fail, format!("cannot run the probe: {error}")),
    };
    let output = match wait_cli_probe(child, CLI_PROBE_TIMEOUT).await {
        Ok(output) => output,
        Err(CliProbeWaitError::Timeout) => {
            return (
                Status::Fail,
                format!(
                    "the surface did not finish in {}s",
                    CLI_PROBE_TIMEOUT.as_secs()
                ),
            )
        }
        Err(CliProbeWaitError::Wait(error)) => {
            return (Status::Fail, format!("the probe task failed: {error}"))
        }
    };
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let lowered = text.to_lowercase();
    if lowered.contains("unrecognized subcommand") || lowered.contains("unexpected argument") {
        return (
            Status::Fail,
            format!("no such surface: {}", first_line(&text)),
        );
    }
    if lowered.contains("the local datastore is in use by another process") {
        return (
            Status::Fail,
            "locked out of the shared datastore; the service must own the store".into(),
        );
    }
    if lowered.contains("not enabled") {
        return (Status::Off, first_line(&text));
    }
    if output.status.success() {
        (Status::Ok, first_line(&text))
    } else {
        (Status::Fail, first_line(&text))
    }
}

enum CliProbeWaitError {
    Timeout,
    Wait(std::io::Error),
}

async fn wait_cli_probe(
    child: tokio::process::Child,
    timeout: Duration,
) -> Result<std::process::Output, CliProbeWaitError> {
    match tokio::time::timeout(timeout, child.wait_with_output()).await {
        Ok(Ok(output)) => Ok(output),
        Ok(Err(error)) => Err(CliProbeWaitError::Wait(error)),
        Err(_) => Err(CliProbeWaitError::Timeout),
    }
}

/// Evaluate an `/api/ops/readiness` body. `None` means `ready == true`;
/// otherwise return a reason (including the failed checks) so a 2xx carrying
/// `"ready": false` is never reported as working.
fn readiness_failure(body: &str) -> Option<String> {
    let value: serde_json::Value = match serde_json::from_str(body) {
        Ok(value) => value,
        Err(error) => return Some(format!("the readiness body was not valid JSON: {error}")),
    };
    if value.get("ready").and_then(serde_json::Value::as_bool) == Some(true) {
        return None;
    }
    let failed: Vec<String> = value
        .get("checks")
        .and_then(serde_json::Value::as_array)
        .map(|checks| {
            checks
                .iter()
                .filter(|check| check.get("ok").and_then(serde_json::Value::as_bool) != Some(true))
                .map(|check| {
                    let name = check
                        .get("check")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("unknown");
                    let detail = check
                        .get("detail")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("");
                    if detail.is_empty() {
                        name.to_string()
                    } else {
                        format!("{name}: {detail}")
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    Some(if failed.is_empty() {
        "the service reported ready=false".to_string()
    } else {
        format!("the service reported ready=false ({})", failed.join(", "))
    })
}

/// Classify a non-2xx answer. An authentication refusal means the probe could
/// not run at all, so it is SKIPPED with a reason, never counted as a failure
/// of the feature or as a pass.
fn classify_http_failure(status: u16, body: &str) -> (Status, String) {
    if matches!(status, 401 | 403) {
        return (
            Status::Skip,
            format!(
                "authentication required (HTTP {status}); run `phoenix auth login` or configure server.api_token"
            ),
        );
    }
    if body.contains("not enabled") {
        (Status::Off, format!("HTTP {status}: {}", first_line(body)))
    } else {
        (Status::Fail, format!("HTTP {status}: {}", first_line(body)))
    }
}

/// Row for a refused mutating request: an authentication refusal is SKIPPED
/// (the probe could not run), other refusals are FAIL or a deliberate OFF.
fn http_refusal_row(
    layer: &'static str,
    name: &str,
    elapsed: Duration,
    status: u16,
    body: &str,
    context: &str,
) -> Row {
    let (outcome, detail) = classify_http_failure(status, body);
    Row::new(
        layer,
        name,
        outcome,
        format!("{context}: {detail}"),
        elapsed,
    )
}

async fn probe_api_families(service: &Service, rows: &mut Vec<Row>) {
    for path in API_PROBES {
        let started = Instant::now();
        let result = service.request(reqwest::Method::GET, path).send().await;
        let elapsed = started.elapsed();
        match result {
            Ok(response) if response.status().is_success() => {
                let bytes = response.content_length().unwrap_or(0);
                if *path == "/api/ops/readiness" {
                    let body = response.text().await.unwrap_or_default();
                    match readiness_failure(&body) {
                        None => rows.push(Row::new(
                            "api",
                            path,
                            Status::Ok,
                            format!("{bytes} bytes; ready"),
                            elapsed,
                        )),
                        Some(reason) => {
                            rows.push(Row::new("api", path, Status::Fail, reason, elapsed))
                        }
                    }
                } else {
                    rows.push(Row::new(
                        "api",
                        path,
                        Status::Ok,
                        format!("{bytes} bytes"),
                        elapsed,
                    ));
                }
            }
            Ok(response) => {
                let status = response.status();
                let body = response.text().await.unwrap_or_default();
                let (row_status, detail) = classify_http_failure(status.as_u16(), &body);
                rows.push(Row::new("api", path, row_status, detail, elapsed));
            }
            Err(error) => {
                rows.push(Row::new(
                    "api",
                    path,
                    Status::Fail,
                    error.to_string(),
                    elapsed,
                ));
            }
        }
    }
}

const TOOL_FAMILIES: &[(&str, &[&str])] = &[
    ("web", &["web_search", "web_extract"]),
    ("browser", &["browser_navigate"]),
    ("code", &["code_index"]),
    ("view", &["view_image"]),
    (
        "workspace",
        &["fs_stat", "fs_move", "text_hash", "time_now"],
    ),
    ("session", &["session_search", "update_plan"]),
    ("skills", &["skill", "cronjob_manage"]),
    ("agents", &["list_agents", "message_agent"]),
    ("research", &["deep_research"]),
    ("checkpoints", &["checkpoint"]),
    ("models", &["mixture", "council"]),
    ("computer", &["computer_observe", "computer_act"]),
    #[cfg(feature = "desktop")]
    ("desktop", phoenix_tools::builtins::DESKTOP_FAMILY),
];

fn tool_family_switch(config: &Config, family: &str) -> (bool, String) {
    let has_workspace = !config.security.workspace_roots.is_empty();
    match family {
        "web" => (
            config.tools.web || config.tools.web_search,
            "the live web is off in [tools]".to_string(),
        ),
        "browser" => (
            config.tools.browser,
            "the browser is off in [tools]".to_string(),
        ),
        "code" => (
            has_workspace,
            "no workspace root is configured, so there is nothing to index".to_string(),
        ),
        "view" => (
            has_workspace,
            "no workspace root is configured, so there is nothing to view".to_string(),
        ),
        "workspace" => (
            has_workspace,
            "no workspace root is configured, so there is no workspace toolkit".to_string(),
        ),
        "session" => (true, String::new()),
        "skills" => (true, String::new()),
        "agents" => (true, String::new()),
        "research" => (
            config.tools.deep_research,
            "the staged research pipeline is off in [tools]".to_string(),
        ),
        "checkpoints" => (
            config.tools.checkpoints,
            "the git shadow checkpoints are off in [tools]".to_string(),
        ),
        "models" => (
            config.tools.mixture_models.len() >= 2,
            "the mixture needs at least two models in [tools] mixture_models".to_string(),
        ),
        "computer" | "desktop" => (
            config.tools.computer_control,
            "the desktop control is off in [tools]".to_string(),
        ),
        _ => (false, format!("the {family} family is not known")),
    }
}

async fn probe_tool_families(service: &Service, config: &Config, rows: &mut Vec<Row>) {
    let started = Instant::now();
    let catalogue = service.get_json("/api/tools").await;
    let elapsed = started.elapsed();
    let registered = match &catalogue {
        Ok(value) => value
            .get("data")
            .and_then(|data| data.as_array())
            .map(|tools| {
                tools
                    .iter()
                    .filter_map(|tool| tool.get("name").and_then(|name| name.as_str()))
                    .map(|name| name.to_string())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    // An unreadable catalogue is its own failure: without this row every
    // family below would be skipped and the command would exit 0.
    if let Err(error) = &catalogue {
        rows.push(Row::new(
            "tools",
            "catalogue",
            Status::Fail,
            format!("the tool catalogue could not be read: {error}"),
            elapsed,
        ));
    }

    for (family, names) in TOOL_FAMILIES {
        let (enabled, reason) = tool_family_switch(config, family);
        if !enabled {
            rows.push(Row::new(
                "tools",
                family,
                Status::Off,
                reason,
                Duration::ZERO,
            ));
            continue;
        }
        // With no catalogue there is no evidence the family is absent: say
        // the check could not run instead of reporting every family FAIL.
        if let Err(error) = &catalogue {
            rows.push(Row::new(
                "tools",
                family,
                Status::Skip,
                format!("the catalogue was unreadable, so the {family} tools cannot be checked ({error})"),
                elapsed,
            ));
            continue;
        }
        let missing = names
            .iter()
            .filter(|name| !registered.iter().any(|tool| tool == *name))
            .copied()
            .collect::<Vec<_>>();
        if missing.is_empty() {
            rows.push(Row::new(
                "tools",
                family,
                Status::Ok,
                format!("the service registers the {family} tools"),
                elapsed,
            ));
        } else {
            rows.push(Row::new(
                "tools",
                family,
                Status::Fail,
                format!(
                    "the {family} tools are enabled but the service does not register {}",
                    missing.join(", ")
                ),
                elapsed,
            ));
        }
    }
}

async fn probe_feature_report(service: &Service, config: &Config, rows: &mut Vec<Row>) {
    let started = Instant::now();
    let report = service.get_json("/api/features").await;
    let elapsed = started.elapsed();
    let report = match report {
        Ok(report) => report,
        Err(error) => {
            rows.push(Row::new(
                "feature",
                "features",
                Status::Fail,
                format!("the service's feature report did not answer: {error}"),
                elapsed,
            ));
            return;
        }
    };
    let Some(features) = report.get("features").and_then(|value| value.as_array()) else {
        rows.push(Row::new(
            "feature",
            "features",
            Status::Fail,
            "the feature report has no features array",
            elapsed,
        ));
        return;
    };
    for feature in features {
        let name = feature
            .get("name")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        if name.is_empty() {
            continue;
        }
        let available = feature
            .get("available")
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        if available {
            rows.push(Row::new(
                "feature",
                name,
                Status::Ok,
                "the service reports it available",
                elapsed,
            ));
        } else if let Some((_, reason)) = DELIBERATE_OFF.iter().find(|(known, _)| *known == name) {
            rows.push(Row::new("feature", name, Status::Off, *reason, elapsed));
        } else if config_is_off(config, name) {
            rows.push(Row::new(
                "feature",
                name,
                Status::Off,
                "the configuration leaves it off",
                elapsed,
            ));
        } else {
            rows.push(Row::new(
                "feature",
                name,
                Status::Fail,
                "the configuration enables it but the service does not offer it",
                elapsed,
            ));
        }
    }
}

fn config_is_off(config: &Config, name: &str) -> bool {
    match name {
        "deep_research" => !config.tools.deep_research,
        "web_search" | "web_read" => !config.tools.web,
        "web_crawl" => !config.tools.web_crawl,
        "web_render" => !config.tools.web_render,
        "web_archive" => !config.tools.web_archive,
        "browser_control" => !config.tools.browser,
        "identity" => !config.auth.enabled,
        _ => false,
    }
}

async fn probe_memory_roundtrip(service: &Service, rows: &mut Vec<Row>) {
    let started = Instant::now();
    let token = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_millis())
        .unwrap_or(0);
    let created = service
        .request(reqwest::Method::POST, "/api/memory/records")
        .json(&json!({
            "type": "note",
            "content": format!("The capabilities probe wrote this record ({token})."),
            "tags": ["capabilities-probe"],
        }))
        .send()
        .await;
    let elapsed = started.elapsed();
    let id = match created {
        Ok(response) if response.status().is_success() => {
            let body: serde_json::Value = response.json().await.unwrap_or_default();
            body.pointer("/data/id")
                .and_then(|value| value.as_str())
                .map(str::to_owned)
        }
        Ok(response) => {
            let status = response.status().as_u16();
            let body = response.text().await.unwrap_or_default();
            rows.push(http_refusal_row(
                "probe",
                "memory-roundtrip",
                elapsed,
                status,
                &body,
                "the write was refused",
            ));
            return;
        }
        Err(error) => {
            rows.push(Row::new(
                "probe",
                "memory-roundtrip",
                Status::Fail,
                format!("the write did not reach the service: {error}"),
                elapsed,
            ));
            return;
        }
    };
    let Some(id) = id else {
        rows.push(Row::new(
            "probe",
            "memory-roundtrip",
            Status::Fail,
            "the write answered without a record id",
            elapsed,
        ));
        return;
    };
    let read_back = service.get_json("/api/memory/records?limit=200").await;
    let (found, read_error) = match &read_back {
        Ok(body) => (
            body.get("data")
                .and_then(|data| data.as_array())
                .map(|records| {
                    records.iter().any(|record| {
                        record.get("id").and_then(|value| value.as_str()) == Some(id.as_str())
                    })
                })
                .unwrap_or(false),
            None,
        ),
        Err(error) => (false, Some(error.as_str())),
    };
    // The DELETE result decides whether the probe record is really gone: a
    // 404/500 must not be reported as "withdrew a record".
    let withdraw_error = match service
        .request(
            reqwest::Method::DELETE,
            &format!("/api/memory/records/{id}"),
        )
        .send()
        .await
    {
        Ok(response) if response.status().is_success() => None,
        Ok(response) => {
            let status = response.status();
            let body = response
                .text()
                .await
                .unwrap_or_else(|error| format!("(the body could not be read: {error})"));
            Some(format!(
                "the record was not withdrawn (HTTP {status}: {})",
                first_line(&body)
            ))
        }
        Err(error) => Some(format!("the withdraw did not reach the service: {error}")),
    };
    rows.push(memory_roundtrip_outcome(
        found,
        read_error,
        withdraw_error.as_deref(),
        elapsed,
    ));
}

/// Decide the memory-roundtrip row: it only counts as working when the record
/// was read back *and* the withdraw was accepted.
fn memory_roundtrip_outcome(
    found: bool,
    read_error: Option<&str>,
    withdraw_error: Option<&str>,
    elapsed: Duration,
) -> Row {
    let mut problems = Vec::new();
    match read_error {
        Some(error) => problems.push(format!("the read-back failed: {error}")),
        None if !found => problems.push("the record was written but did not read back".to_string()),
        None => {}
    }
    if let Some(error) = withdraw_error {
        problems.push(error.to_string());
    }
    if problems.is_empty() {
        Row::new(
            "probe",
            "memory-roundtrip",
            Status::Ok,
            "wrote, read back, and withdrew a record",
            elapsed,
        )
    } else {
        Row::new(
            "probe",
            "memory-roundtrip",
            Status::Fail,
            problems.join("; "),
            elapsed,
        )
    }
}

/// Decide the reinforcement probe row. With no records available there is
/// nothing to reinforce, so report Off with an explicit reason instead of
/// claiming `0 record(s) were reinforced` as `working`.
fn reinforcement_outcome(record_ids: usize, reinforced: usize, elapsed: Duration) -> Row {
    if record_ids == 0 {
        Row::new(
            "probe",
            "memory-reinforcement",
            Status::Off,
            "no records available to reinforce",
            elapsed,
        )
    } else {
        Row::new(
            "probe",
            "memory-reinforcement",
            Status::Ok,
            format!("{reinforced} record(s) were reinforced"),
            elapsed,
        )
    }
}

async fn probe_memory_reinforcement(service: &Service, rows: &mut Vec<Row>) {
    let started = Instant::now();
    let records = match service.get_json("/api/memory/records?limit=200").await {
        Ok(records) => records,
        Err(error) => {
            // An unreadable list is not "no records to reinforce".
            rows.push(Row::new(
                "probe",
                "memory-reinforcement",
                Status::Fail,
                format!("the memory records could not be read: {error}"),
                started.elapsed(),
            ));
            return;
        }
    };
    let ids = records
        .get("data")
        .and_then(|data| data.as_array())
        .map(|records| {
            records
                .iter()
                .filter_map(|record| {
                    record
                        .get("id")
                        .and_then(|value| value.as_str())
                        .map(str::to_owned)
                })
                .collect::<Vec<String>>()
        })
        .unwrap_or_default();
    let mut reinforced = 0usize;
    for id in ids.iter().take(25) {
        let result = service
            .request(
                reqwest::Method::POST,
                &format!("/api/memory/records/{id}/reinforce"),
            )
            .send()
            .await;
        match result {
            Ok(response) if response.status().is_success() => reinforced += 1,
            Ok(response) => {
                let status = response.status().as_u16();
                let body = response.text().await.unwrap_or_default();
                rows.push(http_refusal_row(
                    "probe",
                    "memory-reinforcement",
                    started.elapsed(),
                    status,
                    &body,
                    &format!("the record {id} could not be reinforced"),
                ));
                return;
            }
            Err(error) => {
                rows.push(Row::new(
                    "probe",
                    "memory-reinforcement",
                    Status::Fail,
                    format!("the reinforcement did not reach the service: {error}"),
                    started.elapsed(),
                ));
                return;
            }
        }
    }
    rows.push(reinforcement_outcome(
        ids.len(),
        reinforced,
        started.elapsed(),
    ));
}

async fn probe_thread_roundtrip(service: &Service, rows: &mut Vec<Row>) {
    let started = Instant::now();
    let thread_id = match service
        .request(reqwest::Method::POST, "/api/threads")
        .json(&json!({"title": "capabilities probe"}))
        .send()
        .await
    {
        Ok(response) if response.status().is_success() => response
            .json::<serde_json::Value>()
            .await
            .ok()
            .and_then(|body| {
                body.get("id")
                    .and_then(|value| value.as_str())
                    .map(str::to_owned)
            }),
        _ => None,
    };
    let Some(thread_id) = thread_id else {
        rows.push(Row::new(
            "probe",
            "thread-roundtrip",
            Status::Fail,
            "the thread could not be opened",
            started.elapsed(),
        ));
        return;
    };
    let elapsed = started.elapsed();
    let _ = service
        .request(
            reqwest::Method::POST,
            &format!("/api/threads/{thread_id}/messages"),
        )
        .json(&json!({"content": "The capabilities probe appended this message."}))
        .send()
        .await;
    let read_back = service
        .get_json(&format!("/api/threads/{thread_id}/messages"))
        .await;
    let (survived, read_error) = match &read_back {
        Ok(body) => (
            body.get("data")
                .and_then(|data| data.as_array())
                .map(|messages| {
                    messages.iter().any(|message| {
                        serde_json::to_string(message)
                            .map(|text| {
                                text.contains("The capabilities probe appended this message.")
                            })
                            .unwrap_or(false)
                    })
                })
                .unwrap_or(false),
            None,
        ),
        Err(error) => (false, Some(error.as_str())),
    };
    let _ = service
        .request(
            reqwest::Method::DELETE,
            &format!("/api/threads/{thread_id}"),
        )
        .send()
        .await;
    if let Some(error) = read_error {
        rows.push(Row::new(
            "probe",
            "thread-roundtrip",
            Status::Fail,
            format!("the thread opened but its messages could not be read: {error}"),
            elapsed,
        ));
    } else if survived {
        rows.push(Row::new(
            "probe",
            "thread-roundtrip",
            Status::Ok,
            "opened a thread, appended, read back",
            elapsed,
        ));
    } else {
        rows.push(Row::new(
            "probe",
            "thread-roundtrip",
            Status::Fail,
            "the thread opened but the message did not survive",
            elapsed,
        ));
    }
}

async fn probe_automation_fires(service: &Service, rows: &mut Vec<Row>) {
    let started = Instant::now();
    let fire_at = (chrono::Utc::now() + chrono::Duration::seconds(8)).to_rfc3339();
    let created = service
        .request(reqwest::Method::POST, "/api/automations")
        .json(&json!({
            "name": "capabilities-probe",
            "schedule": {"kind": "at", "at": fire_at},
            "payload": {"kind": "system_event", "text": "The capabilities probe scheduled this."},
            "keep_after_run": true,
        }))
        .send()
        .await;
    let refused_status = match &created {
        Ok(response) if !response.status().is_success() => Some(response.status().to_string()),
        Err(_) => Some("unreachable".to_string()),
        _ => None,
    };
    let automation_id = match created {
        Ok(response) if response.status().is_success() => {
            let body = response.json::<serde_json::Value>().await.ok();
            body.and_then(|body| {
                body.get("id")
                    .and_then(|value| value.as_str())
                    .map(str::to_owned)
            })
        }
        _ => None,
    };
    let Some(automation_id) = automation_id else {
        let status = refused_status.unwrap_or_else(|| "malformed response".to_string());
        rows.push(Row::new(
            "probe",
            "automation-fires",
            Status::Fail,
            format!("the automation could not be scheduled: HTTP {status}"),
            started.elapsed(),
        ));
        return;
    };
    let deadline = Instant::now() + AUTOMATION_WINDOW;
    let mut outcome = Status::Fail;
    let mut detail = format!(
        "the automation never fired within {}s",
        AUTOMATION_WINDOW.as_secs()
    );
    while Instant::now() < deadline {
        tokio::time::sleep(Duration::from_secs(3)).await;
        let Ok(runs) = service
            .get_json(&format!("/api/automations/{automation_id}/runs"))
            .await
        else {
            continue;
        };
        let Some(run_rows) = runs.get("data").and_then(|value| value.as_array()) else {
            continue;
        };
        if let Some(fired) = run_rows
            .iter()
            .find(|run| run.get("status").and_then(|value| value.as_str()) == Some("ok"))
        {
            outcome = Status::Ok;
            detail = format!(
                "the one-shot fired: {}",
                fired
                    .get("output")
                    .and_then(|value| value.as_str())
                    .unwrap_or("no output recorded")
            );
            break;
        }
        if run_rows
            .iter()
            .any(|run| run.get("status").and_then(|value| value.as_str()) == Some("error"))
        {
            detail = "the automation fired but failed".to_string();
            break;
        }
    }
    let _ = service
        .request(
            reqwest::Method::DELETE,
            &format!("/api/automations/{automation_id}"),
        )
        .send()
        .await;
    rows.push(Row::new(
        "probe",
        "automation-fires",
        outcome,
        detail,
        started.elapsed(),
    ));
}

async fn probe_agent_turn(service: &Service, rows: &mut Vec<Row>) {
    let started = Instant::now();
    let thread_id = match service
        .request(reqwest::Method::POST, "/api/threads")
        .json(&json!({"title": "capabilities agent probe"}))
        .send()
        .await
    {
        Ok(response) if response.status().is_success() => response
            .json::<serde_json::Value>()
            .await
            .ok()
            .and_then(|body| {
                body.get("id")
                    .and_then(|value| value.as_str())
                    .map(str::to_owned)
            }),
        _ => None,
    };
    let Some(thread_id) = thread_id else {
        rows.push(Row::new(
            "probe",
            "agent-turn",
            Status::Fail,
            "the probe thread could not be opened",
            started.elapsed(),
        ));
        return;
    };
    let run = service
        .request(
            reqwest::Method::POST,
            &format!("/api/threads/{thread_id}/runs/wait"),
        )
        .timeout(DEEP_PROBE_TIMEOUT)
        .json(&json!({"content": "Reply with exactly the single word: ACK"}))
        .send()
        .await;
    let elapsed = started.elapsed();
    enum Turn {
        Completed(serde_json::Value),
        Refused(String),
    }
    let turn: Turn = match run {
        Ok(response) if !response.status().is_success() => {
            let status = response.status().to_string();
            let detail = response.text().await.unwrap_or_default();
            Turn::Refused(format!("HTTP {status}: {}", first_line(&detail)))
        }
        Err(error) => Turn::Refused(format!(
            "the service did not answer the wait request: {error}"
        )),
        Ok(response) => match response.json::<serde_json::Value>().await {
            Ok(body) => Turn::Completed(body),
            Err(error) => Turn::Refused(format!("the run answer was unreadable: {error}")),
        },
    };
    let _ = service
        .request(
            reqwest::Method::DELETE,
            &format!("/api/threads/{thread_id}"),
        )
        .send()
        .await;
    match turn {
        Turn::Completed(body) => {
            let state = body
                .get("status")
                .and_then(|value| value.as_str())
                .or_else(|| body.get("state").and_then(|value| value.as_str()))
                .unwrap_or("");
            let message = body
                .get("message")
                .map(|message| message.to_string())
                .unwrap_or_default();
            if state == "completed" {
                rows.push(Row::new(
                    "probe",
                    "agent-turn",
                    Status::Ok,
                    format!("the model answered: {}", first_line(&message)),
                    elapsed,
                ));
            } else if state.is_empty() {
                rows.push(Row::new(
                    "probe",
                    "agent-turn",
                    Status::Fail,
                    "the run ended without a terminal state",
                    elapsed,
                ));
            } else {
                rows.push(Row::new(
                    "probe",
                    "agent-turn",
                    Status::Fail,
                    format!("the run ended as {state}"),
                    elapsed,
                ));
            }
        }
        Turn::Refused(reason) => {
            rows.push(Row::new(
                "probe",
                "agent-turn",
                Status::Fail,
                format!("the turn was refused: {reason}"),
                elapsed,
            ));
        }
    }
}

async fn probe_store_and_board(config: &Config, allow_mutating: bool, rows: &mut Vec<Row>) {
    let started = Instant::now();
    let surreal =
        match phoenix_storage_surrealdb::SurrealConfig::from_settings(&config.database.surreal) {
            Ok(surreal) => surreal,
            Err(error) => {
                rows.push(Row::new(
                    "store",
                    "datastore",
                    Status::Fail,
                    format!("the datastore configuration is invalid: {error}"),
                    started.elapsed(),
                ));
                return;
            }
        };
    let engine = match phoenix_storage_surrealdb::SurrealEngine::open(&surreal).await {
        Ok(engine) => engine,
        Err(error) => {
            rows.push(Row::new(
                "store",
                "datastore",
                Status::Fail,
                format!("this process cannot reach the shared datastore: {error}"),
                started.elapsed(),
            ));
            return;
        }
    };
    if let Err(error) = engine.health_check().await {
        rows.push(Row::new(
            "store",
            "datastore",
            Status::Fail,
            format!("the datastore is open but unhealthy: {error}"),
            started.elapsed(),
        ));
        return;
    }
    rows.push(Row::new(
        "store",
        "datastore",
        Status::Ok,
        "this process opened the shared datastore and it answered",
        started.elapsed(),
    ));

    let started = Instant::now();
    if !allow_mutating {
        skip_mutating_probes(rows, &[MUTATING_BOARD_PROBE]);
        return;
    }
    let board = phoenix_storage_surrealdb::SurrealBoardRepository::new(engine);
    let marker = started.elapsed().as_millis();
    let posted = board
        .post_board_message(
            Some("thr_capabilities_probe"),
            None,
            "capabilities",
            Some("capabilities-probe"),
            &format!("The board probe posted this ({marker})."),
        )
        .await;
    let posted = match posted {
        Ok(message) => message,
        Err(error) => {
            rows.push(Row::new(
                "probe",
                "board-roundtrip",
                Status::Fail,
                format!("the post was refused: {error}"),
                started.elapsed(),
            ));
            return;
        }
    };
    let listed = board
        .list_board_messages(Some("thr_capabilities_probe"), None, 50)
        .await;
    let listed = match listed {
        Ok(messages) => messages,
        Err(error) => {
            rows.push(Row::new(
                "probe",
                "board-roundtrip",
                Status::Fail,
                format!("the list failed: {error}"),
                started.elapsed(),
            ));
            return;
        }
    };
    let found = listed.iter().any(|message| message.id == posted.id);
    let marked = board.mark_board_message_read(&posted.id).await;
    let outcome = if found && matches!(marked, Ok(true)) {
        Status::Ok
    } else {
        Status::Fail
    };
    let detail = if found && matches!(marked, Ok(true)) {
        "posted, listed, and marked read on the shared board"
    } else {
        "the board message did not survive the roundtrip"
    };
    rows.push(Row::new(
        "probe",
        "board-roundtrip",
        outcome,
        detail,
        started.elapsed(),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCKING_PROBE_ENV: &str = "PHOENIX_CAPABILITIES_TEST_BLOCKING_CHILD";

    #[tokio::test]
    async fn a_timed_out_cli_probe_is_terminated() {
        if std::env::var_os(BLOCKING_PROBE_ENV).is_some() {
            tokio::time::sleep(Duration::from_secs(60)).await;
            return;
        }

        let executable = std::env::current_exe().expect("test executable path");
        let mut command = Command::new(executable);
        command
            .args([
                "--exact",
                "ops::capabilities::tests::a_timed_out_cli_probe_is_terminated",
            ])
            .env(BLOCKING_PROBE_ENV, "1")
            .kill_on_drop(true)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let child = command.spawn().expect("blocking child starts");

        let started = Instant::now();
        let result = wait_cli_probe(child, Duration::from_millis(20)).await;

        assert!(matches!(result, Err(CliProbeWaitError::Timeout)));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn readiness_requires_ready_true() {
        let ready = r#"{"ready":true,"checks":[{"check":"database","ok":true,"detail":"the database is reachable"}]}"#;
        assert!(readiness_failure(ready).is_none());

        let not_ready = r#"{"ready":false,"checks":[{"check":"database","ok":false,"detail":"the database is reachable"},{"check":"models","ok":true,"detail":"at least one model is configured"}]}"#;
        let reason = readiness_failure(not_ready).expect("ready=false must not be accepted");
        assert!(reason.contains("ready=false"), "{reason}");
        assert!(reason.contains("database"), "{reason}");
        assert!(!reason.contains("models"), "{reason}");

        let malformed = readiness_failure("not json").expect("malformed body must fail closed");
        assert!(malformed.contains("not valid JSON"), "{malformed}");
    }

    #[test]
    fn reinforcement_without_records_is_not_working() {
        let row = reinforcement_outcome(0, 0, Duration::ZERO);
        assert_eq!(row.status, Status::Off);
        assert!(
            row.detail.contains("no records available"),
            "{}",
            row.detail
        );

        let row = reinforcement_outcome(2, 2, Duration::ZERO);
        assert_eq!(row.status, Status::Ok);
        assert!(row.detail.contains("2 record(s) were reinforced"));
    }

    /// A minimal HTTP/1.1 host: answers the scripted responses in order and
    /// returns the raw requests it received.
    fn spawn_fake_http(
        responses: Vec<(u16, &'static str)>,
    ) -> (String, std::thread::JoinHandle<Vec<String>>) {
        crate::test_support::spawn_fake_http(responses)
    }

    fn probe_service(base: String, credential: Option<String>) -> Service {
        Service {
            base,
            client: reqwest::Client::new(),
            credential,
            auth_required: true,
        }
    }

    #[tokio::test]
    async fn the_probe_client_sends_the_resolved_credential() {
        let (authority, worker) = spawn_fake_http(vec![(200, "{\"data\":[]}")]);
        let service = probe_service(
            format!("http://{authority}"),
            Some("probe-token".to_string()),
        );

        let body = service.get_json("/api/tools").await;

        assert!(body.is_ok(), "the authenticated read must succeed");
        let requests = worker.join().expect("the fake server finishes");
        assert!(
            requests[0]
                .to_ascii_lowercase()
                .contains("authorization: bearer probe-token"),
            "the probe client must present the resolved credential: {}",
            requests[0]
        );
    }

    #[tokio::test]
    async fn an_unauthenticated_rejection_is_skipped_not_failed_or_passed() {
        let (authority, worker) =
            spawn_fake_http(vec![(401, "{\"error\":\"authentication required\"}")]);
        let service = probe_service(format!("http://{authority}"), None);

        let response = service
            .request(reqwest::Method::GET, "/api/tools")
            .send()
            .await
            .expect("the fake server answers");
        assert_eq!(response.status().as_u16(), 401);
        let body = response.text().await.unwrap_or_default();
        let (status, detail) = classify_http_failure(401, &body);

        assert_eq!(status, Status::Skip);
        assert!(detail.contains("authentication required"), "{detail}");
        let requests = worker.join().expect("the fake server finishes");
        assert!(
            !requests[0].to_ascii_lowercase().contains("authorization:"),
            "no credential means no authorization header is invented: {}",
            requests[0]
        );
    }

    #[test]
    fn http_failures_are_classified_by_cause() {
        let (status, detail) = classify_http_failure(403, "denied");
        assert_eq!(status, Status::Skip);
        assert!(detail.contains("HTTP 403"), "{detail}");

        let (status, detail) = classify_http_failure(500, "boom");
        assert_eq!(status, Status::Fail);
        assert!(detail.contains("HTTP 500"), "{detail}");

        let (status, _) = classify_http_failure(503, "feature not enabled");
        assert_eq!(status, Status::Off);
    }

    #[tokio::test]
    async fn an_unreadable_read_keeps_the_status_and_body() {
        let (authority, worker) = spawn_fake_http(vec![(503, "{\"error\":\"catalogue offline\"}")]);
        let service = probe_service(format!("http://{authority}"), None);

        let result = service.get_json("/api/tools").await;

        let error = result.expect_err("a 503 must not read as an empty catalogue");
        assert!(error.contains("HTTP 503"), "{error}");
        assert!(error.contains("catalogue offline"), "{error}");
        worker.join().expect("the fake server finishes");
    }

    #[tokio::test]
    async fn an_unreadable_tool_catalogue_is_not_reported_as_missing_tools() {
        let (authority, worker) = spawn_fake_http(vec![(503, "{\"error\":\"catalogue offline\"}")]);
        let service = probe_service(format!("http://{authority}"), None);
        let mut rows = Vec::new();

        probe_tool_families(&service, &Config::default(), &mut rows).await;

        let catalogue = rows
            .iter()
            .find(|row| row.name == "catalogue")
            .expect("the read failure is its own row");
        assert_eq!(catalogue.status, Status::Fail);
        assert!(
            catalogue.detail.contains("HTTP 503"),
            "{}",
            catalogue.detail
        );
        assert!(
            rows.iter()
                .filter(|row| row.name != "catalogue")
                .all(|row| row.status != Status::Fail),
            "no family is blamed for an unreadable catalogue: {:?}",
            rows.iter()
                .map(|row| (&row.name, row.status, &row.detail))
                .collect::<Vec<_>>()
        );
        worker.join().expect("the fake server finishes");
    }

    #[test]
    fn a_failed_withdraw_is_not_reported_as_withdrawn() {
        let row = memory_roundtrip_outcome(
            true,
            None,
            Some("the record was not withdrawn (HTTP 500: boom)"),
            Duration::ZERO,
        );
        assert_eq!(row.status, Status::Fail);
        assert!(row.detail.contains("not withdrawn"), "{}", row.detail);

        let row = memory_roundtrip_outcome(true, None, None, Duration::ZERO);
        assert_eq!(row.status, Status::Ok);
        assert!(row.detail.contains("withdrew"), "{}", row.detail);

        let row =
            memory_roundtrip_outcome(false, Some("HTTP 502: bad gateway"), None, Duration::ZERO);
        assert_eq!(row.status, Status::Fail);
        assert!(row.detail.contains("read-back failed"), "{}", row.detail);
    }

    #[test]
    fn mutating_probes_are_skipped_without_the_acknowledgement() {
        let mut rows = Vec::new();
        skip_mutating_probes(&mut rows, MUTATING_PROBES);

        assert_eq!(rows.len(), MUTATING_PROBES.len());
        for row in &rows {
            assert_eq!(row.status, Status::Skip);
            assert!(row.detail.contains("--allow-mutating-probes"));
        }
        assert_ne!(Status::Skip.label(), Status::Ok.label());
    }

    #[cfg(feature = "desktop")]
    #[test]
    fn the_desktop_family_is_probed_from_the_computer_control_switch(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (_, names) = TOOL_FAMILIES
            .iter()
            .find(|(family, _)| *family == "desktop")
            .ok_or("the desktop family is in the probe list")?;
        assert_eq!(*names, phoenix_tools::builtins::DESKTOP_FAMILY);

        let mut config = phoenix_config::Config::default();
        let (enabled, reason) = tool_family_switch(&config, "desktop");
        assert!(!enabled);
        assert!(reason.contains("desktop control"), "{reason}");

        config.tools.computer_control = true;
        let (enabled, reason) = tool_family_switch(&config, "desktop");
        assert!(enabled);
        assert!(reason.contains("desktop control"), "{reason}");
        Ok(())
    }
}
