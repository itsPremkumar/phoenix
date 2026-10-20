use std::{io::BufRead, path::PathBuf, time::Duration};

use anyhow::{anyhow, bail, Context, Result};
use phoenix_config::Config;
use phoenix_evolution::{
    approve_candidate, promote_candidate, rollback_promotion, run_skill_evolution_with_executor,
    EvaluationExample, EvolutionConfig, EvolutionRegistry, PhoenixAgentExecutor, SkillConstraints,
};
use phoenix_models::build_router;
use tokio_util::sync::CancellationToken;

use crate::cli::{EvolveArgs, EvolveSubcommand};

pub async fn run(args: EvolveArgs) -> Result<()> {
    match args.command {
        EvolveSubcommand::Run(args) => {
            let config = Config::load().context("load Phoenix configuration")?;
            let examples = load_dataset(&args.dataset)?;
            let model = args
                .model
                .or_else(|| config.default_model.clone())
                .ok_or_else(|| anyhow!("configure a default model or pass --model"))?;
            let model = config.resolve_model_id(&model).unwrap_or(model);
            let judge = args.judge_model.unwrap_or_else(|| model.clone());
            let judge = config.resolve_model_id(&judge).unwrap_or(judge);
            let router = build_router(&config, None, None).map_err(|e| anyhow!(e.to_string()))?;
            let mut evaluation_config = config.clone();
            evaluation_config.default_model = Some(model.clone());
            let executor = PhoenixAgentExecutor {
                config: evaluation_config,
                models: router.clone(),
            };
            let _store = phoenix_storage::Store::new(std::path::Path::new(&config.database.url))
                .context("initialize Phoenix database and migrations")?;
            drop(_store);
            let registry = EvolutionRegistry::open(&config.database.url)
                .context("open Phoenix evolution registry")?;
            let cancel = CancellationToken::new();
            let signal_cancel = cancel.clone();
            tokio::spawn(async move {
                if tokio::signal::ctrl_c().await.is_ok() {
                    signal_cancel.cancel();
                }
            });
            let settings = EvolutionConfig {
                model,
                judge_model: judge,
                max_iterations: args.iterations,
                candidates_per_iteration: args.candidates_per_iteration,
                max_examples: args.max_examples,
                max_tokens: args.max_tokens,
                max_cost_usd: args.max_cost_usd,
                timeout: Duration::from_secs(args.timeout_seconds),
                max_concurrency: args.max_concurrency,
                repeats: args.repeats,
                min_holdout_improvement: args.min_holdout_improvement,
                constraints: SkillConstraints {
                    max_bytes: args.max_skill_bytes,
                    max_growth_ratio: args.max_growth_ratio,
                },
            };
            let report = run_skill_evolution_with_executor(
                &router,
                &registry,
                &args.skill_root,
                &args.skill,
                &examples,
                &settings,
                cancel,
                &executor,
            )
            .await?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            if let Some(id) = report.best_candidate_id {
                eprintln!("Review candidate {id}; approve and promote explicitly with `phoenix evolve approve {id}` then `phoenix evolve promote {id} --skill-root <path>`. ");
            }
            Ok(())
        }
        EvolveSubcommand::Approve(args) => {
            let registry = open_registry()?;
            approve_candidate(&registry, &args.id).await?;
            println!(
                "Approved candidate {}. Promotion remains a separate explicit action.",
                args.id
            );
            Ok(())
        }
        EvolveSubcommand::Promote(args) => {
            let registry = open_registry()?;
            promote_candidate(&registry, &args.skill_root, &args.id).await?;
            println!(
                "Promoted candidate {} with a backup under .phoenix/evolution/backups/.",
                args.id
            );
            Ok(())
        }
        EvolveSubcommand::Rollback(args) => {
            let registry = open_registry()?;
            rollback_promotion(&registry, &args.skill_root, &args.id).await?;
            println!("Rolled back promotion {}.", args.id);
            Ok(())
        }
        EvolveSubcommand::Status(args) => {
            let registry = open_registry()?;
            match registry.candidate(&args.id).await {
                Ok(candidate) => println!("{}", serde_json::to_string_pretty(&candidate)?),
                Err(_) => {
                    let run = registry.run(&args.id).await?;
                    println!("{}", serde_json::to_string_pretty(&run)?);
                }
            }
            Ok(())
        }
    }
}

fn open_registry() -> Result<EvolutionRegistry> {
    let config = Config::load().context("load Phoenix configuration")?;
    let _store = phoenix_storage::Store::new(std::path::Path::new(&config.database.url))
        .context("initialize Phoenix database and migrations")?;
    drop(_store);
    EvolutionRegistry::open(&config.database.url).context("open Phoenix evolution registry")
}

fn load_dataset(path: &PathBuf) -> Result<Vec<EvaluationExample>> {
    let file = std::fs::File::open(path)
        .with_context(|| format!("open evaluation dataset {}", path.display()))?;
    let mut examples = Vec::new();
    for (line_no, line) in std::io::BufReader::new(file).lines().enumerate() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let example: EvaluationExample = serde_json::from_str(&line)
            .with_context(|| format!("invalid JSONL at line {}", line_no + 1))?;
        if !matches!(example.split.as_str(), "train" | "validation" | "holdout") {
            bail!(
                "line {} has invalid split; use train, validation, or holdout",
                line_no + 1
            );
        }
        examples.push(example);
    }
    Ok(examples)
}
