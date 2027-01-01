use anyhow::{bail, Context, Result};
use phoenix_config::Config;
use phoenix_evolution::{
    build_dataset, Candidate, CandidateRegistry, DatasetSource, DecisionRecord, EvalExample,
    EvolutionConfig, EvolutionOutcome, EvolutionService, EvolutionTarget, StoredVersion,
    TargetKind,
};
use serde_json::{json, Value};

async fn service(config: &Config) -> Result<EvolutionService> {
    let (store, _) = crate::exec::open_store(config, false).await?;
    let store = std::sync::Arc::new(store);
    let usage_sink = std::sync::Arc::new(crate::governance::usage::StoreUsageSink::new(
        store.as_ref().clone(),
    ));
    let evolution = EvolutionConfig::from(&config.evolution);
    evolution
        .validate()
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    let registry = CandidateRegistry::new(store);
    let models = phoenix_models::build_router(config, Some(usage_sink), None)
        .map_err(|error| anyhow::anyhow!("could not build the provider router: {error}"))?;
    Ok(EvolutionService::new(registry, evolution, Some(models)))
}

fn load_config() -> Result<Config> {
    match Config::load() {
        Ok(config) => Ok(config),
        Err(phoenix_config::ConfigError::NotFound(_)) => Ok(Config::default()),
        Err(error) => Err(anyhow::anyhow!(
            "the configuration could not be loaded: {error}. Fix phoenix.toml, or point \
             PHOENIX_CONFIG at the file to use."
        )),
    }
}

/// The live stored version of a target, if any.
///
/// The live pointer is the effective content of the target: a fresh run must
/// optimize what is actually active rather than stale on-disk text.
fn live_version(versions: &[StoredVersion]) -> Option<&StoredVersion> {
    versions.iter().find(|version| version.live)
}

/// The live version number, or 0 when the target has no live version.
fn live_version_number(versions: &[StoredVersion]) -> i64 {
    live_version(versions).map_or(0, |version| version.version)
}

fn candidate_report(candidate: &Candidate) -> Value {
    json!({
        "id": candidate.id,
        "iteration": candidate.iteration,
        "state": candidate.state.as_str(),
        "composite": candidate.composite,
        "rejection_reason": candidate.rejection_reason,
        "rationale": candidate.rationale,
    })
}

fn decision_report(decision: &DecisionRecord) -> Value {
    json!({
        "candidate_id": decision.candidate_id,
        "decision": decision.decision,
        "reason": decision.reason,
        "decided_by": decision.decided_by,
        "actor_role": decision.actor_role,
        "baseline_version": decision.baseline_version,
        "candidate_digest": decision.candidate_digest,
        "result_version": decision.result_version,
        "created_at": decision.created_at,
    })
}

/// The body of a stored skill version.
///
/// A promotion stores a whole reassembled SKILL.md (frontmatter and body),
/// while a run optimizes only the body. A stored version that cannot be parsed
/// is refused instead of being truncated into a misleading baseline.
fn stored_skill_body(target_name: &str, version: &StoredVersion) -> Result<String> {
    let document = phoenix_evolution::skill::SkillDocument::parse(
        std::path::PathBuf::from(target_name),
        version.body.clone(),
    )
    .map_err(|error| {
        anyhow::anyhow!(
            "the live version {} of the skill `{target_name}` is not a valid skill document: \
             {error}. Roll the target back or re-promote a reviewed candidate.",
            version.version
        )
    })?;
    Ok(document.body)
}

/// The text a fresh run starts from.
///
/// When a version is live it is the effective content and wins over the
/// on-disk skill or the caller's `--baseline`; otherwise the caller-supplied
/// text is used. Empty content is refused: it would evaluate every candidate
/// against nothing.
fn baseline_text(
    kind: TargetKind,
    target_name: &str,
    disk: Option<&str>,
    live: Option<&StoredVersion>,
) -> Result<String> {
    let text = match live {
        Some(version) => match kind {
            TargetKind::Skill => stored_skill_body(target_name, version)?,
            _ => version.body.clone(),
        },
        None => match disk {
            Some(text) => text.to_string(),
            None if kind == TargetKind::Skill => {
                bail!("the skill `{target_name}` has no readable SKILL.md and no stored version")
            }
            None => bail!("a prompt or tool-description target needs --baseline"),
        },
    };
    if text.trim().is_empty() {
        bail!("the target's current text is empty");
    }
    Ok(text)
}

/// The live version the latest approval of a candidate was made against.
///
/// A promotion is guarded by the state the reviewer actually saw: when the
/// target has moved since the approval, the service refuses the stale
/// promotion instead of stacking a new version on a baseline nobody reviewed.
fn approved_checkpoint(decisions: &[DecisionRecord], candidate_id: &str) -> Option<i64> {
    decisions
        .iter()
        .rev()
        .find(|decision| {
            decision.decision == "approved"
                && decision.candidate_id.as_deref() == Some(candidate_id)
        })
        .and_then(|decision| decision.baseline_version)
}

/// What a non-terminal experiment row needs after a run stopped without
/// recording its own outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StatusRepair {
    None,
    RecordCancelled,
    RecordFailed,
}

/// The repair a client owes an experiment whose run just ended.
///
/// Only a `running` row is repaired: a terminal status is evidence and is
/// never overwritten, and an unrecognised stored status is left untouched
/// rather than guessed at.
fn status_repair(status: &str, interrupted: bool) -> StatusRepair {
    if status != "running" {
        return StatusRepair::None;
    }
    if interrupted {
        StatusRepair::RecordCancelled
    } else {
        StatusRepair::RecordFailed
    }
}

/// Persist a terminal experiment status when the run ended without one.
///
/// This is what keeps the status durable when the initiating client stops
/// waiting (Ctrl+C or a dropped run): the experiment row, not the client
/// connection, is the record of what happened.
async fn repair_experiment_status(
    service: &EvolutionService,
    experiment_id: &str,
    interrupted: bool,
    error: Option<&str>,
) -> Result<()> {
    let Some(experiment) = service.registry().experiment(experiment_id).await? else {
        return Ok(());
    };
    let (status, stage, detail) = match status_repair(&experiment.status, interrupted) {
        StatusRepair::None => return Ok(()),
        StatusRepair::RecordCancelled => ("cancelled", "cancelled", "interrupted by the operator"),
        StatusRepair::RecordFailed => (
            "failed",
            "failed",
            error.unwrap_or("the run ended without a recorded outcome"),
        ),
    };
    service
        .registry()
        .finish_experiment(
            experiment_id,
            status,
            stage,
            experiment.baseline_score,
            experiment.best_score,
            Some(detail),
        )
        .await?;
    tracing::info!(
        experiment = experiment_id,
        status,
        detail,
        "recorded a terminal evolution status after the client stopped waiting"
    );
    Ok(())
}

/// Start an evolution run and keep its durable status terminal even when the
/// operator disconnects the terminal.
///
/// Ctrl+C drops the in-flight run (its own guards cancel the agent work) and
/// records the experiment as cancelled before the process exits.
async fn run_until_interrupted(
    service: &EvolutionService,
    target: &EvolutionTarget,
    baseline: &str,
    source: DatasetSource,
    golden: Option<&str>,
    history: Vec<EvalExample>,
    experiment_id: &str,
) -> Result<EvolutionOutcome> {
    let run = service.start(target, baseline, source, golden, history, experiment_id);
    tokio::select! {
        result = run => result.map_err(anyhow::Error::from),
        _ = tokio::signal::ctrl_c() => {
            if let Err(repair_error) =
                repair_experiment_status(service, experiment_id, true, None).await
            {
                return Err(repair_error.context(format!(
                    "the evolution run was interrupted and experiment `{experiment_id}` could not \
                     be marked cancelled"
                )));
            }
            bail!(
                "the evolution run was interrupted; experiment `{experiment_id}` is recorded as \
                 cancelled"
            )
        }
    }
}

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
    let versions = service.registry().versions(&experiment.target).await?;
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
        "candidates": candidates.iter().map(candidate_report).collect::<Vec<_>>(),
        "versions": versions.iter().map(|version| json!({
            "version": version.version,
            "live": version.live,
            "source_candidate_id": version.source_candidate_id,
            "created_at": version.created_at,
        })).collect::<Vec<_>>(),
        "decisions": decisions.iter().map(decision_report).collect::<Vec<_>>(),
    });
    println!("{}", serde_json::to_string_pretty(&payload)?);
    Ok(())
}

pub async fn candidates(experiment_id: &str) -> Result<()> {
    let config = load_config()?;
    let service = service(&config).await?;
    let candidates = service.registry().candidates(experiment_id).await?;
    if candidates.is_empty() {
        println!("This experiment produced no candidates.");
        return Ok(());
    }
    println!(
        "{:<28} {:>4} {:<12} {:>9}  REASON",
        "ID", "ITER", "STATE", "SCORE"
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

/// Authorized session history for a run, read from the `--dataset` file.
///
/// The entries are attributed to the local operator's owner scope before any
/// of them can enter a dataset: another owner's history is refused, never
/// mixed in. The `evolution.allow_session_history` setting is checked later
/// by `build_dataset`, which also re-validates the converted entries.
fn session_history_examples(text: Option<&str>, owner: &str) -> Result<Vec<EvalExample>> {
    let text = text.ok_or_else(|| {
        anyhow::anyhow!(
            "the session_history dataset source needs --dataset pointing at exported history"
        )
    })?;
    let dataset = phoenix_evolution::SessionHistoryDataset::from_json(text)
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    dataset
        .into_examples_for_owner(owner)
        .map_err(|error| anyhow::anyhow!("{error}"))
}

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
    // The live stored version is the effective content: optimize it, not the
    // on-disk skill or the caller's baseline, when one exists.
    let versions = service.registry().versions(&target).await?;
    let live = live_version(&versions);
    let disk = match kind {
        TargetKind::Skill => {
            phoenix_evolution::skill::validate_skill_name(&target.name)?;
            match live {
                Some(_) => None,
                None => Some(phoenix_evolution::skill::find_skill(&target.name, None)?.body),
            }
        }
        _ => baseline.map(str::to_string),
    };
    let current = baseline_text(kind, &target.name, disk.as_deref(), live)?;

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
    let dataset_text = match dataset_path {
        Some(path) => Some(
            std::fs::read_to_string(path)
                .with_context(|| format!("could not read the dataset at {path}"))?,
        ),
        None => None,
    };
    let golden = dataset_text.as_deref();
    // Session history is only usable when every entry belongs to the local
    // operator's owner scope. `build_dataset` re-checks the converted entries
    // (nonempty, one source, well-formed ids) before the run starts.
    let history = match source {
        DatasetSource::SessionHistory => {
            session_history_examples(golden, phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE)?
        }
        _ => Vec::new(),
    };

    build_dataset(service.config(), source, &current, golden, history.clone())?;

    let experiment_id = format!("exp_{}", phoenix_core::EventId::new().simple());
    let outcome = match run_until_interrupted(
        &service,
        &target,
        &current,
        source,
        golden,
        history,
        &experiment_id,
    )
    .await
    {
        Ok(outcome) => outcome,
        Err(error) => {
            if let Err(repair_error) =
                repair_experiment_status(&service, &experiment_id, false, Some(&error.to_string()))
                    .await
            {
                tracing::warn!(
                    experiment = %experiment_id,
                    %repair_error,
                    "could not record a terminal status for the failed evolution run"
                );
            }
            return Err(error);
        }
    };
    let persisted_status = service
        .registry()
        .experiment(&experiment_id)
        .await?
        .map(|experiment| experiment.status);
    let payload = json!({
        "experiment_id": experiment_id,
        "experiment_status": persisted_status,
        "target": target.key(),
        "baseline_version": live_version_number(&versions),
        "baseline_source": if live.is_some() {
            "registry"
        } else if kind == TargetKind::Skill {
            "skill_file"
        } else {
            "caller"
        },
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

pub async fn approve(
    experiment_id: &str,
    candidate_id: Option<&str>,
    reason: Option<&str>,
) -> Result<()> {
    let config = load_config()?;
    let service = service(&config).await?;
    let actor = phoenix_evolution::DecisionActor::local_operator();
    let result = service
        .approve(experiment_id, candidate_id, &actor, reason, None, None)
        .await?;
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "experiment_id": experiment_id,
            "candidate_id": result.candidate_id,
            "state": "approved",
            "decided_by": result.decided_by,
            "candidate_digest": result.candidate_digest,
        }))?
    );
    Ok(())
}

pub async fn promote(
    experiment_id: &str,
    candidate_id: Option<&str>,
    reason: Option<&str>,
) -> Result<()> {
    let config = load_config()?;
    let service = service(&config).await?;
    let actor = phoenix_evolution::DecisionActor::local_operator();
    // A named candidate is promoted only against the baseline its approval
    // recorded. The service re-checks this version inside the commit
    // transaction, so a target that moved since the review is refused.
    let expected_version = match candidate_id {
        Some(id) => approved_checkpoint(&service.registry().decisions(experiment_id).await?, id),
        None => None,
    };
    let result = service
        .promote(
            experiment_id,
            candidate_id,
            &actor,
            reason,
            expected_version,
            None,
        )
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
            "candidate_digest": result.candidate_digest,
            "approved_baseline": expected_version,
        }))?
    );
    Ok(())
}

pub async fn rollback(
    experiment_id: &str,
    version: Option<i64>,
    reason: Option<&str>,
) -> Result<()> {
    let config = load_config()?;
    let service = service(&config).await?;
    let actor = phoenix_evolution::DecisionActor::local_operator();
    let result = service
        .rollback(experiment_id, version, &actor, reason)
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
        "candidates": candidates.iter().map(candidate_report).collect::<Vec<_>>(),
        "evaluations": evaluations.iter().map(|row| json!({
            "id": row.id,
            "candidate_id": row.candidate_id,
            "split": row.split,
            "examples": row.examples,
            "score": row.score,
        })).collect::<Vec<_>>(),
        "decisions": decisions.iter().map(decision_report).collect::<Vec<_>>(),
    });
    println!("{}", serde_json::to_string_pretty(&payload)?);
    Ok(())
}

pub async fn config() -> Result<()> {
    let config = load_config()?;
    let evolution = &config.evolution;
    println!("{}", serde_json::to_string_pretty(evolution)?);
    Ok(())
}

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
    println!("{:<12} {:<28} DESCRIPTION", "KIND", "NAME");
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_projection_keeps_candidate_and_decision_fields() {
        let candidate = Candidate::proposed(
            "candidate-a",
            "experiment-a",
            4,
            TargetKind::Skill,
            "release",
            "Step one",
        );
        assert_eq!(
            candidate_report(&candidate),
            json!({
                "id": "candidate-a",
                "iteration": 4,
                "state": "proposed",
                "composite": null,
                "rejection_reason": null,
                "rationale": null,
            })
        );

        let decision = decision("approved", Some("candidate-a"), Some(3));
        assert_eq!(
            decision_report(&decision),
            json!({
                "candidate_id": "candidate-a",
                "decision": "approved",
                "reason": null,
                "decided_by": "usr_reviewer",
                "actor_role": "operator",
                "baseline_version": 3,
                "candidate_digest": "digest",
                "result_version": null,
                "created_at": "2026-12-23T00:00:00Z",
            })
        );
    }

    fn version(number: i64, body: &str, live: bool) -> StoredVersion {
        StoredVersion {
            version: number,
            body: body.to_string(),
            live,
            source_candidate_id: None,
            created_at: "2026-12-23T00:00:00Z".to_string(),
        }
    }

    #[test]
    fn the_live_version_is_the_effective_one() {
        let versions = [version(1, "one", false), version(2, "two", true)];
        assert_eq!(
            live_version(&versions).map(|row| row.version),
            Some(2),
            "only the live row is effective"
        );
        assert_eq!(live_version_number(&versions), 2);
    }

    #[test]
    fn a_target_without_a_live_version_is_version_zero() {
        assert_eq!(live_version_number(&[]), 0);
        let versions = [version(1, "one", false)];
        assert!(live_version(&versions).is_none());
        assert_eq!(live_version_number(&versions), 0);
    }

    #[test]
    fn a_fresh_run_starts_from_the_live_version_not_the_disk_text() {
        let live = version(4, "the promoted instructions", true);
        let text = baseline_text(
            TargetKind::Prompt,
            "system",
            Some("old disk text"),
            Some(&live),
        )
        .unwrap();
        assert_eq!(text, "the promoted instructions");
    }

    #[test]
    fn a_fresh_run_without_a_live_version_uses_the_caller_text() {
        let text =
            baseline_text(TargetKind::Prompt, "system", Some("the disk text"), None).unwrap();
        assert_eq!(text, "the disk text");
    }

    #[test]
    fn a_prompt_run_without_any_text_is_refused() {
        let error = baseline_text(TargetKind::Prompt, "system", None, None).unwrap_err();
        assert!(error.to_string().contains("--baseline"), "{error}");
    }

    #[test]
    fn a_live_skill_version_is_split_back_into_its_body() {
        let live = version(
            2,
            "---\nname: release\ndescription: cut a release\n---\n\nStep one.",
            true,
        );
        let text = baseline_text(TargetKind::Skill, "release", None, Some(&live)).unwrap();
        assert_eq!(text, "Step one.");
    }

    #[test]
    fn a_malformed_stored_skill_version_is_refused() {
        let live = version(3, "no frontmatter at all", true);
        let error = baseline_text(TargetKind::Skill, "release", None, Some(&live)).unwrap_err();
        let message = error.to_string();
        assert!(message.contains("version 3"), "{message}");
        assert!(message.contains("release"), "{message}");
    }

    #[test]
    fn an_empty_effective_baseline_is_refused() {
        let live = version(1, "   \n ", true);
        let error =
            baseline_text(TargetKind::ToolDescription, "search", None, Some(&live)).unwrap_err();
        assert!(error.to_string().contains("empty"), "{error}");
    }

    fn decision(name: &str, candidate: Option<&str>, baseline: Option<i64>) -> DecisionRecord {
        DecisionRecord {
            candidate_id: candidate.map(str::to_string),
            decision: name.to_string(),
            reason: None,
            decided_by: Some("usr_reviewer".to_string()),
            actor_role: Some("operator".to_string()),
            baseline_version: baseline,
            candidate_digest: Some("digest".to_string()),
            result_version: None,
            created_at: "2026-12-23T00:00:00Z".to_string(),
        }
    }

    #[test]
    fn a_promotion_is_guarded_by_the_baseline_the_approval_saw() {
        let decisions = [
            decision("approved", Some("cand-a"), Some(0)),
            decision("approved", Some("cand-b"), Some(1)),
        ];
        assert_eq!(approved_checkpoint(&decisions, "cand-a"), Some(0));
        assert_eq!(approved_checkpoint(&decisions, "cand-b"), Some(1));
        assert_eq!(approved_checkpoint(&decisions, "cand-c"), None);
    }

    #[test]
    fn the_latest_approval_is_the_checkpoint() {
        let decisions = [
            decision("approved", Some("cand-a"), Some(0)),
            decision("rejected", Some("cand-a"), Some(1)),
            decision("approved", Some("cand-a"), Some(2)),
        ];
        assert_eq!(approved_checkpoint(&decisions, "cand-a"), Some(2));
    }

    #[test]
    fn an_approval_without_a_recorded_baseline_has_no_checkpoint() {
        let decisions = [decision("approved", Some("cand-a"), None)];
        assert_eq!(approved_checkpoint(&decisions, "cand-a"), None);
    }

    #[test]
    fn a_rejection_is_never_a_promotion_checkpoint() {
        let decisions = [decision("rejected", Some("cand-a"), Some(3))];
        assert_eq!(approved_checkpoint(&decisions, "cand-a"), None);
    }

    #[test]
    fn only_a_running_experiment_is_repaired() {
        assert_eq!(
            status_repair("running", true),
            StatusRepair::RecordCancelled
        );
        assert_eq!(status_repair("running", false), StatusRepair::RecordFailed);
        for terminal in ["completed", "failed", "cancelled", "not-a-status"] {
            assert_eq!(
                status_repair(terminal, true),
                StatusRepair::None,
                "{terminal} must not be overwritten"
            );
            assert_eq!(
                status_repair(terminal, false),
                StatusRepair::None,
                "{terminal} must not be overwritten"
            );
        }
    }

    #[test]
    fn session_history_needs_a_dataset_file() {
        let error = session_history_examples(None, "local-user").unwrap_err();
        assert!(error.to_string().contains("--dataset"), "{error}");
    }

    #[test]
    fn another_owners_history_is_refused() {
        let history = r#"[
            {"owner_id": "local-user", "task_input": "mine", "expected_behavior": "rubric"},
            {"owner_id": "someone-else", "task_input": "theirs", "expected_behavior": "rubric"}
        ]"#;
        let error = session_history_examples(Some(history), "local-user").unwrap_err();
        let message = error.to_string();
        assert!(message.contains("someone-else"), "{message}");
        assert!(message.contains("local-user"), "{message}");
    }

    #[test]
    fn malformed_history_is_refused() {
        assert!(session_history_examples(Some("not json"), "local-user").is_err());
        let blank = r#"[{"owner_id": "local-user", "task_input": " ", "expected_behavior": "r"}]"#;
        assert!(session_history_examples(Some(blank), "local-user").is_err());
    }

    #[test]
    fn authorized_history_becomes_nonempty_history_examples() {
        let history = r#"[
            {"owner_id": "local-user", "task_input": "cut a release", "expected_behavior": "tags first"}
        ]"#;
        let examples = session_history_examples(Some(history), "local-user").unwrap();
        assert_eq!(examples.len(), 1);
        assert_eq!(examples[0].source, DatasetSource::SessionHistory);
        assert_eq!(examples[0].task_input, "cut a release");
    }
}
