//! `phoenix jobs` — the scheduled jobs that run unattended.

use crate::cli::{JobsArgs, JobsSubcommand};
use anyhow::{bail, Context, Result};
use phoenix_config::{ConfigError, DatabaseEngine};
use phoenix_scheduler::{JobRequest, Scheduler};
use std::sync::Arc;

pub async fn run(args: JobsArgs) -> Result<()> {
    let config = match phoenix_config::Config::load() {
        Ok(config) => config,
        Err(ConfigError::NotFound(_)) => phoenix_config::Config::default(),
        Err(error) => return Err(error.into()),
    };
    let scheduler = match config.database.engine {
        DatabaseEngine::Sqlite => {
            let store = phoenix_storage_surrealdb::Store::new(std::path::Path::new(&config.database.url))
                .map_err(|error| anyhow::anyhow!(error.public_message()))?;
            Scheduler::new(store, crate::setup::scheduler_config(&config))
        }
        DatabaseEngine::Surreal => {
            // This command only manages the durable schedule. Job execution is owned by
            // `phoenix serve`, which still fails closed for SurrealDB until its agent
            // runtime and side effects are backend-neutral. Do not run jobs directly
            // from this CLI path while that runtime gate is in place.
            if matches!(
                &args.command,
                JobsSubcommand::Add { .. } | JobsSubcommand::Resume { .. }
            ) {
                bail!(
                    "SurrealDB scheduled jobs can be inspected or paused, but cannot be dispatched until `phoenix serve` supports the SurrealDB runtime"
                );
            }
            let surreal =
                phoenix_storage_surrealdb::SurrealConfig::from_settings(&config.database.surreal)
                    .map_err(anyhow::Error::msg)?;
            let repositories =
                phoenix_storage_surrealdb::SurrealRepositories::open(&surreal, "local").await?;
            Scheduler::with_repository(
                Arc::clone(&repositories.scheduled_jobs),
                crate::setup::scheduler_config(&config),
            )
        }
    };
    match args.command {
        JobsSubcommand::List => {
            let jobs = scheduler
                .list_jobs()
                .await
                .map_err(|e| anyhow::anyhow!(e.public_message()))?;
            if jobs.is_empty() {
                println!("(no scheduled jobs)");
                return Ok(());
            }
            for job in jobs {
                println!(
                    "{:<28} {:<24} {:<10} next {}",
                    job.id,
                    job.name,
                    job.state.as_str(),
                    job.next_run_at
                );
            }
        }
        JobsSubcommand::Show { id } => {
            let job = scheduler
                .get_job(&id)
                .await
                .map_err(|e| anyhow::anyhow!(e.public_message()))?
                .with_context(|| format!("no job named `{id}`"))?;
            println!("{}", serde_json::to_string_pretty(&job)?);
        }
        JobsSubcommand::Add {
            name,
            prompt,
            schedule,
        } => {
            let request = JobRequest {
                name: name.unwrap_or_default(),
                prompt,
                schedule,
                ..Default::default()
            };
            let job = scheduler
                .create_job(&request, None)
                .await
                .map_err(|e| anyhow::anyhow!(e.public_message()))?;
            println!(
                "Created job {}; it next fires at {}.",
                job.id, job.next_run_at
            );
        }
        JobsSubcommand::Pause { id } => {
            scheduler
                .pause_job(&id)
                .await
                .map_err(|e| anyhow::anyhow!(e.public_message()))?;
            println!("Paused {id}");
        }
        JobsSubcommand::Resume { id } => {
            scheduler
                .resume_job(&id)
                .await
                .map_err(|e| anyhow::anyhow!(e.public_message()))?;
            println!("Resumed {id}");
        }
        JobsSubcommand::Remove { id } => {
            let removed = scheduler
                .remove_job(&id)
                .await
                .map_err(|e| anyhow::anyhow!(e.public_message()))?;
            if removed {
                println!("Removed {id}");
            } else {
                bail!("no job named `{id}`");
            }
        }
        JobsSubcommand::Runs { id } => {
            let runs = scheduler
                .list_runs(&id, 20)
                .await
                .map_err(|e| anyhow::anyhow!(e.public_message()))?;
            if runs.is_empty() {
                println!("(the job has not run yet)");
                return Ok(());
            }
            for run in runs {
                println!(
                    "{}  {}  {}",
                    run.scheduled_instant,
                    run.status,
                    run.detail.as_deref().unwrap_or("")
                );
            }
        }
    }
    Ok(())
}
