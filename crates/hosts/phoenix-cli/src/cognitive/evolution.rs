//! `phoenix evolution` — run and inspect self-evolution jobs.
//!
//! The commands work directly against the local database, so an evolution job shares the
//! server's configuration, its provider credentials and its database without needing a
//! running server. The same service the HTTP API uses performs the promotion, so the two
//! front ends cannot disagree about what a promotion requires.

use anyhow::{bail, Context, Result};
use phoenix_config::Config;
use phoenix_evolution::{
    build_dataset, CandidateRegistry, DatasetSource, EvolutionConfig, EvolutionService,
    EvolutionTarget, TargetKind,
};
use serde_json::{json, Value};

/// Build the service for the local database.
///
/// The provider layer is built from the same configuration the server uses, so a run uses the
/// operator's configured cloud or local models.
async fn service(config: &Config) -> Result<EvolutionService> {
    let (store, _) = crate::exec::open_store(config, false).await?;
    let evolution = EvolutionConfig::from(&config.evolution);
    evolution
        .validate()
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    let registry = CandidateRegistry::new(std::sync::Arc::new(store));
    let models = phoenix_models::build_router(config, None, None)
        .map_err(|error| anyhow::anyhow!("could not build the provider router: {error}"))?;
    Ok(EvolutionService::new(registry, evolution, Some(models)))
}

/// The configuration the CLI uses.
fn load_config() -> Result<Config> {
    Ok(Config::load().unwrap_or_default())
}

/// List the evolution experiments.
pub async fn list(json_output: bool) -> Result<()> {
    let config = load_config()?;
    let service = service(&config).await?;
    let rows = service
        .registry()
        .store()
        .list_evolution_experiments(None, None, 50)
        .await?;
    if json_output {
        let payload: Vec<Value> = rows
            .iter()
            .map(|row| {
                json!({
                    "id": row.id,
                    "target_kind": row.target_kind,
                    "target_name": row.target_name,
                    "status": row.status,
                    "stage": row.stage,
                    "iteration": row.iteration,
                    "baseline_score": row.baseline_score,
                    "best_score": row.best_score,
                    "created_at": row.created_at,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }
    if rows.is_empty() {
        println!("No evolution experiments have been run yet.");
        return Ok(());
    }
    println!(
        "{:<28} {:<12} {:<18} {:>9} {:>9}",
        "ID", "KIND", "STATUS", "BASELINE", "BEST"
    );
    for row in &rows {
        println!(
            "{:<28} {:<12} {:<18} {:>9} {:>9}",
            row.id,
            row.target_kind,
            row.status,
            format_score(row.baseline_score),
            format_score(row.best_score),
        );
    }
    Ok(())
}

/// Show one experiment.
pub async fn show(experiment_id: &str) -> Result<()> {
    let config = load_config()?;
    let service = service(&config).await?;
    let experiment = service
        .registry()
        .experiment(experiment_id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("there is no experiment `{experiment_id}`"))?;
    let candidates = service.registry().candidates(experiment_id).await?;
    let decisions = service.registry().decisions(experiment_id).await?;
    let payload = json!({
        "id": experiment.id,
        "target": experiment.target.key(),
        "status": experiment.status,
        "stage": experiment.stage,
        "iteration": experiment.iteration,
        "baseline_score": experiment.baseline_score,
        "best_score": experiment.best_score,
        "error": experiment.error,
        "created_at": experiment.created_at,
        "candidates": candidates.iter().map(|candidate| json!({
            "id": candidate.id,
            "iteration": candidate.iteration,
            "state": candidate.state.as_str(),
            "composite": candidate.composite,
            "rejection_reason": candidate.rejection_reason,
            "rationale": candidate.rationale,
        })).collect::<Vec<_>>(),
        "decisions": decisions.iter().map(|decision| json!({
            "candidate_id": decision.candidate_id,
            "decision": decision.decision,
            "reason": decision.reason,
            "decided_by": decision.decided_by,
            "created_at": decision.created_at,
        })).collect::<Vec<_>>(),
    });
    println!("{}", serde_json::to_string_pretty(&payload)?);
    Ok(())
}

/// Show the candidates of an experiment.
pub async fn candidates(experiment_id: &str) -> Result<()> {
    let config = load_config()?;
    let service = service(&config).await?;
    let candidates = service.registry().candidates(experiment_id).await?;
    if candidates.is_empty() {
        println!("This experiment produced no candidates.");
        return Ok(());
    }
    println!(
        "{:<28} {:>4} {:<12} {:>9}  {}",
        "ID", "ITER", "STATE", "SCORE", "REASON"
    );
    for candidate in &candidates {
        println!(
            "{:<28} {:>4} {:<12} {:>9}  {}",
            candidate.id,
            candidate.iteration,
            candidate.state.as_str(),
            format_score(candidate.composite),
            candidate.rejection_reason.clone().unwrap_or_default(),
        );
    }
    Ok(())
}

/// Start an evolution run.
pub async fn start(
    target_kind: &str,
    target_name: &str,
    dataset_source: Option<&str>,
    dataset_path: Option<&str>,
    iterations: Option<usize>,
    population_size: Option<usize>,
    baseline: Option<&str>,
) -> Result<()> {
    let config = load_config()?;
    let mut service = service(&config).await?;
    let kind = TargetKind::parse(target_kind.trim())
        .ok_or_else(|| anyhow::anyhow!("unknown target kind `{target_kind}`"))?;
    let target = EvolutionTarget::new(kind, target_name.trim().to_string());
    if target.name.is_empty() {
        bail!("the target name must not be empty");
    }
    let current = match kind {
        TargetKind::Skill => {
            phoenix_evolution::skill::validate_skill_name(&target.name)?;
            phoenix_evolution::skill::find_skill(&target.name, None)?.body
        }
        _ => baseline.map(str::to_string).ok_or_else(|| {
            anyhow::anyhow!("a prompt or tool-description target needs --baseline")
        })?,
    };

    if let Some(iterations) = iterations {
        service = service.with_iterations(iterations);
    }
    if let Some(population) = population_size {
        service = service.with_population_size(population);
    }

    let source = match dataset_source.unwrap_or("synthetic").trim() {
        "synthetic" => DatasetSource::Synthetic,
        "golden" => DatasetSource::Golden,
        "session_history" => DatasetSource::SessionHistory,
        other => bail!("unknown dataset source `{other}`"),
    };
    let golden = match dataset_path {
        Some(path) => Some(
            std::fs::read_to_string(path)
                .with_context(|| format!("could not read the dataset at {path}"))?,
        ),
        None => None,
    };

    // The dataset is built once up front so a malformed golden set is refused before the
    // run starts.
    build_dataset(
        service.config(),
        source,
        &current,
        golden.as_deref(),
        Vec::new(),
    )?;

    let experiment_id = format!("exp_{}", phoenix_core::EventId::new().simple());
    let outcome = service
        .start(
            &target,
            &current,
            source,
            golden.as_deref(),
            Vec::new(),
            &experiment_id,
        )
        .await?;
    let payload = json!({
        "experiment_id": experiment_id,
        "target": target.key(),
        "stage": outcome.stage.as_str(),
        "iterations": outcome.iterations,
        "baseline_score": outcome.baseline_score,
        "best_score": outcome.best_score,
        "improved": outcome.improved(),
        "promotion": outcome.promotion,
        "error": outcome.error,
        "candidates": outcome.candidates.iter().map(|candidate| json!({
            "id": candidate.id,
            "iteration": candidate.iteration,
            "state": candidate.state.as_str(),
            "composite": candidate.composite,
            "rejection_reason": candidate.rejection_reason,
        })).collect::<Vec<_>>(),
    });
    println!("{}", serde_json::to_string_pretty(&payload)?);
    Ok(())
}

/// Approve a candidate.
pub async fn approve(
    experiment_id: &str,
    candidate_id: Option<&str>,
    reason: Option<&str>,
) -> Result<()> {
    let config = load_config()?;
    let service = service(&config).await?;
    let result = service
        .approve(experiment_id, candidate_id, "operator", reason)
        .await?;
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "experiment_id": experiment_id,
            "candidate_id": result.candidate_id,
            "state": "approved",
            "decided_by": result.decided_by,
        }))?
    );
    Ok(())
}

/// Promote an approved candidate.
pub async fn promote(
    experiment_id: &str,
    candidate_id: Option<&str>,
    reason: Option<&str>,
) -> Result<()> {
    let config = load_config()?;
    let service = service(&config).await?;
    let result = service
        .promote(experiment_id, candidate_id, "operator", reason)
        .await?;
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "experiment_id": experiment_id,
            "candidate_id": result.candidate_id,
            "target": result.target.key(),
            "version": result.version,
            "state": "promoted",
            "decided_by": result.decided_by,
        }))?
    );
    Ok(())
}

/// Roll a target back to a previous version.
pub async fn rollback(
    experiment_id: &str,
    version: Option<i64>,
    reason: Option<&str>,
) -> Result<()> {
    let config = load_config()?;
    let service = service(&config).await?;
    let result = service
        .rollback(experiment_id, version, "operator", reason)
        .await?;
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "experiment_id": experiment_id,
            "target": result.target.key(),
            "version": result.version,
            "state": "rolled_back",
            "decided_by": result.decided_by,
        }))?
    );
    Ok(())
}

/// Export an experiment's report.
pub async fn report(experiment_id: &str) -> Result<()> {
    let config = load_config()?;
    let service = service(&config).await?;
    let experiment = service
        .registry()
        .experiment(experiment_id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("there is no experiment `{experiment_id}`"))?;
    let candidates = service.registry().candidates(experiment_id).await?;
    let decisions = service.registry().decisions(experiment_id).await?;
    let evaluations = service
        .registry()
        .store()
        .list_evolution_evaluations(experiment_id)
        .await?;
    let payload = json!({
        "experiment": {
            "id": experiment.id,
            "target": experiment.target.key(),
            "status": experiment.status,
            "stage": experiment.stage,
            "iteration": experiment.iteration,
            "baseline_score": experiment.baseline_score,
            "best_score": experiment.best_score,
            "error": experiment.error,
            "created_at": experiment.created_at,
        },
        "candidates": candidates.iter().map(|candidate| json!({
            "id": candidate.id,
            "iteration": candidate.iteration,
            "state": candidate.state.as_str(),
            "composite": candidate.composite,
            "rejection_reason": candidate.rejection_reason,
            "rationale": candidate.rationale,
        })).collect::<Vec<_>>(),
        "evaluations": evaluations.iter().map(|row| json!({
            "id": row.id,
            "candidate_id": row.candidate_id,
            "split": row.split,
            "examples": row.examples,
            "score": row.score,
        })).collect::<Vec<_>>(),
        "decisions": decisions.iter().map(|decision| json!({
            "candidate_id": decision.candidate_id,
            "decision": decision.decision,
            "reason": decision.reason,
            "decided_by": decision.decided_by,
            "created_at": decision.created_at,
        })).collect::<Vec<_>>(),
    });
    println!("{}", serde_json::to_string_pretty(&payload)?);
    Ok(())
}

/// Show the configured bounds.
pub async fn config() -> Result<()> {
    let config = load_config()?;
    let evolution = &config.evolution;
    println!("{}", serde_json::to_string_pretty(evolution)?);
    Ok(())
}

/// List the artifacts that can be optimised.
pub async fn targets() -> Result<()> {
    let mut found: Vec<Value> = Vec::new();
    let root = std::env::current_dir().ok();
    for dir in phoenix_skills::default_skill_dirs(root.as_deref()) {
        if !dir.is_dir() {
            continue;
        }
        let mut stack = vec![dir];
        let mut visited = 0usize;
        while let Some(current) = stack.pop() {
            visited += 1;
            if visited > 5_000 {
                break;
            }
            let Ok(entries) = std::fs::read_dir(&current) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.file_name().and_then(|name| name.to_str()) != Some("SKILL.md") {
                    continue;
                }
                if let Ok(document) = phoenix_evolution::skill::SkillDocument::load(&path) {
                    found.push(json!({
                        "kind": "skill",
                        "name": document.name,
                        "description": document.description,
                        "path": path.to_string_lossy(),
                    }));
                }
            }
        }
    }
    found.sort_by(|left, right| {
        left.get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .cmp(
                right
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            )
    });
    if found.is_empty() {
        println!("No optimisable targets were found.");
        return Ok(());
    }
    println!("{:<12} {:<28} {}", "KIND", "NAME", "DESCRIPTION");
    for entry in &found {
        println!(
            "{:<12} {:<28} {}",
            entry
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or_default(),
            entry
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default(),
            entry
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        );
    }
    Ok(())
}

fn format_score(value: Option<f64>) -> String {
    match value {
        Some(score) => format!("{score:.3}"),
        None => "-".to_string(),
    }
}
