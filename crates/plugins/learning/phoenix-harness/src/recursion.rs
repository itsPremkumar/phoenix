use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::task::JoinSet;

use crate::context;
use crate::error::{HarnessError, Result};
use crate::ledger::Ledger;
use crate::prompts;
use crate::proposer::{extract_notes, CallOptions, Proposer};
use crate::spec::{BenchPrompts, BenchmarkAdapter, RunView};
use crate::tree::{self, Diversity, HarnessTree};

pub const STAGE_ATTEMPTS: usize = 2;

pub const TRANSPORT_ATTEMPTS: u32 = 2;

pub const PHASE_WIDTH: usize = 4;

pub type RunIdOf = Arc<dyn Fn(&str) -> String + Send + Sync>;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Stage {
    pub label: String,
    pub dimension: String,
    pub tree: HarnessTree,
    pub kept_base: bool,
    pub fell_back: bool,
    pub error: String,
    pub usd: f64,
    pub attempts: usize,
    pub cached: bool,
    pub notes: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModeResult {
    pub mode: String,
    pub task_id: String,
    pub k: usize,
    pub probes: usize,
    pub stages: Vec<Stage>,
    pub trees: BTreeMap<String, HarnessTree>,
    pub rollouts: BTreeMap<String, RunView>,
    pub finals: Vec<String>,
    pub ledger: Option<Ledger>,
    pub similarity: Option<Diversity>,
    pub collapsed: bool,
    pub capped: bool,
    pub errors: Vec<String>,
}

impl ModeResult {
    pub fn ok(&self) -> bool {
        !self.finals.is_empty() && self.errors.is_empty()
    }

    pub fn fell_back(&self) -> Vec<String> {
        self.stages
            .iter()
            .filter(|stage| stage.fell_back)
            .map(|stage| stage.label.clone())
            .collect()
    }

    pub fn to_record(&self) -> serde_json::Value {
        serde_json::json!({
            "mode": self.mode,
            "task_id": self.task_id,
            "k": self.k,
            "probes": self.probes,
            "finals": self.finals,
            "ok": self.ok(),
            "fell_back": self.fell_back(),
            "collapsed": self.collapsed,
            "capped": self.capped,
            "kept_base": self.stages.iter().filter(|s| s.kept_base).map(|s| &s.label).collect::<Vec<_>>(),
            "stages": self.stages.iter().map(|stage| serde_json::json!({
                "label": stage.label,
                "dim": stage.dimension,
                "fell_back": stage.fell_back,
                "kept_base": stage.kept_base,
                "attempts": stage.attempts,
                "usd": stage.usd,
                "cached": stage.cached,
                "notes": stage.notes,
                "error": stage.error.chars().take(400).collect::<String>(),
            })).collect::<Vec<_>>(),
            "similarity": self.similarity,
            "ledger": self.ledger.as_ref().map(|ledger| ledger.to_record()),
            "errors": self.errors,
        })
    }
}

fn accept_tree(
    surface: &tree::SurfaceSpec,
    adapter: &dyn BenchmarkAdapter,
    new: &mut HarnessTree,
    fallback: &HarnessTree,
) -> (bool, String) {
    let triggered = tree::autotrigger(surface, new);
    if !triggered.is_empty() {
        tracing::info!(skills = %triggered.join(", "), "auto-triggered skills");
    }
    let changed = tree::diff_summary(surface, fallback, new);
    let kept = changed.is_empty();

    let mut reserved: Vec<String> = tree::RESERVED_SCRIPTS
        .iter()
        .map(|name| name.to_string())
        .collect();
    reserved.extend(adapter.spec().reserved_scripts.iter().cloned());

    if let Err(error) = tree::validate(
        surface,
        new,
        adapter.spec().allow_subagents,
        None,
        &reserved,
    ) {
        return (kept, error.to_string());
    }
    if let Err(error) = adapter.validate_tree(new) {
        return (kept, error.to_string());
    }
    if let Err(error) = context::assert_tree_has_no_grader_verdicts(new) {
        return (kept, error.to_string());
    }
    (kept, String::new())
}

struct StageRequest {
    label: String,
    dimension: String,
    job: String,
    fallback: HarnessTree,
    adapter: Arc<dyn BenchmarkAdapter>,
    proposer: Arc<dyn Proposer>,
    context_root: PathBuf,
    task_id: String,
    rollouts: Vec<RunView>,
    harness_dir: Option<PathBuf>,
    library_dir: Option<PathBuf>,
    pool: Vec<(String, PathBuf, Option<RunView>)>,
    decisions: BTreeMap<String, String>,
}

async fn run_stage(request: StageRequest) -> Stage {
    let StageRequest {
        label,
        dimension,
        job,
        fallback,
        adapter,
        proposer,
        context_root,
        task_id,
        rollouts,
        harness_dir,
        library_dir,
        pool,
        decisions,
    } = request;
    let surface = adapter.substrate().surface().clone();

    let tree = match context::build(
        context_root.join(&label),
        adapter.as_ref(),
        &task_id,
        &rollouts,
        context::ContextBuildOptions {
            harness_dir: harness_dir.as_deref(),
            library_dir: library_dir.as_deref(),
            pool: &pool,
            decisions: &decisions,
            obs_trunc: None,
        },
    ) {
        Ok(tree) => tree,
        Err(error) => {
            return Stage {
                label,
                dimension,
                tree: fallback,
                fell_back: true,
                error: format!("could not build evidence: {error}")
                    .chars()
                    .take(400)
                    .collect(),
                attempts: 0,
                ..Default::default()
            }
        }
    };
    let mission = context::mission(&tree, &job);

    let mut error = String::new();
    let mut spent = 0.0f64;
    let mut spent_calls = 0usize;
    let mut all_cached = true;

    for attempt in 1..=STAGE_ATTEMPTS {
        let retry = if error.is_empty() {
            String::new()
        } else {
            format!(
                "\n\n# YOUR PREVIOUS ATTEMPT WAS REJECTED\n\n{error}\n\nFix it in `context/harness/` \
                 and reply again."
            )
        };
        let reply = match proposer
            .call(
                &format!("{mission}{retry}"),
                Some(&tree.root),
                &format!("{label}.a{attempt}"),
                CallOptions {
                    harvest: Some("context/harness".to_string()),
                    max_attempts: Some(TRANSPORT_ATTEMPTS),
                    ..Default::default()
                },
            )
            .await
        {
            Ok(reply) => reply,
            Err(error) => {
                return Stage {
                    label,
                    dimension,
                    tree: fallback,
                    fell_back: true,
                    error: error.to_string().chars().take(400).collect(),
                    usd: spent,
                    attempts: spent_calls + TRANSPORT_ATTEMPTS as usize,
                    cached: false,
                    ..Default::default()
                };
            }
        };
        spent += reply.cost_usd;
        spent_calls += if reply.cached {
            0
        } else {
            reply.attempts.max(1)
        };
        all_cached = all_cached && reply.cached;

        let Some(workspace) = reply.workspace.clone() else {
            error = "the harness directory did not come back from the session; edit the files in \
                     `context/harness/` in place"
                .to_string();
            continue;
        };
        let mut rejected: Vec<String> = Vec::new();
        let mut new = tree::read_tree(&surface, &workspace, Some(&mut rejected));
        if new.is_empty() {
            error = "`context/harness/` came back empty -- edit the files, do not delete them all"
                .to_string();
            continue;
        }
        if !rejected.is_empty() {
            let mut shown: Vec<&String> = rejected.iter().collect();
            shown.sort();
            error = format!(
                "these files are off the editable surface and were not applied: {}. Component \
                 names must be lowercase letters, digits, `_` or `-` (e.g. `{}/doc_review/SKILL.md`, \
                 `scripts/check_totals.py`).",
                shown
                    .iter()
                    .take(6)
                    .map(|name| name.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                surface.skill_dir
            );
            continue;
        }

        let (kept, rejection) = accept_tree(&surface, adapter.as_ref(), &mut new, &fallback);
        if !rejection.is_empty() {
            error = rejection;
            let _ = tree::write_tree(&surface, &new, tree.root.join("harness"), false);
            continue;
        }
        let notes = extract_notes(&reply.text).unwrap_or_else(|| reply.text.trim().to_string());
        return Stage {
            label,
            dimension,
            tree: new,
            kept_base: kept,
            usd: spent,
            attempts: spent_calls,
            cached: all_cached,
            notes,
            ..Default::default()
        };
    }

    Stage {
        label,
        dimension,
        tree: fallback,
        fell_back: true,
        error: error.chars().take(400).collect(),
        usd: spent,
        attempts: spent_calls,
        cached: all_cached,
        ..Default::default()
    }
}

async fn roll(
    adapter: Arc<dyn BenchmarkAdapter>,
    task_id: String,
    label: String,
    tree: Option<HarnessTree>,
    run_id_of: RunIdOf,
    work_dir: PathBuf,
) -> RunView {
    let surface = adapter.substrate().surface().clone();
    let harness_dir = match &tree {
        Some(tree) => tree::write_tree(
            &surface,
            tree,
            work_dir.join("harnesses").join(&label),
            true,
        )
        .ok(),
        None => None,
    };
    let run_id = run_id_of(&label);
    match adapter
        .execute(&task_id, harness_dir.as_deref(), &run_id, None)
        .await
    {
        Ok(execution) => {
            let exists = execution.run_dir.exists();
            RunView {
                label,
                run_id,
                ok: exists,
                delivered: exists && adapter.delivered(&execution.run_dir),
                cost_usd: execution.cost_usd,
                cost_unknown: execution.cost_unknown,
                wall_s: execution.wall_s,
                error: if exists {
                    String::new()
                } else {
                    "the adapter returned a missing run directory".to_string()
                },
                run_dir: execution.run_dir,
            }
        }
        Err(error) => RunView::dead(label, run_id, work_dir.join("missing"), error.to_string()),
    }
}

async fn roll_many(
    adapter: Arc<dyn BenchmarkAdapter>,
    task_id: String,
    items: Vec<(String, HarnessTree)>,
    run_id_of: RunIdOf,
    work_dir: PathBuf,
    width: usize,
    probes: usize,
    ledger: &mut Ledger,
) -> BTreeMap<String, RunView> {
    let mut out = BTreeMap::new();
    if items.is_empty() {
        return out;
    }
    let probes = probes.max(1);
    let mut flat: Vec<(String, String, HarnessTree)> = Vec::new();
    for (label, tree) in &items {
        for probe in 1..=probes {
            let sub_label = if probe == 1 {
                label.clone()
            } else {
                format!("{label}#{probe}")
            };
            flat.push((label.clone(), sub_label, tree.clone()));
        }
    }
    let mut rolled: Vec<RunView> = Vec::new();
    for chunk in flat.chunks(width.max(1)) {
        let mut set = JoinSet::new();
        for (_primary, sub_label, tree) in chunk {
            let adapter = adapter.clone();
            let task_id = task_id.clone();
            let run_id_of = run_id_of.clone();
            let work_dir = work_dir.clone();
            let sub_label = sub_label.clone();
            let tree = tree.clone();
            set.spawn(async move {
                roll(adapter, task_id, sub_label, Some(tree), run_id_of, work_dir).await
            });
        }
        while let Some(joined) = set.join_next().await {
            if let Ok(view) = joined {
                rolled.push(view);
            }
        }
    }
    for (primary, _tree) in &items {
        let mut replicates: Vec<RunView> = rolled
            .iter()
            .filter(|view| view.label == *primary || view.label.starts_with(&format!("{primary}#")))
            .cloned()
            .collect();
        replicates.sort_by(|left, right| left.label.cmp(&right.label));
        if replicates.is_empty() {
            continue;
        }
        for replicate in &replicates {
            ledger.rollout(replicate.label.clone(), replicate.cost_usd, false);
        }
        let delivered = replicates.iter().find(|view| view.delivered);
        let merged = match delivered {
            Some(view) => RunView {
                label: primary.clone(),
                run_id: view.run_id.clone(),
                run_dir: view.run_dir.clone(),
                ok: true,
                delivered: true,
                cost_usd: replicates.iter().map(|view| view.cost_usd).sum(),
                cost_unknown: replicates.iter().any(|view| view.cost_unknown),
                wall_s: replicates.iter().map(|view| view.wall_s).sum(),
                error: String::new(),
            },
            None => {
                let last = replicates.last().cloned().unwrap();
                RunView {
                    label: primary.clone(),
                    run_id: last.run_id,
                    run_dir: last.run_dir,
                    ok: replicates.iter().any(|view| view.ok),
                    delivered: false,
                    cost_usd: replicates.iter().map(|view| view.cost_usd).sum(),
                    cost_unknown: replicates.iter().any(|view| view.cost_unknown),
                    wall_s: replicates.iter().map(|view| view.wall_s).sum(),
                    error: replicates
                        .iter()
                        .filter(|view| !view.error.is_empty())
                        .map(|view| view.error.clone())
                        .next_back()
                        .unwrap_or_else(|| "the rollout produced nothing".to_string()),
                }
            }
        };
        out.insert(primary.clone(), merged);
    }
    out
}

fn over_budget(ledger: &Ledger, max_usd: Option<f64>) -> bool {
    max_usd.map(|cap| ledger.usd() >= cap).unwrap_or(false)
}

/// Shared inputs for one recursion mode run.
pub struct RunSettings<'a> {
    pub task_id: &'a str,
    pub k: usize,
    pub base: &'a [RunView],
    pub adapter: Arc<dyn BenchmarkAdapter>,
    pub proposer: Arc<dyn Proposer>,
    pub work_dir: &'a Path,
    pub run_id_of: RunIdOf,
    pub base_tree: &'a HarnessTree,
    pub library_dir: Option<&'a Path>,
    pub probes: usize,
    pub max_usd: Option<f64>,
}

pub async fn run_parallel(
    settings: RunSettings<'_>,
    propose_workers: usize,
    rollout_workers: usize,
) -> Result<ModeResult> {
    let RunSettings {
        task_id,
        k,
        base,
        adapter,
        proposer,
        work_dir,
        run_id_of,
        base_tree,
        library_dir,
        probes,
        max_usd,
    } = settings;
    let surface = adapter.substrate().surface().clone();
    let mut ledger = Ledger::new("agg", task_id, k).with_probes(probes);
    for view in base {
        ledger.rollout(view.label.clone(), view.cost_usd, false);
    }
    let mut result = ModeResult {
        mode: "agg".to_string(),
        task_id: task_id.to_string(),
        k,
        probes: ledger.probes,
        ..Default::default()
    };
    for view in base {
        result.rollouts.insert(view.label.clone(), view.clone());
    }
    let context_root = work_dir.join("context");
    let prompts_for_task = crate::spec::resolve_prompts(adapter.as_ref(), task_id);
    let base_dir = tree::write_tree(
        &surface,
        base_tree,
        work_dir.join("harnesses").join("base"),
        true,
    )?;

    let specs: Vec<(String, String, usize)> = (1..=k)
        .flat_map(|index| {
            vec![
                (format!("inv{index}"), "INV".to_string(), index),
                (format!("dom{index}"), "DOM".to_string(), index),
            ]
        })
        .collect();

    let stages = run_stages(
        StageBatch {
            specs: &specs,
            adapter: &adapter,
            proposer: &proposer,
            context_root: &context_root,
            task_id,
            base,
            fallback: base_tree,
            base_dir: Some(base_dir.clone()),
            library_dir,
            pool: Vec::new(),
            decisions: BTreeMap::new(),
            width: propose_workers,
        },
        |dimension, index| prompts::propose(&prompts_for_task, dimension, &surface, k, index, None),
    )
    .await;
    record_sessions(&mut ledger, &stages);
    for stage in &stages {
        result.stages.push(stage.clone());
        result.trees.insert(stage.label.clone(), stage.tree.clone());
    }

    let candidate_items: Vec<(String, HarnessTree)> = stages
        .iter()
        .map(|stage| (stage.label.clone(), stage.tree.clone()))
        .collect();
    let mut rolled: BTreeMap<String, RunView> = BTreeMap::new();
    if over_budget(&ledger, max_usd) {
        result.capped = true;
        result
            .errors
            .push("spend cap reached before the candidate probes".to_string());
    } else {
        rolled = roll_many(
            adapter.clone(),
            task_id.to_string(),
            candidate_items,
            run_id_of.clone(),
            work_dir.to_path_buf(),
            rollout_workers,
            probes,
            &mut ledger,
        )
        .await;
        result.rollouts.extend(rolled.clone());
    }

    let pool: Vec<(String, PathBuf, Option<RunView>)> = stages
        .iter()
        .map(|stage| {
            (
                stage.label.clone(),
                work_dir.join("harnesses").join(&stage.label),
                rolled.get(&stage.label).cloned(),
            )
        })
        .collect();
    let decisions: BTreeMap<String, String> = stages
        .iter()
        .map(|stage| {
            (
                stage.label.clone(),
                if stage.notes.is_empty() {
                    stage.error.clone()
                } else {
                    stage.notes.clone()
                },
            )
        })
        .collect();

    let agg_specs: Vec<(String, String, usize)> = (1..=k)
        .map(|index| (format!("agg{index}"), "AGG".to_string(), index))
        .collect();
    let finals = run_stages(
        StageBatch {
            specs: &agg_specs,
            adapter: &adapter,
            proposer: &proposer,
            context_root: &context_root,
            task_id,
            base,
            fallback: base_tree,
            base_dir: Some(base_dir.clone()),
            library_dir,
            pool,
            decisions,
            width: propose_workers,
        },
        |_, index| prompts::aggregate(&prompts_for_task, &surface, k, index),
    )
    .await;
    record_sessions(&mut ledger, &finals);
    for stage in &finals {
        result.stages.push(stage.clone());
        result.trees.insert(stage.label.clone(), stage.tree.clone());
        result.finals.push(stage.label.clone());
    }

    let final_items: Vec<(String, HarnessTree)> = finals
        .iter()
        .map(|stage| (stage.label.clone(), stage.tree.clone()))
        .collect();
    if over_budget(&ledger, max_usd) {
        result.capped = true;
        result
            .errors
            .push("spend cap reached before the final probes".to_string());
    } else {
        let rolled_finals = roll_many(
            adapter.clone(),
            task_id.to_string(),
            final_items,
            run_id_of.clone(),
            work_dir.to_path_buf(),
            rollout_workers,
            probes,
            &mut ledger,
        )
        .await;
        result.rollouts.extend(rolled_finals);
    }

    let final_trees: BTreeMap<String, HarnessTree> = finals
        .iter()
        .map(|stage| (stage.label.clone(), stage.tree.clone()))
        .collect();
    let similarity = tree::diversity(&final_trees);
    result.collapsed = finals.len() > 1 && similarity.mean_line_jaccard > 0.98;
    if result.collapsed {
        tracing::warn!(
            task = task_id,
            jaccard = similarity.mean_line_jaccard,
            "the parallel population collapsed to near-identical finals"
        );
    }
    result.similarity = Some(similarity);
    result.ledger = Some(ledger.clone());
    ledger.assert_identity()?;
    Ok(result)
}

pub async fn run_sequential(
    settings: RunSettings<'_>,
    propose_workers: usize,
    rollout_workers: usize,
) -> Result<ModeResult> {
    let RunSettings {
        task_id,
        k,
        base,
        adapter,
        proposer,
        work_dir,
        run_id_of,
        base_tree,
        library_dir,
        probes,
        max_usd,
    } = settings;
    let surface = adapter.substrate().surface().clone();
    let mut ledger = Ledger::new("seq", task_id, k).with_probes(probes);
    for view in base {
        ledger.rollout(view.label.clone(), view.cost_usd, false);
    }
    let mut result = ModeResult {
        mode: "seq".to_string(),
        task_id: task_id.to_string(),
        k,
        probes: ledger.probes,
        ..Default::default()
    };
    for view in base {
        result.rollouts.insert(view.label.clone(), view.clone());
    }
    let context_root = work_dir.join("context");
    let prompts_for_task = crate::spec::resolve_prompts(adapter.as_ref(), task_id);

    let mut current_harness = base_tree.clone();
    let mut history: Vec<(String, PathBuf, Option<RunView>)> = Vec::new();

    for round in 1..=k {
        let current_label = if round > 1 {
            format!("c{}", round - 1)
        } else {
            "base".to_string()
        };
        let current_dir = tree::write_tree(
            &surface,
            &current_harness,
            work_dir.join("harnesses").join(&current_label),
            true,
        )?;

        let specs = vec![
            (format!("inv{round}"), "INV".to_string(), round),
            (format!("dom{round}"), "DOM".to_string(), round),
        ];
        let stages = run_stages(
            StageBatch {
                specs: &specs,
                adapter: &adapter,
                proposer: &proposer,
                context_root: &context_root,
                task_id,
                base,
                fallback: &current_harness,
                base_dir: Some(current_dir.clone()),
                library_dir,
                pool: history.clone(),
                decisions: BTreeMap::new(),
                width: propose_workers,
            },
            |dimension, index| {
                prompts::propose(
                    &prompts_for_task,
                    dimension,
                    &surface,
                    k,
                    index,
                    Some(round),
                )
            },
        )
        .await;
        record_sessions(&mut ledger, &stages);
        for stage in &stages {
            result.stages.push(stage.clone());
            result.trees.insert(stage.label.clone(), stage.tree.clone());
        }

        let candidate_items: Vec<(String, HarnessTree)> = stages
            .iter()
            .map(|stage| (stage.label.clone(), stage.tree.clone()))
            .collect();
        let mut rolled: BTreeMap<String, RunView> = BTreeMap::new();
        if over_budget(&ledger, max_usd) {
            result.capped = true;
            result
                .errors
                .push(format!("spend cap reached before round {round} probes"));
        } else {
            rolled = roll_many(
                adapter.clone(),
                task_id.to_string(),
                candidate_items,
                run_id_of.clone(),
                work_dir.to_path_buf(),
                rollout_workers,
                probes,
                &mut ledger,
            )
            .await;
            result.rollouts.extend(rolled.clone());
        }

        let mut round_pool = history.clone();
        for stage in &stages {
            round_pool.push((
                stage.label.clone(),
                work_dir.join("harnesses").join(&stage.label),
                rolled.get(&stage.label).cloned(),
            ));
        }

        let decisions: BTreeMap<String, String> = result
            .stages
            .iter()
            .map(|stage| {
                (
                    stage.label.clone(),
                    if stage.notes.is_empty() {
                        stage.error.clone()
                    } else {
                        stage.notes.clone()
                    },
                )
            })
            .collect();

        let compose_job = if k == 1 {
            prompts::aggregate(&prompts_for_task, &surface, 1, 1)
        } else {
            prompts::compose_round(&prompts_for_task, &surface, round, k)
        };
        let checkpoint_label = format!("c{round}");
        let composed = run_stage(StageRequest {
            label: checkpoint_label.clone(),
            dimension: "COMPOSE".to_string(),
            job: compose_job,
            fallback: current_harness.clone(),
            adapter: adapter.clone(),
            proposer: proposer.clone(),
            context_root: context_root.clone(),
            task_id: task_id.to_string(),
            rollouts: base.to_vec(),
            harness_dir: Some(current_dir.clone()),
            library_dir: library_dir.map(Path::to_path_buf),
            pool: round_pool.clone(),
            decisions,
        })
        .await;
        record_sessions(&mut ledger, std::slice::from_ref(&composed));
        result.stages.push(composed.clone());
        result
            .trees
            .insert(checkpoint_label.clone(), composed.tree.clone());

        let checkpoint_view = if over_budget(&ledger, max_usd) {
            result.capped = true;
            result
                .errors
                .push(format!("spend cap reached before checkpoint {round} probe"));
            RunView::dead(
                checkpoint_label.clone(),
                run_id_of(&checkpoint_label),
                work_dir.join("missing"),
                "spend cap reached before the checkpoint probe".to_string(),
            )
        } else {
            let rolled_checkpoint = roll_many(
                adapter.clone(),
                task_id.to_string(),
                vec![(checkpoint_label.clone(), composed.tree.clone())],
                run_id_of.clone(),
                work_dir.to_path_buf(),
                rollout_workers,
                probes,
                &mut ledger,
            )
            .await;
            rolled_checkpoint
                .get(&checkpoint_label)
                .cloned()
                .unwrap_or_else(|| {
                    RunView::dead(
                        checkpoint_label.clone(),
                        run_id_of(&checkpoint_label),
                        work_dir.join("missing"),
                        "the checkpoint probe produced no view".to_string(),
                    )
                })
        };
        result
            .rollouts
            .insert(checkpoint_view.label.clone(), checkpoint_view.clone());

        history = round_pool;
        history.push((
            checkpoint_label.clone(),
            work_dir.join("harnesses").join(&checkpoint_label),
            Some(checkpoint_view.clone()),
        ));
        current_harness = composed.tree;
    }

    result.finals = (1..=k).map(|index| format!("c{index}")).collect();
    result.ledger = Some(ledger.clone());
    ledger.assert_identity()?;
    Ok(result)
}

struct StageBatch<'a> {
    specs: &'a [(String, String, usize)],
    adapter: &'a Arc<dyn BenchmarkAdapter>,
    proposer: &'a Arc<dyn Proposer>,
    context_root: &'a Path,
    task_id: &'a str,
    base: &'a [RunView],
    fallback: &'a HarnessTree,
    base_dir: Option<PathBuf>,
    library_dir: Option<&'a Path>,
    pool: Vec<(String, PathBuf, Option<RunView>)>,
    decisions: BTreeMap<String, String>,
    width: usize,
}

async fn run_stages<F>(batch: StageBatch<'_>, job: F) -> Vec<Stage>
where
    F: Fn(&str, usize) -> String,
{
    let StageBatch {
        specs,
        adapter,
        proposer,
        context_root,
        task_id,
        base,
        fallback,
        base_dir,
        library_dir,
        pool,
        decisions,
        width,
    } = batch;
    let width = width.max(1);
    let mut out: Vec<Stage> = Vec::new();
    for chunk in specs.chunks(width) {
        let mut set = JoinSet::new();
        for (label, dimension, index) in chunk {
            let adapter = adapter.clone();
            let proposer = proposer.clone();
            let context_root = context_root.to_path_buf();
            let task_id = task_id.to_string();
            let base = base.to_vec();
            let fallback = fallback.clone();
            let base_dir = base_dir.clone();
            let library_dir = library_dir.map(Path::to_path_buf);
            let pool = pool.clone();
            let decisions = decisions.clone();
            let label = label.clone();
            let dimension = dimension.clone();
            let job = job(dimension.as_str(), *index);
            set.spawn(async move {
                run_stage(StageRequest {
                    label,
                    dimension,
                    job,
                    fallback,
                    adapter,
                    proposer,
                    context_root,
                    task_id,
                    rollouts: base,
                    harness_dir: base_dir,
                    library_dir,
                    pool,
                    decisions,
                })
                .await
            });
        }
        while let Some(joined) = set.join_next().await {
            if let Ok(stage) = joined {
                out.push(stage);
            }
        }
    }
    let order: BTreeMap<String, usize> = specs
        .iter()
        .enumerate()
        .map(|(index, (label, _, _))| (label.clone(), index))
        .collect();
    out.sort_by_key(|stage| order.get(&stage.label).copied().unwrap_or(usize::MAX));
    out
}

fn record_sessions(ledger: &mut Ledger, stages: &[Stage]) {
    for stage in stages {
        ledger.session(
            stage.label.clone(),
            stage.usd,
            stage.cached,
            stage.attempts.max(1),
        );
    }
}

pub async fn run_mode(mode: &str, settings: RunSettings<'_>) -> Result<ModeResult> {
    match mode {
        "agg" => run_parallel(settings, PHASE_WIDTH, PHASE_WIDTH).await,
        "seq" => run_sequential(settings, 2, PHASE_WIDTH).await,
        other => Err(HarnessError::Config(format!(
            "unknown mode {other:?}; the method has exactly two: 'agg' (parallel) and 'seq' \
             (sequential)"
        ))),
    }
}

pub fn prompts_for(adapter: &dyn BenchmarkAdapter, task_id: &str) -> BenchPrompts {
    crate::spec::resolve_prompts(adapter, task_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface::phoenix_surface;

    #[test]
    fn a_stage_records_its_own_failure() {
        let stage = Stage {
            label: "inv1".to_string(),
            dimension: "INV".to_string(),
            tree: HarnessTree::new(),
            fell_back: true,
            error: "boom".to_string(),
            ..Default::default()
        };
        let record = stage;
        assert!(record.fell_back);
        assert_eq!(record.error, "boom");
    }

    #[test]
    fn the_similarity_of_identical_finals_is_one() {
        let surface = phoenix_surface();
        let tree = HarnessTree::from([("systemprompt.md".to_string(), "same".to_string())]);
        let finals = BTreeMap::from([
            ("agg1".to_string(), tree.clone()),
            ("agg2".to_string(), tree),
        ]);
        let diversity = tree::diversity(&finals);
        assert_eq!(diversity.n, 2);
        assert_eq!(diversity.n_distinct, 1);
        assert_eq!(diversity.mean_line_jaccard, 1.0);
        let _ = surface;
    }
}
