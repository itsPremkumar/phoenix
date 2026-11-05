//! Choose one anonymised final output, then reflect on its refinement evidence.
//!
//! The selection is blind: the candidates are shuffled, renamed and presented as artefacts.
//! The chooser sees what each run *produced*, never how it was produced.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::context;
use crate::error::Result;
use crate::library::Experience;
use crate::prompts;
use crate::proposer::{CallOptions, Proposer};
use crate::spec::{BenchmarkAdapter, RunView};
use crate::tree::HarnessTree;

/// What one selection decided.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Selection {
    /// The task.
    pub task_id: String,
    /// The recursion mode.
    pub mode: String,
    /// The width or the depth.
    pub k: usize,
    /// The anonymous id of the chosen candidate.
    pub chosen_id: String,
    /// The label of the chosen candidate.
    pub chosen_label: String,
    /// The run id of the chosen candidate.
    pub chosen_run_id: String,
    /// Whether the chosen candidate was a base rollout.
    pub chosen_is_base: bool,
    /// The chooser's reasoning.
    pub why: String,
    /// The anonymous id -> label map.
    pub id_map: BTreeMap<String, String>,
    /// The candidates that were dropped, and why.
    pub dropped: Vec<String>,
    /// The candidates a deterministic screen removed before the chooser ran, with the gate
    /// that removed them. A free regex is worth more than a paid session.
    pub screened: Vec<String>,
    /// How many candidates were in the pool.
    pub n_candidates: usize,
    /// Whether the selection committed.
    pub ok: bool,
    /// Whether the neutral stand-in was used.
    pub fallback: bool,
    /// Why it failed, when it did.
    pub error: String,
    /// What the selection and the reflection cost.
    pub usd: f64,
    /// The lesson the reflection produced.
    pub experience: Experience,
    /// Whether the pool held a single candidate.
    pub trivial: bool,
    /// `deliverable` or `trajectory`.
    pub evidence: String,
}

impl Selection {
    /// The selection as a record.
    pub fn to_record(&self) -> serde_json::Value {
        serde_json::json!({
            "task_id": self.task_id,
            "mode": self.mode,
            "k": self.k,
            "chosen_id": self.chosen_id,
            "chosen_label": self.chosen_label,
            "chosen_run_id": self.chosen_run_id,
            "chosen_is_base": self.chosen_is_base,
            "why": self.why,
            "id_map": self.id_map,
            "dropped": self.dropped,
            "screened": self.screened,
            "n_candidates": self.n_candidates,
            "ok": self.ok,
            "fallback": self.fallback,
            "error": self.error,
            "usd": self.usd,
            "experience": self.experience,
            "trivial": self.trivial,
            "evidence": self.evidence,
        })
    }
}

/// The deterministic screens a candidate must clear before the chooser sees it.
///
/// These are free, and every candidate that fails one would have wasted a paid session.
/// The screens judge the *deliverable*, never the harness that produced it.
pub fn screen_deliverable(label: &str, body: &str) -> Option<String> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return Some("empty".to_string());
    }
    if trimmed.chars().count() < 200 {
        return Some(format!(
            "deliverable is only {} characters, under the 200-character floor",
            trimmed.chars().count()
        ));
    }
    let markers = [
        "TODO",
        "FIXME",
        "<placeholder>",
        "[placeholder]",
        "lorem ipsum",
    ];
    let lowered = trimmed.to_ascii_lowercase();
    let lines: Vec<&str> = lowered
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    if !lines.is_empty() {
        let flagged = lines
            .iter()
            .filter(|line| {
                markers
                    .iter()
                    .any(|marker| line.contains(&marker.to_ascii_lowercase()))
            })
            .count();
        if flagged * 5 > lines.len() * 2 {
            return Some(format!(
                "{flagged} of {} lines are placeholders",
                lines.len()
            ));
        }
    }
    let _ = label;
    None
}

/// A deterministic PRNG, so a seeded shuffle is stable across runs and machines.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, bound: usize) -> usize {
        if bound == 0 {
            return 0;
        }
        (self.next_u64() % bound as u64) as usize
    }

    fn shuffle<T>(&mut self, items: &mut [T]) {
        for index in (1..items.len()).rev() {
            let other = self.below(index + 1);
            items.swap(index, other);
        }
    }
}

/// The anonymous id for an index: `A..Z`, `AA..AZ`, `BA...`.
///
/// The alphabet is deliberately narrow: the chooser always accepts these ids.
pub fn anon_id(index: usize) -> String {
    let mut out = String::new();
    let mut n = index + 1;
    while n > 0 {
        let rem = (n - 1) % 26;
        out.insert(0, (b'A' + rem as u8) as char);
        n = (n - 1) / 26;
    }
    out
}

/// The anonymous id -> label map, by canonical sort then a seeded shuffle.
pub fn assign_ids(
    labels: &[String],
    task_id: &str,
    k: usize,
    mode: &str,
) -> BTreeMap<String, String> {
    let mut hasher = Sha256::new();
    hasher.update(format!("{task_id}|{k}|{mode}").as_bytes());
    let seed = u64::from_le_bytes(hasher.finalize()[..8].try_into().unwrap_or([0u8; 8]));
    let mut ordered: Vec<String> = labels.to_vec();
    ordered.sort();
    Rng::new(seed).shuffle(&mut ordered);
    ordered
        .into_iter()
        .enumerate()
        .map(|(index, label)| (anon_id(index), label))
        .collect()
}

/// Whether a label is a base rollout.
pub fn is_base(label: &str) -> bool {
    label.starts_with("base")
}

/// The one home for selection-pool construction: exactly the `k` finals of the mode.
///
/// The labels are derived from `k` -- `agg1..aggk` for the parallel mode, `c1..ck` for the
/// sequential one -- so the reference executions are not in the pool.
pub fn selection_pool(
    mode: &str,
    k: usize,
    rollouts: &BTreeMap<String, RunView>,
) -> BTreeMap<String, RunView> {
    let labels: Vec<String> = if mode == "agg" {
        (1..=k).map(|index| format!("agg{index}")).collect()
    } else {
        (1..=k).map(|index| format!("c{index}")).collect()
    };
    labels
        .into_iter()
        .filter_map(|label| rollouts.get(&label).cloned().map(|view| (label, view)))
        .collect()
}

/// Drop the candidates that produced nothing or fail the deterministic screens, recording
/// each drop and its cause.
///
/// The length screen is soft: if every candidate fails it, the length-screened ones are
/// restored, because a screen must never leave the chooser with an empty pool -- it would
/// turn a weak field into no answer at all. The placeholder screen is hard.
fn render_pool(
    candidates: &BTreeMap<String, RunView>,
    adapter: &dyn BenchmarkAdapter,
    selection: &mut Selection,
) -> (BTreeMap<String, RunView>, BTreeMap<String, String>) {
    let mut pool = BTreeMap::new();
    let mut artifacts = BTreeMap::new();
    let mut soft: Vec<(String, RunView, String)> = Vec::new();
    for (label, view) in candidates {
        if !(view.ok && view.delivered) {
            selection.dropped.push(label.clone());
            continue;
        }
        let rendered = adapter.deliverable_text(&view.run_dir);
        if rendered.trim().is_empty() {
            selection.dropped.push(label.clone());
            continue;
        }
        // The screen runs after the emptiness drop so the record stays readable: a dropped
        // candidate was never delivered, a screened one was delivered and rejected on sight.
        let Some(gate) = screen_deliverable(label, &rendered) else {
            pool.insert(label.clone(), view.clone());
            artifacts.insert(label.clone(), rendered);
            continue;
        };
        if gate.starts_with("deliverable is only") {
            soft.push((label.clone(), view.clone(), gate));
        } else {
            selection.screened.push(format!("{label} ({gate})"));
        }
    }
    if pool.is_empty() && !soft.is_empty() {
        for (label, view, gate) in soft {
            selection.screened.push(format!(
                "{label} ({gate}) -- restored: the whole field screened short"
            ));
            pool.insert(label.clone(), view.clone());
        }
    } else {
        for (label, _view, gate) in soft {
            selection.screened.push(format!("{label} ({gate})"));
        }
    }
    if pool.is_empty() && !candidates.is_empty() && adapter.spec().state_deliverable {
        for (label, view) in candidates {
            if !view.ok {
                continue;
            }
            let body = adapter.trajectory(&view.run_dir, adapter.spec().obs_trunc);
            if body.trim().is_empty() || body.starts_with("(no trajectory") {
                continue;
            }
            pool.insert(label.clone(), view.clone());
            artifacts.insert(
                label.clone(),
                format!(
                    "(this task produced no file deliverable; the candidate is shown as its own \
                     session transcript)\n\n{body}"
                ),
            );
        }
        if !pool.is_empty() {
            selection.evidence = "trajectory".to_string();
            selection.dropped.retain(|label| !pool.contains_key(label));
        }
    }
    (pool, artifacts)
}

/// The wording of the rendered-evidence note, when a benchmark supplies assets.
const DEFAULT_ASSETS_NOTE: &str = "     Rendered evidence for this candidate is in `{anon}/`: \
                                   {names}. OPEN THESE -- they show what the artifact actually \
                                   does when run, which its source alone does not tell you.\n";

/// The wording of the rendered-evidence line, when a benchmark supplies assets.
const DEFAULT_ASSETS_LINE: &str = "    context/candidates/<id>/     RENDERED EVIDENCE for that \
                                   candidate ({shown}) -- what the\n                                artifact \
                                   actually DOES when run. Source alone does not show this.\n";

/// Write one anonymised, untrimmed file per candidate.
///
/// The assets -- the rendered evidence a benchmark supplies alongside the artefact -- are
/// copied into the candidate's own directory, so the chooser can open what the artefact
/// actually *does* rather than only what it says.
fn write_candidates(
    selection: &Selection,
    artifacts: &BTreeMap<String, String>,
    pool: &BTreeMap<String, RunView>,
    candidate_dir: &Path,
    adapter: &dyn BenchmarkAdapter,
) -> Result<std::collections::BTreeSet<String>> {
    std::fs::create_dir_all(candidate_dir)?;
    let mut asset_names: std::collections::BTreeSet<String> = Default::default();
    for (anon, label) in &selection.id_map {
        let Some(text) = artifacts.get(label) else {
            continue;
        };
        let mut note = String::new();
        if let Some(view) = pool.get(label) {
            let assets: Vec<PathBuf> = adapter
                .deliverable_assets(&view.run_dir)
                .into_iter()
                .filter(|path| path.is_file())
                .collect();
            if !assets.is_empty() {
                let dir = candidate_dir.join(anon);
                std::fs::create_dir_all(&dir)?;
                let mut names: Vec<String> = Vec::new();
                for asset in &assets {
                    let name = asset
                        .file_name()
                        .map(|value| value.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "asset".to_string());
                    let _ = std::fs::copy(asset, dir.join(&name));
                    names.push(name.clone());
                    asset_names.insert(name);
                }
                note = DEFAULT_ASSETS_NOTE
                    .replace("{anon}", anon)
                    .replace("{names}", &names.join(", "));
            }
        }
        let header = format!(
            "<!-- candidate {anon}: {} chars, {} lines. COMPLETE -- nothing trimmed. Navigate with \
             grep/offsets; evaluating a candidate means opening the part that determines whether it \
             works.\n{note}-->\n",
            text.chars().count(),
            text.lines().count()
        );
        std::fs::write(
            candidate_dir.join(format!("{anon}.md")),
            format!("{header}{text}"),
        )?;
    }
    Ok(asset_names)
}

/// Parse the `choice` block out of a reply.
pub fn parse_choice(text: &str) -> Option<String> {
    let start = text.find("```choice")?;
    let rest = &text[start + "```choice".len()..];
    let end = rest.find("```")?;
    let body = rest[..end].trim();
    if body.is_empty()
        || !body
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return None;
    }
    Some(body.to_string())
}

/// Parse the `why` block out of a reply.
pub fn parse_why(text: &str) -> String {
    extract_block(text, "why").unwrap_or_default()
}

/// Parse the `edits` block out of a reply.
pub fn parse_edits(text: &str) -> Option<String> {
    extract_block(text, "edits")
}

/// Parse the `experience` block out of a reply into an [`Experience`].
pub fn parse_experience(text: &str) -> Option<Experience> {
    let body = extract_block(text, "experience")?;
    let mut experience = Experience::default();
    for line in body.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim().to_string();
        match key.trim().to_ascii_lowercase().as_str() {
            "cue" => experience.cue = value,
            "lesson" => experience.lesson = value,
            "evidence" => experience.evidence = value,
            "confidence" => experience.confidence = value,
            _ => {}
        }
    }
    if !experience.is_complete() {
        return None;
    }
    experience.edits = parse_edits(text).unwrap_or_default();
    Some(experience)
}

fn extract_block(text: &str, name: &str) -> Option<String> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let start = text.find(&open)? + open.len();
    let end = text[start..].find(&close)? + start;
    Some(text[start..end].trim().to_string())
}

/// The neutral stand-in after a selector failure: a delivered base, else the first final.
fn fallback(
    selection: &mut Selection,
    pool: &BTreeMap<String, RunView>,
    pool_kind: &str,
    error: &str,
) -> bool {
    let bases: Vec<&String> = pool.keys().filter(|label| is_base(label)).collect();
    if !bases.is_empty() {
        selection.chosen_label = bases[0].clone();
    } else if pool_kind == "finals" {
        selection.chosen_label = pool.keys().next().cloned().unwrap_or_default();
    } else {
        selection.error = format!(
            "{}; no delivered base artifact was available for a neutral fallback",
            error.chars().take(350).collect::<String>()
        );
        return false;
    }
    selection.chosen_id = selection
        .id_map
        .iter()
        .find(|(_, label)| **label == selection.chosen_label)
        .map(|(anon, _)| anon.clone())
        .unwrap_or_default();
    selection.fallback = true;
    selection.error = error.chars().take(400).collect();
    true
}

/// Write the selection record.
fn persist(selection: &Selection, root: &Path, run_dir: &str) {
    let mut record = selection.to_record();
    if let Some(map) = record.as_object_mut() {
        map.insert(
            "chosen_run_dir".to_string(),
            serde_json::Value::String(run_dir.to_string()),
        );
    }
    if let Err(error) = std::fs::write(
        root.join("selection.json"),
        serde_json::to_string_pretty(&record).unwrap_or_default(),
    ) {
        tracing::warn!(%error, "could not persist the selection record");
    }
}

/// Pick one output.
///
/// A selector failure falls back to a delivered base and never raises; an adapter bug does
/// raise, because it is a bug and not a selection outcome.
#[allow(clippy::too_many_arguments)]
pub async fn run_selection(
    task_id: &str,
    k: usize,
    mode: &str,
    candidates: &BTreeMap<String, RunView>,
    adapter: Arc<dyn BenchmarkAdapter>,
    proposer: Arc<dyn Proposer>,
    work_dir: &Path,
    pool_kind: &str,
) -> Result<Selection> {
    let mut selection = Selection {
        task_id: task_id.to_string(),
        mode: mode.to_string(),
        k,
        evidence: "deliverable".to_string(),
        ..Default::default()
    };
    let prompts_for_task = crate::spec::resolve_prompts(adapter.as_ref(), task_id);

    let (pool, artifacts) = render_pool(candidates, adapter.as_ref(), &mut selection);
    selection.n_candidates = pool.len();
    if pool.is_empty() {
        selection.error = "no candidate produced an artifact".to_string();
        return Ok(selection);
    }

    selection.id_map = assign_ids(&pool.keys().cloned().collect::<Vec<_>>(), task_id, k, mode);

    let root = work_dir.join("selection").join(format!("{mode}{k}"));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root)?;
    std::fs::write(root.join("task.md"), adapter.task_prompt(task_id))?;
    context::copy_source(adapter.as_ref(), task_id, &root)?;

    let candidate_dir = root.join("candidates");
    let asset_names = write_candidates(
        &selection,
        &artifacts,
        &pool,
        &candidate_dir,
        adapter.as_ref(),
    )?;

    let ids: Vec<String> = selection.id_map.keys().cloned().collect();
    let ids_list = ids.join(", ");
    let assets_line = if asset_names.is_empty() {
        String::new()
    } else {
        let shown: Vec<&String> = asset_names.iter().take(4).collect();
        DEFAULT_ASSETS_LINE.replace(
            "{shown}",
            &shown
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        )
    };
    let assets_evidence = if asset_names.is_empty() {
        String::new()
    } else {
        let shown: Vec<&String> = asset_names.iter().take(4).collect();
        format!(
            "context/candidates/<id>/        rendered evidence per candidate: {}\n",
            shown
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    let mission = format!(
        "{}\n\n# YOUR EVIDENCE\n\nIt is on disk. Read it -- do not answer from this message \
         alone.\n\ncontext/task.md                 the instructions\ncontext/source/                 task \
         source materials, when supplied\ncontext/candidates/<id>.md      one file per \
         candidate: {ids_list}\n{assets_evidence}\nOpen every candidate before choosing{}. Choose \
         exactly one of: {ids_list}.",
        prompts::select(
            &prompts_for_task,
            pool.len(),
            pool_kind,
            &assets_line,
        ),
        if asset_names.is_empty() {
            String::new()
        } else {
            ", INCLUDING the rendered evidence in its directory".to_string()
        }
    );

    context::assert_no_grader_verdicts(&root)?;

    match proposer
        .call(
            &mission,
            Some(&root),
            &format!("select.{mode}{k}"),
            CallOptions::default(),
        )
        .await
    {
        Ok(reply) => {
            selection.usd += reply.cost_usd;
            let Some(anon) = parse_choice(&reply.text) else {
                let error = "no ```choice block in the reply".to_string();
                fallback(&mut selection, &pool, pool_kind, &error);
                return Ok(selection);
            };
            if !selection.id_map.contains_key(&anon) {
                let error = format!("chose {anon:?}, which is not one of {ids_list}");
                fallback(&mut selection, &pool, pool_kind, &error);
                return Ok(selection);
            }
            selection.why = parse_why(&reply.text).chars().take(2000).collect();
            selection.chosen_label = selection.id_map[&anon].clone();
            selection.chosen_id = anon;
            selection.ok = true;
        }
        Err(error) => {
            selection.usd += 0.0;
            fallback(&mut selection, &pool, pool_kind, &error.to_string());
        }
    }

    if let Some(view) = pool.get(&selection.chosen_label) {
        selection.chosen_run_id = view.run_id.clone();
        selection.chosen_is_base = is_base(&selection.chosen_label);
        let run_dir = view.run_dir.to_string_lossy().to_string();
        persist(&selection, &root, &run_dir);
    }
    Ok(selection)
}

/// Deliver the single `k = 1` final without a selector session.
pub fn trivial_selection(
    task_id: &str,
    k: usize,
    mode: &str,
    candidates: &BTreeMap<String, RunView>,
    adapter: &dyn BenchmarkAdapter,
    work_dir: &Path,
) -> Result<Selection> {
    if candidates.len() > 1 {
        return Err(crate::error::HarnessError::Selection(format!(
            "trivial_selection expects at most one candidate (the k=1 final), got {:?}",
            candidates.keys().collect::<Vec<_>>()
        )));
    }
    let mut selection = Selection {
        task_id: task_id.to_string(),
        mode: mode.to_string(),
        k,
        trivial: true,
        evidence: "deliverable".to_string(),
        ..Default::default()
    };
    let (pool, _artifacts) = render_pool(candidates, adapter, &mut selection);
    selection.n_candidates = pool.len();
    if pool.is_empty() {
        selection.error =
            "no candidate produced an artifact (a finals-only pool has no base fallback)"
                .to_string();
        return Ok(selection);
    }
    let label = pool.keys().next().cloned().unwrap_or_default();
    selection.ok = true;
    selection.chosen_id = "A".to_string();
    selection.chosen_label = label.clone();
    selection.id_map.insert("A".to_string(), label.clone());
    let view = &pool[&label];
    selection.chosen_run_id = view.run_id.clone();
    selection.chosen_is_base = is_base(&label);
    selection.why =
        "trivial pool: single final at k=1; delivered without a selector session".to_string();

    let root = work_dir.join("selection").join(format!("{mode}{k}"));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root)?;
    persist(&selection, &root, &view.run_dir.to_string_lossy());
    Ok(selection)
}

/// Learn from the harness edits, the decisions, the trajectories and the deliverables, after
/// the adoption has been made.
#[allow(clippy::too_many_arguments)]
pub async fn reflect_adoption(
    task_id: &str,
    selection: &mut Selection,
    candidates: &BTreeMap<String, RunView>,
    adapter: Arc<dyn BenchmarkAdapter>,
    proposer: Arc<dyn Proposer>,
    work_dir: &Path,
    decisions: &BTreeMap<String, String>,
    chosen_tree: &HarnessTree,
) -> Result<Experience> {
    if !selection.ok {
        return Ok(Experience::default());
    }
    let root = work_dir
        .join("reflection")
        .join(format!("{}{}", selection.mode, selection.k));
    let harnesses = work_dir.join("harnesses");
    let pool: Vec<(String, PathBuf, Option<RunView>)> = candidates
        .iter()
        .filter(|(label, _)| !is_base(label))
        .map(|(label, view)| (label.clone(), harnesses.join(label), Some(view.clone())))
        .collect();
    let evidence = context::build(
        &root,
        adapter.as_ref(),
        task_id,
        &candidates.values().cloned().collect::<Vec<_>>(),
        Some(&harnesses.join(&selection.chosen_label)),
        None,
        &pool,
        decisions,
        None,
    )?;
    let base_harness = adapter.base_harness();
    if base_harness.is_dir() {
        copy_tree(&base_harness, &root.join("base_harness"))?;
    }
    std::fs::write(
        root.join("adoption.json"),
        serde_json::to_string_pretty(&serde_json::json!({
            "chosen_label": selection.chosen_label,
            "candidate_ids": selection.id_map,
            "reason": selection.why,
        }))
        .unwrap_or_default(),
    )?;
    context::assert_no_grader_verdicts(&root)?;

    let prompts_for_task = crate::spec::resolve_prompts(adapter.as_ref(), task_id);
    let mission = format!(
        "{}\n\n# WHAT HAPPENED\n\nHarness {} was adopted. The selection reasoning was:\n\n{}\n\n\
         context/adoption.json maps any anonymous IDs in that reasoning to rollout labels. Compare \
         context/harness/ with context/base_harness/ and the candidates in context/pool/. Read the \
         decisions and execution contrasts before writing.\n\n{}",
        prompts::experience_prompt(&prompts_for_task),
        selection.chosen_label,
        selection.why,
        evidence.layout()
    );
    let experience_root = root.with_file_name(format!(
        "{}{}.experience",
        root.file_name().unwrap_or_default().to_string_lossy(),
        ""
    ));
    let _ = std::fs::remove_dir_all(&experience_root);
    copy_tree(&root, &experience_root)?;
    let _ = std::fs::remove_file(experience_root.join("selection.json"));
    context::assert_no_grader_verdicts(&experience_root)?;

    let reply = match proposer
        .call(
            &mission,
            Some(&experience_root),
            &format!("experience.{}{}", selection.mode, selection.k),
            CallOptions::default(),
        )
        .await
    {
        Ok(reply) => reply,
        Err(_) => return Ok(Experience::default()),
    };
    selection.usd += reply.cost_usd;
    if let Some(edits) = parse_edits(&reply.text) {
        let _ = std::fs::write(root.join("edits.md"), format!("{edits}\n"));
    }
    let Some(experience) = parse_experience(&reply.text) else {
        return Ok(Experience::default());
    };
    let mut checked = HarnessTree::new();
    checked.insert(
        "EXPERIENCE.md".to_string(),
        serde_json::to_string(&experience).unwrap_or_default(),
    );
    context::assert_tree_has_no_grader_verdicts(&checked)?;
    let _ = chosen_tree;
    Ok(experience)
}

/// Copy a tree.
fn copy_tree(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in walkdir::WalkDir::new(src).sort_by_file_name() {
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(src) else {
            continue;
        };
        let target = dst.join(rel);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(entry.path(), &target)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_anonymous_ids_are_ordered() {
        assert_eq!(anon_id(0), "A");
        assert_eq!(anon_id(25), "Z");
        assert_eq!(anon_id(26), "AA");
        assert_eq!(anon_id(51), "AZ");
        assert_eq!(anon_id(52), "BA");
    }

    #[test]
    fn the_screen_rejects_what_a_regex_can_see() {
        assert_eq!(
            screen_deliverable("a", "   "),
            Some("empty".to_string()),
            "an empty deliverable is screened"
        );
        assert!(
            screen_deliverable("a", "short").is_some(),
            "a deliverable under the floor is screened"
        );
        let placeholders = (0..10)
            .map(|index| format!("row {index}: TODO confirm"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            screen_deliverable("a", &placeholders)
                .map(|gate| gate.contains("placeholders"))
                .unwrap_or(false),
            "a placeholder-heavy deliverable is screened: {:?}",
            screen_deliverable("a", &placeholders)
        );
        let solid = "# Review\n\n## Coverage\nEvery requested section is present and every \
             finding is grounded in the source material the work was done against.\n\n\
             ## Findings\nNone. The deliverable is complete, consistent and finishes every \
             section the request named, with values delivered as values.\n";
        assert_eq!(screen_deliverable("a", solid), None,);
    }

    #[test]
    fn the_id_assignment_is_stable_for_the_same_inputs() {
        let labels = vec!["agg1".to_string(), "agg2".to_string(), "agg3".to_string()];
        let first = assign_ids(&labels, "task-1", 3, "agg");
        let second = assign_ids(&labels, "task-1", 3, "agg");
        assert_eq!(first, second);
        assert_eq!(first.len(), 3);
        let other = assign_ids(&labels, "task-2", 3, "agg");
        assert_ne!(first, other);
    }

    #[test]
    fn the_choice_block_is_parsed() {
        assert_eq!(
            parse_choice("reasoning\n```choice\nB\n```").as_deref(),
            Some("B")
        );
        assert_eq!(parse_choice("```choice\nZ\n```").as_deref(), Some("Z"));
        assert!(parse_choice("no block").is_none());
    }

    #[test]
    fn the_experience_block_needs_all_three_fields() {
        let complete =
            "<experience>\ncue: c\nlesson: l\nevidence: e\nconfidence: high\n</experience>";
        let parsed = parse_experience(complete).unwrap();
        assert_eq!(parsed.cue, "c");
        assert_eq!(parsed.lesson, "l");
        let incomplete = "<experience>\ncue: c\nlesson: l\n</experience>";
        assert!(parse_experience(incomplete).is_none());
    }

    #[test]
    fn the_pool_holds_exactly_the_k_finals() {
        let mut rollouts = BTreeMap::new();
        for label in ["base1", "inv1", "dom1", "agg1", "agg2"] {
            rollouts.insert(
                label.to_string(),
                RunView {
                    label: label.to_string(),
                    run_id: label.to_string(),
                    run_dir: PathBuf::from("/tmp"),
                    ok: true,
                    delivered: true,
                    cost_usd: 0.0,
                    wall_s: 0.0,
                    error: String::new(),
                },
            );
        }
        let pool = selection_pool("agg", 2, &rollouts);
        assert_eq!(
            pool.keys().cloned().collect::<Vec<_>>(),
            vec!["agg1".to_string(), "agg2".to_string()]
        );
    }
}
