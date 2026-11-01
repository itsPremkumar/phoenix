//! The `phoenix automations` command: the terminal face of the persisted scheduler.
//!
//! The commands mirror the OpenClaw 2.0 surface: `list`, `add`, `show`, `enable`, `disable`,
//! `remove`, `run` and `runs`. `phoenix cron` is an alias for the whole command.

use anyhow::{bail, Context, Result};
use chrono::{DateTime, Duration, Utc};
use phoenix_automations::{
    AutomationService, CreateAutomation, DeliveryMode, Payload, Schedule, SessionTarget,
};
use phoenix_config::{Config, ConfigError, DatabaseEngine};

use crate::cli::{AutomationAddArgs, AutomationsArgs, AutomationsSubcommand};

/// Run the `phoenix automations` command.
pub async fn run(args: AutomationsArgs) -> Result<()> {
    let config = load_config()?;
    // Running an automation needs AgentRunner and its tool runtime. Schedule management
    // only needs the backend-neutral repository and is supported by SurrealDB.
    let service = match config.database.engine {
        DatabaseEngine::Sqlite => {
            let (store, _) = crate::exec::open_store(&config, false)?;
            match &args.command {
                AutomationsSubcommand::Run { .. } => runtime_service(&config, store).await?,
                _ => AutomationService::new(std::sync::Arc::new(store)),
            }
        }
        DatabaseEngine::Surreal => {
            if matches!(&args.command, AutomationsSubcommand::Run { .. }) {
                bail!(
                    "SurrealDB automations can be managed, but cannot be executed until `phoenix serve` supports the SurrealDB agent runtime"
                );
            }
            let surreal =
                phoenix_storage_surrealdb::SurrealConfig::from_settings(&config.database.surreal)
                    .map_err(anyhow::Error::msg)?;
            let repositories =
                phoenix_storage_surrealdb::SurrealRepositories::open(&surreal, "local").await?;
            AutomationService::new(repositories.automations.clone())
        }
    };
    match args.command {
        AutomationsSubcommand::List { all, json } => list(&service, all, json).await,
        AutomationsSubcommand::Add(add) => add_job(&service, add).await,
        AutomationsSubcommand::Show { id, json } => show(&service, &id, json).await,
        AutomationsSubcommand::Enable { id } => set_enabled(&service, &id, true).await,
        AutomationsSubcommand::Disable { id } => set_enabled(&service, &id, false).await,
        AutomationsSubcommand::Remove { id } => remove(&service, &id).await,
        AutomationsSubcommand::Run { id } => run_now(&service, &id).await,
        AutomationsSubcommand::Runs { id, json } => runs(&service, &id, json).await,
    }
}

fn load_config() -> Result<Config> {
    match Config::load() {
        Ok(config) => Ok(config),
        Err(ConfigError::NotFound(_)) => Ok(Config::default()),
        Err(error) => Err(error.into()),
    }
}

/// Build the automation service with the executor that runs a job.
///
/// A forced run is a real run: it uses the same agent runtime and the same tool registry as
/// the chat surface, so the shell allowlist, the path jail and the process sandbox still
/// apply to a scheduled command.
async fn runtime_service(
    config: &phoenix_config::Config,
    store: phoenix_storage_surrealdb::Store,
) -> Result<AutomationService> {
    let (tools, _host, _statuses) = crate::setup::build_tooling(config, store.clone(), false)
        .await
        .map_err(|error| anyhow::anyhow!("cannot assemble the tools: {error}"))?;
    let models = phoenix_models::build_router(config, None, None)
        .map_err(|error| anyhow::anyhow!("cannot build the model router: {error}"))?;
    let agent =
        phoenix_agent::AgentRunner::new(store.clone(), config.clone(), models, tools.clone());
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
    Ok(AutomationService::new(std::sync::Arc::new(store))
        .with_executor(executor)
        .with_preflight(phoenix_automations::local_endpoints(config)))
}

async fn list(service: &AutomationService, all: bool, json: bool) -> Result<()> {
    let jobs = service.list(None, all).await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&jobs)?);
        return Ok(());
    }
    if jobs.is_empty() {
        println!("No automations are scheduled.");
        return Ok(());
    }
    println!(
        "{:<38} {:<28} {:<14} {:<12} {}",
        "ID", "SCHEDULE", "PAYLOAD", "STATE", "NAME"
    );
    for job in &jobs {
        let state = if !job.enabled {
            "disabled"
        } else if job.state.auto_disabled.is_some() {
            "auto-disabled"
        } else {
            "enabled"
        };
        println!(
            "{:<38} {:<28} {:<14} {:<12} {}",
            job.id,
            job.describe_schedule(),
            job.payload.kind(),
            state,
            job.name
        );
    }
    Ok(())
}

async fn add_job(service: &AutomationService, args: AutomationAddArgs) -> Result<()> {
    let schedule = parse_schedule(&args)?;
    let payload = parse_payload(&args)?;
    let session_target = match args.session.trim() {
        "main" => SessionTarget::Main,
        "isolated" | "" => SessionTarget::Isolated,
        "custom" => SessionTarget::Custom {
            name: args
                .thread
                .clone()
                .unwrap_or_else(|| "automation".to_string()),
        },
        other => bail!("unknown session target `{other}`; use main, isolated or custom"),
    };
    let job = service
        .create(CreateAutomation {
            name: args.name.clone(),
            schedule,
            payload,
            session_target,
            thread_id: args.thread.clone(),
            tools: args.tools.clone(),
            model: args.model.clone(),
            delivery: DeliveryMode::None,
            delivery_url: None,
            keep_after_run: args.keep_after_run,
            owner_id: None,
            spec: None,
        })
        .await?;
    println!("Created automation {} ({})", job.id, job.name);
    if let Some(next) = job.state.next_run_at.as_deref() {
        println!("Next run: {next}");
    } else {
        println!("Next run: not scheduled; the job is disabled.");
    }
    Ok(())
}

async fn show(service: &AutomationService, id: &str, json: bool) -> Result<()> {
    let Some(job) = service.get(id).await? else {
        bail!("automation `{id}` was not found");
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&job)?);
        return Ok(());
    }
    println!("id:          {}", job.id);
    println!("name:        {}", job.name);
    println!("schedule:    {}", job.describe_schedule());
    println!("payload:     {}", job.payload.describe());
    println!("session:     {}", job.session_target.as_str());
    println!("enabled:     {}", job.enabled);
    if !job.tools.is_empty() {
        println!("tools:       {}", job.tools.join(", "));
    }
    if let Some(model) = job.model.as_deref() {
        println!("model:       {model}");
    }
    if let Some(next) = job.state.next_run_at.as_deref() {
        println!("next run:    {next}");
    }
    if let Some(last) = job.state.last_run_at.as_deref() {
        println!("last run:    {last}");
    }
    if let Some(status) = job.state.last_status {
        println!("last status: {}", status.as_str());
    }
    if let Some(error) = job.state.last_error.as_deref() {
        println!("last error:  {error}");
    }
    if let Some(reason) = job.state.auto_disabled {
        println!("auto-disabled: {}", reason.as_str());
    }
    Ok(())
}

async fn set_enabled(service: &AutomationService, id: &str, enabled: bool) -> Result<()> {
    let job = service
        .set_enabled(id, enabled)
        .await
        .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    println!(
        "Automation {} is now {}.",
        job.id,
        if enabled { "enabled" } else { "disabled" }
    );
    Ok(())
}

async fn remove(service: &AutomationService, id: &str) -> Result<()> {
    if service.remove(id).await? {
        println!("Removed automation {id}");
        Ok(())
    } else {
        bail!("automation `{id}` was not found")
    }
}

async fn run_now(service: &AutomationService, id: &str) -> Result<()> {
    let Some(run) = service.run_now(id).await? else {
        bail!("automation `{id}` was not found");
    };
    println!(
        "Run {} finished with status {}",
        run.id,
        run.status.as_str()
    );
    if let Some(output) = run.output.as_deref() {
        println!("{output}");
    }
    if let Some(error) = run.error.as_deref() {
        eprintln!("error: {error}");
    }
    Ok(())
}

async fn runs(service: &AutomationService, id: &str, json: bool) -> Result<()> {
    let rows = service.runs(id, 50).await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(());
    }
    if rows.is_empty() {
        println!("Automation {id} has not run yet.");
        return Ok(());
    }
    println!(
        "{:<40} {:<10} {:<12} {}",
        "RUN", "STATUS", "STARTED", "TRIGGER"
    );
    for run in &rows {
        println!(
            "{:<40} {:<10} {:<12} {}",
            run.id,
            run.status.as_str(),
            run.started_at,
            run.trigger
        );
    }
    Ok(())
}

/// Build the schedule from the mutually exclusive `--cron`, `--at` and `--every` flags.
fn parse_schedule(args: &AutomationAddArgs) -> Result<Schedule> {
    if let Some(expr) = args.cron.as_deref() {
        let schedule = Schedule::cron(expr);
        schedule.validate().context("invalid cron expression")?;
        return Ok(schedule);
    }
    if let Some(at) = args.at.as_deref() {
        return Ok(Schedule::at(parse_instant(at)?));
    }
    if let Some(every) = args.every.as_deref() {
        let duration = parse_duration(every)?;
        return Ok(Schedule::every(duration, Utc::now()));
    }
    bail!("one of --cron, --at or --every is required")
}

/// Build the payload from the mutually exclusive `--system-event`, `--message` and
/// `--command` flags.
fn parse_payload(args: &AutomationAddArgs) -> Result<Payload> {
    if let Some(text) = args.system_event.as_deref() {
        return Ok(Payload::SystemEvent { text: text.into() });
    }
    if let Some(message) = args.message.as_deref() {
        return Ok(Payload::AgentMessage {
            message: message.into(),
            model: args.model.clone(),
            timeout_seconds: None,
        });
    }
    if !args.command.is_empty() {
        return Ok(Payload::Command {
            argv: args.command.clone(),
            cwd: None,
            env: Default::default(),
            timeout_seconds: None,
            max_output_bytes: None,
        });
    }
    bail!("one of --system-event, --message or --command is required")
}

/// Parse an absolute timestamp or a relative duration such as `20m`.
fn parse_instant(value: &str) -> Result<DateTime<Utc>> {
    let trimmed = value.trim();
    if let Ok(instant) = DateTime::parse_from_rfc3339(trimmed) {
        return Ok(instant.with_timezone(&Utc));
    }
    let duration = parse_duration(trimmed)?;
    Ok(Utc::now() + duration)
}

/// Parse a duration such as `20m`, `1h`, `2d` or `90s`.
fn parse_duration(value: &str) -> Result<Duration> {
    let trimmed = value.trim().to_ascii_lowercase();
    let (number, unit) = trimmed.split_at(
        trimmed
            .find(|character: char| !character.is_ascii_digit())
            .unwrap_or(trimmed.len()),
    );
    let amount: i64 = number
        .parse()
        .with_context(|| format!("`{value}` is not a duration"))?;
    if amount <= 0 {
        bail!("a duration must be positive");
    }
    match unit {
        "s" | "sec" | "secs" | "second" | "seconds" => Ok(Duration::seconds(amount)),
        "m" | "min" | "mins" | "minute" | "minutes" => Ok(Duration::minutes(amount)),
        "h" | "hr" | "hrs" | "hour" | "hours" => Ok(Duration::hours(amount)),
        "d" | "day" | "days" => Ok(Duration::days(amount)),
        "" => bail!("`{value}` needs a unit, for example 30s, 20m, 1h or 1d"),
        other => bail!("`{other}` is not a known duration unit"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_accept_the_usual_units() {
        assert_eq!(parse_duration("30s").unwrap(), Duration::seconds(30));
        assert_eq!(parse_duration("20m").unwrap(), Duration::minutes(20));
        assert_eq!(parse_duration("1h").unwrap(), Duration::hours(1));
        assert_eq!(parse_duration("2d").unwrap(), Duration::days(2));
    }

    #[test]
    fn a_duration_without_a_unit_is_refused() {
        assert!(parse_duration("30").is_err());
        assert!(parse_duration("0m").is_err());
        assert!(parse_duration("5y").is_err());
    }

    #[test]
    fn a_relative_instant_is_measured_from_now() {
        let instant = parse_instant("20m").unwrap();
        let delta = instant - Utc::now();
        assert!(delta.num_seconds() > 1100 && delta.num_seconds() <= 1200);
    }
}
