//! `phoenix recipe run` — execute a recipe's plan.
//!
//! The run uses the same agent runtime the chat surface and `phoenix exec` use: the same
//! tool registry, the same policy, the same persisted run lifecycle. A recipe does not get
//! a privileged path.

use anyhow::{Context, Result};
use phoenix_agent::{AgentRunner, RecipeRunner};
use phoenix_config::Config;
use phoenix_core::ThreadId;
pub use phoenix_recipes::RecipePlan;
use phoenix_storage_surrealdb::Store;

use crate::exec::open_store;

/// Run a recipe.
pub async fn run(name: &str, params: &[String], json: bool, thread: Option<&str>) -> Result<()> {
    let values = crate::recipe::parse_params(params)?;
    // The plan carries the recipe's directory, so a sub-recipe's path and an
    // `{% include %}` resolve against the recipe's own directory.
    let plan = phoenix_recipes::loader::load_recipe_plan(name, &values)
        .map_err(|error| anyhow::anyhow!("{error}"))?;

    let config = Config::load().unwrap_or_default();
    let (store, _ephemeral) = open_store(&config, false).await?;
    let thread_id = resolve_thread(&store, thread).await?;
    let agent = build_agent(&config, store.clone()).await?;
    let runner = RecipeRunner::new(agent);

    let outcome = runner.run_durable(thread_id, &plan, name).await?;

    report(&outcome, json);
    if outcome.succeeded {
        Ok(())
    } else {
        std::process::exit(1);
    }
}

/// Resume an interrupted recipe run.
///
/// The run's durable record says which steps finished, so the resume starts at the first
/// step that has not — and a step that failed continues from the attempt it reached, so a
/// resume cannot turn a bounded retry policy into an unbounded one.
pub async fn resume(run_id: &str, json: bool) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _ephemeral) = open_store(&config, false).await?;
    let agent = build_agent(&config, store.clone()).await?;
    let runner = RecipeRunner::new(agent);
    let outcome = runner.resume(run_id).await?;
    report(&outcome, json);
    if outcome.succeeded {
        Ok(())
    } else {
        std::process::exit(1);
    }
}

/// List the recorded recipe runs.
pub async fn runs(thread: Option<&str>, json: bool) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _ephemeral) = open_store(&config, false).await?;
    let rows = match thread {
        Some(thread) => store.list_recipe_runs_for_thread(thread, 100).await?,
        None => store.list_resumable_recipe_runs(100).await?,
    };
    if json {
        let payload: Vec<_> = rows
            .iter()
            .map(|row| {
                serde_json::json!({
                    "id": row.id,
                    "recipe": row.recipe_name,
                    "thread_id": row.thread_id,
                    "state": row.state,
                    "steps": row.step_states().len(),
                    "created_at": row.created_at,
                    "ended_at": row.ended_at,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }
    if rows.is_empty() {
        println!("no recipe runs were recorded.");
        return Ok(());
    }
    println!("{:<40} {:<24} {:<12} {}", "ID", "RECIPE", "STATE", "THREAD");
    for row in rows {
        println!(
            "{:<40} {:<24} {:<12} {}",
            row.id, row.recipe_name, row.state, row.thread_id
        );
    }
    Ok(())
}

/// Print a run's outcome.
fn report(outcome: &phoenix_agent::RecipeRunOutcome, json: bool) {
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "thread_id": outcome.thread_id.to_string(),
                "run_id": outcome.run_id,
                "succeeded": outcome.succeeded,
                "output": outcome.output,
                "error": outcome.error,
                "steps": outcome
                    .steps
                    .iter()
                    .map(|step| serde_json::json!({
                        "id": step.id,
                        "attempts": step.attempts,
                        "succeeded": step.succeeded,
                        "error": step.error,
                        "output": step.output,
                    }))
                    .collect::<Vec<_>>(),
            }))
            .unwrap_or_default()
        );
        return;
    }
    for step in &outcome.steps {
        let state = if step.succeeded { "ok" } else { "failed" };
        println!(
            "[{state}] {} ({} attempt{})",
            step.id,
            step.attempts,
            if step.attempts == 1 { "" } else { "s" }
        );
        if let Some(error) = &step.error {
            println!("    {error}");
        }
    }
    if let Some(output) = &outcome.output {
        println!("\n{output}");
    }
}

/// Build the agent a recipe runs on.
async fn build_agent(config: &Config, store: Store) -> Result<AgentRunner> {
    let usage_sink = std::sync::Arc::new(crate::usage::StoreUsageSink::new(store.clone()));
    let models = phoenix_models::build_router(config, Some(usage_sink), None)
        .map_err(|error| anyhow::anyhow!("cannot build the model router: {error}"))?;
    let (tools, _plugin_host, _statuses) =
        crate::setup::build_tooling(config, store.clone(), false)
            .await
            .map_err(|error| anyhow::anyhow!("cannot assemble tools: {error}"))?;
    let reviewer = crate::setup::guardian_approval_reviewer(config, &models);
    let mut agent = AgentRunner::new(store, config.clone(), models, tools);
    if let Some(reviewer) = reviewer {
        agent = agent.with_approval_reviewer(reviewer);
    }
    Ok(agent)
}

/// Find or create the thread the recipe runs in.
async fn resolve_thread(store: &Store, requested: Option<&str>) -> Result<ThreadId> {
    if let Some(requested) = requested {
        let thread_id: ThreadId = requested
            .parse()
            .with_context(|| format!("`{requested}` is not a thread id"))?;
        if store.get_thread(thread_id).await?.is_none() {
            anyhow::bail!("thread `{requested}` was not found");
        }
        return Ok(thread_id);
    }
    let thread_id = ThreadId::new();
    let workspace = std::env::current_dir()
        .ok()
        .map(|path| path.to_string_lossy().into_owned());
    store
        .create_thread(thread_id, Some("recipe run"), workspace.as_deref())
        .await?;
    Ok(thread_id)
}
