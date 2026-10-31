//! `phoenix cron` — the scheduled-job surface.

use anyhow::{bail, Result};
use chrono::Utc;
use phoenix_config::Config;
use phoenix_cron::CronSchedule;
use phoenix_storage_surrealdb::{CronJobUpdate, NewCronJob};

use crate::cli::{CronArgs, CronSubcommand};

pub async fn run(args: CronArgs) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _) = crate::exec::open_store(&config, false)?;
    match args.command {
        CronSubcommand::List { json } => {
            let jobs = store.list_cron_jobs(500).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&jobs)?);
                return Ok(());
            }
            if jobs.is_empty() {
                println!("There are no scheduled jobs.");
                return Ok(());
            }
            println!(
                "{:<38} {:<18} {:<10} {:<26} {}",
                "ID", "EXPRESSION", "TIMEZONE", "NEXT RUN", "NAME"
            );
            for job in &jobs {
                println!(
                    "{:<38} {:<18} {:<10} {:<26} {}",
                    job.id,
                    job.expression,
                    job.timezone,
                    job.next_run_at.as_deref().unwrap_or("-"),
                    job.name
                );
            }
        }
        CronSubcommand::Show { id } => {
            let Some(job) = store.get_cron_job(&id).await? else {
                bail!("no scheduled job with id {id:?}");
            };
            println!("id:        {}", job.id);
            println!("name:      {}", job.name);
            println!("schedule:  {} ({})", job.expression, job.timezone);
            println!("prompt:    {}", job.prompt);
            println!("enabled:   {}", job.enabled);
            println!("next run:  {}", job.next_run_at.as_deref().unwrap_or("-"));
            println!(
                "last run:  {} ({})",
                job.last_run_at.as_deref().unwrap_or("never"),
                job.last_status.as_deref().unwrap_or("none")
            );
            if let Some(error) = &job.last_error {
                println!("last error: {error}");
            }
            let runs = store.list_cron_runs(&id, 10).await?;
            if !runs.is_empty() {
                println!("\nRecent runs:");
                for run in runs {
                    println!(
                        "  {}  {:<10} {}",
                        run.started_at,
                        run.status,
                        run.error.as_deref().unwrap_or("")
                    );
                }
            }
        }
        CronSubcommand::Create {
            name,
            expression,
            timezone,
            prompt,
            deliver_to,
            model,
        } => {
            let schedule = CronSchedule::parse(&expression, &timezone).map_err(|error| {
                let hint = error.hint().unwrap_or("");
                anyhow::anyhow!("{} {}", error, hint.trim())
            })?;
            let next = schedule.next_after(Utc::now()).map(|at| at.to_rfc3339());
            let job = store
                .create_cron_job(NewCronJob {
                    name,
                    expression: expression.trim().to_string(),
                    timezone,
                    prompt,
                    session_mode: "new".into(),
                    model_id: model,
                    deliver_to,
                    next_run_at: next,
                    ..NewCronJob::default()
                })
                .await?;
            println!("Created the scheduled job {}.", job.id);
            println!("It next runs at:");
            for line in schedule.upcoming_local(Utc::now(), 3) {
                println!("  - {line}");
            }
        }
        CronSubcommand::Update {
            id,
            expression,
            timezone,
            prompt,
            name,
        } => {
            let Some(existing) = store.get_cron_job(&id).await? else {
                bail!("no scheduled job with id {id:?}");
            };
            let mut update = CronJobUpdate {
                name,
                expression: expression.clone(),
                timezone: timezone.clone(),
                prompt,
                ..CronJobUpdate::default()
            };
            if let Some(expression) = expression.as_deref() {
                let zone = timezone.unwrap_or_else(|| existing.timezone.clone());
                let schedule = CronSchedule::parse(expression, &zone).map_err(|error| {
                    let hint = error.hint().unwrap_or("");
                    anyhow::anyhow!("{} {}", error, hint.trim())
                })?;
                update.next_run_at = Some(schedule.next_after(Utc::now()).map(|at| at.to_rfc3339()));
            }
            let job = store.update_cron_job(&id, update).await?;
            println!("Updated the scheduled job {}.", job.id);
        }        CronSubcommand::Delete { id } => {
            if store.delete_cron_job(&id).await? {
                println!("Deleted the scheduled job {id}.");
            } else {
                bail!("no scheduled job with id {id:?}");
            }
        }
        CronSubcommand::Enable { id } => {
            let job = store
                .update_cron_job(
                    &id,
                    CronJobUpdate {
                        enabled: Some(true),
                        ..CronJobUpdate::default()
                    },
                )
                .await?;
            println!("Enabled the scheduled job {}.", job.id);
        }
        CronSubcommand::Disable { id } => {
            let job = store
                .update_cron_job(
                    &id,
                    CronJobUpdate {
                        enabled: Some(false),
                        ..CronJobUpdate::default()
                    },
                )
                .await?;
            println!("Disabled the scheduled job {}.", job.id);
        }
        CronSubcommand::Status => {
            let jobs = store.list_cron_jobs(500).await?;
            let enabled = jobs.iter().filter(|job| job.enabled).count();
            let failing = jobs
                .iter()
                .filter(|job| job.last_status.as_deref() == Some("failed"))
                .count();
            println!("scheduler enabled: {}", config.scheduler.enabled);
            println!("tick:             {}s", config.scheduler.tick_seconds);
            println!("timezone:         {}", config.scheduler.timezone);
            println!(
                "jobs:             {} ({} enabled, {} failing)",
                jobs.len(),
                enabled,
                failing
            );
        }
        CronSubcommand::Preview {
            expression,
            timezone,
            count,
        } => {
            let schedule = CronSchedule::parse(&expression, &timezone).map_err(|error| {
                let hint = error.hint().unwrap_or("");
                anyhow::anyhow!("{} {}", error, hint.trim())
            })?;
            let upcoming = schedule.upcoming_local(Utc::now(), count.clamp(1, 10));
            if upcoming.is_empty() {
                println!("This schedule never fires — check the expression.");
                return Ok(());
            }
            println!("{expression} ({timezone}) fires at:");
            for line in upcoming {
                println!("  - {line}");
            }
        }
    }
    Ok(())
}
