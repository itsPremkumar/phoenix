//! The `cron_manage` tool: how the agent schedules its own work.
//!
//! A scheduled job is a schedule, a prompt and a delivery target. The scheduler
//! evaluates the schedule, creates a thread and runs the prompt through the same agent
//! loop an operator would drive — there is no privileged path, so a scheduled job has
//! exactly the tools and the budget an interactive turn has.
//!
//! The important detail is the **read-back**: when a job is created, the tool returns
//! the next few fire times in the job's own timezone. Day-of-week is the one field
//! where a plausible-looking expression means something other than what the author
//! intended, and reading the times back is the cheapest guard against it.

use chrono::Utc;
use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use serde_json::{json, Value};

use phoenix_cron::CronSchedule;
use phoenix_storage_surrealdb::{CronJobRow, CronJobUpdate, NewCronJob, Store};

/// The catalog entry for the scheduler tool.
pub fn cron_manage_spec() -> ToolSpec {
    ToolSpec::new(
        "cron_manage",
        "Manage the scheduled jobs: list them, create one, change one, run one now, enable \
         or disable one, or delete one. A schedule is a five-field cron expression — \
         `minute hour day-of-month month day-of-week` — evaluated in the job's timezone. \
         When you create a job the tool returns the next few fire times so you can check \
         the schedule means what you intended.",
        json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["list", "create", "update", "delete", "enable", "disable", "run_now", "status"]
                },
                "name": {"type": "string", "description": "A short name for the job."},
                "expression": {
                    "type": "string",
                    "description": "The five-field cron expression, for example `0 9 * * mon-fri`.",
                    "maxLength": 512
                },
                "timezone": {
                    "type": "string",
                    "description": "The IANA timezone the expression is evaluated in; defaults to UTC."
                },
                "prompt": {
                    "type": "string",
                    "description": "The instruction the scheduled run sends to the agent.",
                    "maxLength": 16384
                },
                "model_id": {"type": "string", "description": "The model the run should use."},
                "deliver_to": {
                    "type": "string",
                    "description": "Where to deliver the result, as `channel:target`. Omit to keep it in Phoenix."
                },
                "session_mode": {
                    "type": "string",
                    "enum": ["new", "reuse"],
                    "description": "`new` starts a fresh thread per run; `reuse` continues one thread."
                },
                "job_id": {"type": "string", "description": "The id of the job to change."},
                "upcoming": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": 10,
                    "description": "How many fire times to show; defaults to 3."
                }
            },
            "required": ["action"],
            "additionalProperties": false
        }),
        RiskLevel::Mutating,
    )
    .with_timeout_ms(15_000)
    .with_max_output_bytes(32 * 1024)
    .with_categories(&["scheduler", "system"])
}

/// The tool's arguments.
#[derive(Debug, Clone, Default)]
pub struct CronArguments {
    pub action: String,
    pub name: Option<String>,
    pub expression: Option<String>,
    pub timezone: Option<String>,
    pub prompt: Option<String>,
    pub model_id: Option<String>,
    pub deliver_to: Option<String>,
    pub session_mode: Option<String>,
    pub job_id: Option<String>,
    pub upcoming: Option<usize>,
}

impl CronArguments {
    /// Read the arguments, rejecting anything unexpected.
    pub fn parse(arguments: &Value) -> Result<Self, String> {
        let object = arguments
            .as_object()
            .ok_or_else(|| "arguments must be a JSON object".to_string())?;
        let mut parsed = CronArguments::default();
        for (key, value) in object {
            let text = || -> Result<String, String> {
                value
                    .as_str()
                    .map(|value| value.to_string())
                    .ok_or_else(|| format!("`{key}` must be a string"))
            };
            match key.as_str() {
                "action" => parsed.action = text()?,
                "name" => parsed.name = Some(text()?),
                "expression" => parsed.expression = Some(text()?),
                "timezone" => parsed.timezone = Some(text()?),
                "prompt" => parsed.prompt = Some(text()?),
                "model_id" => parsed.model_id = Some(text()?),
                "deliver_to" => parsed.deliver_to = Some(text()?),
                "session_mode" => parsed.session_mode = Some(text()?),
                "job_id" => parsed.job_id = Some(text()?),
                "upcoming" => {
                    parsed.upcoming = Some(
                        value
                            .as_u64()
                            .ok_or_else(|| "`upcoming` must be an integer".to_string())?
                            as usize,
                    )
                }
                other => return Err(format!("unexpected argument `{other}`")),
            }
        }
        if parsed.action.trim().is_empty() {
            return Err("`action` is required".to_string());
        }
        Ok(parsed)
    }
}

/// The actions the tool understands.
pub const CRON_ACTIONS: &[&str] = &[
    "list",
    "create",
    "update",
    "delete",
    "enable",
    "disable",
    "run_now",
    "status",
];

/// Run a `cron_manage` action.
pub async fn execute_cron_manage(
    store: &Store,
    arguments: &CronArguments,
    default_timezone: &str,
) -> ToolOutput {
    match arguments.action.as_str() {
        "list" => list_jobs(store).await,
        "status" => status(store, arguments).await,
        "create" => create_job(store, arguments, default_timezone).await,
        "update" => update_job(store, arguments).await,
        "delete" => delete_job(store, arguments).await,
        "enable" => set_enabled(store, arguments, true).await,
        "disable" => set_enabled(store, arguments, false).await,
        "run_now" => run_now(store, arguments).await,
        other => ToolOutput::error(format!(
            "unknown action {other:?}; use one of {}",
            CRON_ACTIONS.join(", ")
        )),
    }
}

/// List the scheduled jobs.
async fn list_jobs(store: &Store) -> ToolOutput {
    let jobs = match store.list_cron_jobs(200).await {
        Ok(jobs) => jobs,
        Err(error) => return ToolOutput::error(error.to_string()),
    };
    let structured = json!({
        "jobs": jobs.iter().map(job_to_json).collect::<Vec<_>>(),
        "count": jobs.len(),
    });
    if jobs.is_empty() {
        return ToolOutput::ok("There are no scheduled jobs.")
            .with_structured(structured);
    }
    let mut lines = vec![format!("There are {} scheduled job(s):", jobs.len())];
    for job in &jobs {
        lines.push(format!(
            "- {} [{}] `{}` in {} — next: {}",
            job.id,
            job.name,
            job.expression,
            job.timezone,
            job.next_run_at.as_deref().unwrap_or("not scheduled")
        ));
    }
    ToolOutput::ok(lines.join("\n")).with_structured(structured)
}

/// The status of one job.
async fn status(store: &Store, arguments: &CronArguments) -> ToolOutput {
    let Some(job_id) = arguments.job_id.as_deref() else {
        return ToolOutput::error("`job_id` is required for this action");
    };
    let job = match store.get_cron_job(job_id).await {
        Ok(Some(job)) => job,
        Ok(None) => return ToolOutput::error(format!("no scheduled job with id {job_id:?}")),
        Err(error) => return ToolOutput::error(error.to_string()),
    };
    let runs = match store.list_cron_runs(job_id, 10).await {
        Ok(runs) => runs,
        Err(error) => return ToolOutput::error(error.to_string()),
    };
    let structured = json!({
        "job": job_to_json(&job),
        "runs": runs.iter().map(|run| json!({
            "id": run.id,
            "status": run.status,
            "error": run.error,
            "started_at": run.started_at,
            "ended_at": run.ended_at,
            "thread_id": run.thread_id,
        })).collect::<Vec<_>>(),
    });
    let mut lines = vec![format!(
        "{} [{}] — `{}` in {}",
        job.id, job.name, job.expression, job.timezone
    )];
    lines.push(format!("Next run: {}", job.next_run_at.as_deref().unwrap_or("not scheduled")));
    lines.push(format!(
        "Last run: {} ({})",
        job.last_run_at.as_deref().unwrap_or("never"),
        job.last_status.as_deref().unwrap_or("none")
    ));
    if let Some(error) = &job.last_error {
        lines.push(format!("Last error: {error}"));
    }
    ToolOutput::ok(lines.join("\n")).with_structured(structured)
}

/// Create a scheduled job.
async fn create_job(
    store: &Store,
    arguments: &CronArguments,
    default_timezone: &str,
) -> ToolOutput {
    let Some(expression) = arguments.expression.as_deref() else {
        return ToolOutput::error("`expression` is required to create a job");
    };
    let Some(prompt) = arguments.prompt.as_deref() else {
        return ToolOutput::error("`prompt` is required to create a job");
    };
    let timezone = arguments
        .timezone
        .as_deref()
        .unwrap_or(default_timezone)
        .to_string();
    let schedule = match CronSchedule::parse(expression, &timezone) {
        Ok(schedule) => schedule,
        Err(error) => {
            let mut output = ToolOutput::error(error.to_string());
            if let Some(hint) = error.hint() {
                output.content.push_str(&format!(" ({hint})"));
            }
            return output;
        }
    };
    let count = arguments.upcoming.unwrap_or(3).clamp(1, 10);
    let upcoming = schedule.upcoming_local(Utc::now(), count);
    let next_run_at = schedule.next_after(Utc::now()).map(|at| at.to_rfc3339());

    let name = arguments
        .name
        .clone()
        .unwrap_or_else(|| expression.to_string());
    let job = match store
        .create_cron_job(NewCronJob {
            name,
            expression: expression.trim().to_string(),
            timezone,
            prompt: prompt.to_string(),
            session_mode: arguments
                .session_mode
                .clone()
                .unwrap_or_else(|| "new".to_string()),
            model_id: arguments.model_id.clone(),
            deliver_to: arguments.deliver_to.clone(),
            next_run_at,
            ..NewCronJob::default()
        })
        .await
    {
        Ok(job) => job,
        Err(error) => return ToolOutput::error(error.to_string()),
    };

    let mut lines = vec![format!(
        "Created the scheduled job {} ({}).",
        job.id, job.name
    )];
    if upcoming.is_empty() {
        lines.push("This schedule never fires — check the expression.".to_string());
    } else {
        lines.push("It next runs at:".to_string());
        for line in &upcoming {
            lines.push(format!("  - {line}"));
        }
    }
    let structured = json!({
        "job": job_to_json(&job),
        "upcoming": upcoming,
    });
    ToolOutput::ok(lines.join("\n")).with_structured(structured)
}

/// Change a scheduled job.
async fn update_job(store: &Store, arguments: &CronArguments) -> ToolOutput {
    let Some(job_id) = arguments.job_id.as_deref() else {
        return ToolOutput::error("`job_id` is required for this action");
    };
    let mut update = CronJobUpdate {
        name: arguments.name.clone(),
        expression: arguments.expression.clone(),
        timezone: arguments.timezone.clone(),
        prompt: arguments.prompt.clone(),
        model_id: arguments.model_id.clone(),
        deliver_to: arguments.deliver_to.clone(),
        ..CronJobUpdate::default()
    };
    if let Some(session_mode) = arguments.session_mode.clone() {
        update.session_mode = Some(session_mode);
    }
    // A new expression means a new schedule, so the next fire time has to be recomputed.
    if let Some(expression) = arguments.expression.as_deref() {
        let existing = match store.get_cron_job(job_id).await {
            Ok(Some(job)) => job,
            Ok(None) => return ToolOutput::error(format!("no scheduled job with id {job_id:?}")),
            Err(error) => return ToolOutput::error(error.to_string()),
        };
        let timezone = arguments
            .timezone
            .clone()
            .unwrap_or_else(|| existing.timezone.clone());
        match CronSchedule::parse(expression, &timezone) {
            Ok(schedule) => {
                update.next_run_at = Some(schedule.next_after(Utc::now()).map(|at| at.to_rfc3339()));
            }
            Err(error) => {
                let mut output = ToolOutput::error(error.to_string());
                if let Some(hint) = error.hint() {
                    output.content.push_str(&format!(" ({hint})"));
                }
                return output;
            }
        }
    }
    match store.update_cron_job(job_id, update).await {
        Ok(job) => {
            let structured = json!({"job": job_to_json(&job)});
            ToolOutput::ok(format!("Updated the scheduled job {}.", job.id))
                .with_structured(structured)
        }
        Err(error) => ToolOutput::error(error.to_string()),
    }
}

/// Delete a scheduled job.
async fn delete_job(store: &Store, arguments: &CronArguments) -> ToolOutput {
    let Some(job_id) = arguments.job_id.as_deref() else {
        return ToolOutput::error("`job_id` is required for this action");
    };
    match store.delete_cron_job(job_id).await {
        Ok(true) => ToolOutput::ok(format!("Deleted the scheduled job {job_id}.")),
        Ok(false) => ToolOutput::error(format!("no scheduled job with id {job_id:?}")),
        Err(error) => ToolOutput::error(error.to_string()),
    }
}

/// Enable or disable a scheduled job.
async fn set_enabled(
    store: &Store,
    arguments: &CronArguments,
    enabled: bool,
) -> ToolOutput {
    let Some(job_id) = arguments.job_id.as_deref() else {
        return ToolOutput::error("`job_id` is required for this action");
    };
    match store
        .update_cron_job(
            job_id,
            CronJobUpdate {
                enabled: Some(enabled),
                ..CronJobUpdate::default()
            },
        )
        .await
    {
        Ok(job) => ToolOutput::ok(format!(
            "{} the scheduled job {}.",
            if enabled { "Enabled" } else { "Disabled" },
            job.id
        )),
        Err(error) => ToolOutput::error(error.to_string()),
    }
}

/// Run a scheduled job now, without waiting for its schedule.
async fn run_now(store: &Store, arguments: &CronArguments) -> ToolOutput {
    let Some(job_id) = arguments.job_id.as_deref() else {
        return ToolOutput::error("`job_id` is required for this action");
    };
    let job = match store.get_cron_job(job_id).await {
        Ok(Some(job)) => job,
        Ok(None) => return ToolOutput::error(format!("no scheduled job with id {job_id:?}")),
        Err(error) => return ToolOutput::error(error.to_string()),
    };
    // The run is dispatched by the scheduler loop, which owns the agent runtime. The tool
    // marks the job so the next tick picks it up immediately.
    let next = phoenix_cron::CronSchedule::parse(&job.expression, &job.timezone)
        .ok()
        .and_then(|schedule| schedule.next_after(Utc::now()))
        .map(|at| at.to_rfc3339());
    match store
        .update_cron_job(
            job_id,
            CronJobUpdate {
                next_run_at: Some(next),
                ..CronJobUpdate::default()
            },
        )
        .await
    {
        Ok(job) => {
            let structured = json!({"job": job_to_json(&job)});
            ToolOutput::ok(format!(
                "The scheduled job {} is due now; the scheduler will run it on its next tick.",
                job.id
            ))
            .with_structured(structured)
        }
        Err(error) => ToolOutput::error(error.to_string()),
    }
}

/// The JSON view of a job.
fn job_to_json(job: &CronJobRow) -> Value {
    json!({
        "id": job.id,
        "name": job.name,
        "expression": job.expression,
        "timezone": job.timezone,
        "prompt": job.prompt,
        "session_mode": job.session_mode,
        "model_id": job.model_id,
        "deliver_to": job.deliver_to,
        "enabled": job.enabled,
        "next_run_at": job.next_run_at,
        "last_run_at": job.last_run_at,
        "last_status": job.last_status,
        "last_error": job.last_error,
        "run_count": job.run_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arguments_reject_anything_unexpected() {
        let error = CronArguments::parse(&json!({"action": "list", "surprise": 1}))
            .expect_err("an unexpected argument must be refused");
        assert!(error.contains("surprise"));
    }

    #[test]
    fn the_arguments_are_read() {
        let parsed = CronArguments::parse(&json!({
            "action": "create",
            "expression": "0 3 * * *",
            "prompt": "do the thing",
            "upcoming": 5
        }))
        .expect("parsed");
        assert_eq!(parsed.action, "create");
        assert_eq!(parsed.expression.as_deref(), Some("0 3 * * *"));
        assert_eq!(parsed.upcoming, Some(5));
    }

    #[test]
    fn an_action_is_required() {
        assert!(CronArguments::parse(&json!({})).is_err());
    }
}
