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
    Fail,
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Status::Ok => "working",
            Status::Off => "off",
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
}

impl Service {
    fn api(&self, path: &str) -> String {
        format!("{}{}", self.base, path)
    }

    async fn get_json(&self, path: &str) -> Option<serde_json::Value> {
        self.client
            .get(self.api(path))
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?
            .json()
            .await
            .ok()
    }
}

async fn live_service(config: &Config) -> Option<Service> {
    let base = format!("http://{}:{}", config.server.bind, config.server.port);
    let client = reqwest::Client::builder()
        .timeout(API_PROBE_TIMEOUT)
        .build()
        .ok()?;
    client
        .get(format!("{base}/api/ops/status"))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    Some(Service { base, client })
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

pub async fn run(json: bool, deep: bool) -> Result<i32> {
    let config = Config::load().unwrap_or_default();
    let mut rows: Vec<Row> = Vec::new();

    let service = live_service(&config).await;
    match &service {
        Some(_) => rows.push(Row::new(
            "api",
            "service",
            Status::Ok,
            "the always-on service answers",
            Duration::ZERO,
        )),
        None => rows.push(Row::new(
            "api",
            "service",
            Status::Fail,
            "the always-on service is not answering; start it with `phoenix service start`",
            Duration::ZERO,
        )),
    }

    let probe_thread = newest_thread_from_store(&config).await;

    probe_cli_surfaces(&config, probe_thread.as_deref(), &mut rows).await;
    if let Some(service) = &service {
        probe_api_families(service, &mut rows).await;
        probe_tool_families(service, &config, &mut rows).await;
        probe_feature_report(service, &config, &mut rows).await;
        probe_memory_roundtrip(service, &mut rows).await;
        probe_memory_reinforcement(service, &mut rows).await;
        probe_thread_roundtrip(service, &mut rows).await;
        if deep {
            probe_automation_fires(service, &mut rows).await;
            probe_agent_turn(service, &mut rows).await;
        }
    }
    probe_store_and_board(&config, &mut rows).await;

    let failed = rows.iter().filter(|row| row.status == Status::Fail).count();
    let off = rows.iter().filter(|row| row.status == Status::Off).count();

    if json {
        let payload = json!({
            "probes": rows.len(),
            "failed": failed,
            "off": off,
            "rows": rows.iter().map(Row::json).collect::<Vec<_>>(),
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
    } else {
        for row in &rows {
            row.print();
        }
        println!(
            "\n{} probes, {} failed, {} off on purpose",
            rows.len(),
            failed,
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

async fn probe_api_families(service: &Service, rows: &mut Vec<Row>) {
    for path in API_PROBES {
        let started = Instant::now();
        let result = service.client.get(service.api(path)).send().await;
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
                let row_status = if body.contains("not enabled") {
                    Status::Off
                } else {
                    Status::Fail
                };
                rows.push(Row::new(
                    "api",
                    path,
                    row_status,
                    format!("HTTP {status}: {}", first_line(&body)),
                    elapsed,
                ));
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
        "computer" => (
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
    let registered = catalogue
        .as_ref()
        .and_then(|value| {
            value
                .get("data")
                .and_then(|data| data.as_array())
                .map(|tools| {
                    tools
                        .iter()
                        .filter_map(|tool| tool.get("name").and_then(|name| name.as_str()))
                        .map(|name| name.to_string())
                        .collect::<Vec<_>>()
                })
        })
        .unwrap_or_default();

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
    let Some(report) = report else {
        rows.push(Row::new(
            "feature",
            "features",
            Status::Fail,
            "the service's feature report did not answer",
            elapsed,
        ));
        return;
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
        .client
        .post(service.api("/api/memory/records"))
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
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            rows.push(Row::new(
                "probe",
                "memory-roundtrip",
                Status::Fail,
                format!(
                    "the write was refused: HTTP {status}: {}",
                    first_line(&body)
                ),
                elapsed,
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
    let found = service
        .get_json("/api/memory/records?limit=200")
        .await
        .and_then(|body| {
            body.get("data")
                .and_then(|data| data.as_array())
                .map(|records| {
                    records.iter().any(|record| {
                        record.get("id").and_then(|value| value.as_str()) == Some(id.as_str())
                    })
                })
        })
        .unwrap_or(false);
    let _ = service
        .client
        .delete(service.api(&format!("/api/memory/records/{id}")))
        .send()
        .await;
    if found {
        rows.push(Row::new(
            "probe",
            "memory-roundtrip",
            Status::Ok,
            "wrote, read back, and withdrew a record",
            elapsed,
        ));
    } else {
        rows.push(Row::new(
            "probe",
            "memory-roundtrip",
            Status::Fail,
            "the record was written but did not read back",
            elapsed,
        ));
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
    let ids = service
        .get_json("/api/memory/records?limit=200")
        .await
        .and_then(|body| {
            body.get("data")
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
        })
        .unwrap_or_default();
    let mut reinforced = 0usize;
    for id in ids.iter().take(25) {
        let result = service
            .client
            .post(service.api(&format!("/api/memory/records/{id}/reinforce")))
            .send()
            .await;
        match result {
            Ok(response) if response.status().is_success() => reinforced += 1,
            Ok(response) => {
                let status = response.status();
                let body = response.text().await.unwrap_or_default();
                rows.push(Row::new(
                    "probe",
                    "memory-reinforcement",
                    Status::Fail,
                    format!(
                        "the record {id} could not be reinforced: HTTP {status}: {}",
                        first_line(&body)
                    ),
                    started.elapsed(),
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
        .client
        .post(service.api("/api/threads"))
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
        .client
        .post(service.api(&format!("/api/threads/{thread_id}/messages")))
        .json(&json!({"content": "The capabilities probe appended this message."}))
        .send()
        .await;
    let read_back = service
        .get_json(&format!("/api/threads/{thread_id}/messages"))
        .await
        .and_then(|body| {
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
        })
        .unwrap_or(false);
    let _ = service
        .client
        .delete(service.api(&format!("/api/threads/{thread_id}")))
        .send()
        .await;
    if read_back {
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
        .client
        .post(service.api("/api/automations"))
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
        let Some(runs) = service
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
        .client
        .delete(service.api(&format!("/api/automations/{automation_id}")))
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
        .client
        .post(service.api("/api/threads"))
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
        .client
        .post(service.api(&format!("/api/threads/{thread_id}/runs/wait")))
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
        .client
        .delete(service.api(&format!("/api/threads/{thread_id}")))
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

async fn probe_store_and_board(config: &Config, rows: &mut Vec<Row>) {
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
}
