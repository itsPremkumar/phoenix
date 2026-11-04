//! The evidence tree an improving session reads. The only way evidence reaches a model.
//!
//! ```text
//! context/task.md                  the task as the agent received it
//! context/rollouts/<label>.md      full trajectory -- no prompt-budget truncation
//! context/deliverables/<label>.md  the artefact, via the benchmark's own extractor
//! context/harness/<rel>            the component tree being edited
//! context/library/INDEX.md         earlier tasks in this domain, and their full harnesses
//! context/pool/<label>/            a candidate's harness and its rollout
//! context/decisions/<label>.md     the decisions earlier stages reached
//! context/source/                  the material the work was done from
//! ```
//!
//! Evidence is served as files and the mission is a short pointer, so nothing is truncated to
//! fit a prompt.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{HarnessError, Result};
use crate::spec::{BenchmarkAdapter, RunView};
use crate::tree::HarnessTree;

/// A built evidence tree, plus what actually landed in it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ContextTree {
    /// Where the tree lives.
    pub root: PathBuf,
    /// The task it is about.
    pub task_id: String,
    /// The rollout labels whose trajectory was written.
    pub rollouts: Vec<String>,
    /// The rollout labels whose deliverable was written.
    pub deliverables: Vec<String>,
    /// How many harness files were copied in.
    pub harness_files: usize,
    /// Whether a domain library was copied in.
    pub library: bool,
    /// The pool labels that were written.
    pub pool: Vec<String>,
    /// The rollouts whose trajectory could not be rendered.
    pub failed: Vec<String>,
    /// `contents` or `names`.
    pub deliverables_mode: String,
    /// How many source files were copied in.
    pub source_files: usize,
    /// How many decision notes were written.
    pub decisions: usize,
}

impl ContextTree {
    /// The evidence-layout listing that goes in the mission. It mentions only what exists.
    pub fn layout(&self) -> String {
        let mut lines =
            vec!["context/task.md                  the task as the agent received it".to_string()];
        if self.source_files > 0 {
            lines.push("context/source/                 task source materials".to_string());
        }
        if self.decisions > 0 {
            lines.push(
                "context/decisions/              earlier edits and composition decisions"
                    .to_string(),
            );
        }
        if !self.rollouts.is_empty() {
            let shown: Vec<String> = self.rollouts.iter().take(6).cloned().collect();
            let more = if self.rollouts.len() > 6 {
                format!(" (+{} more)", self.rollouts.len() - 6)
            } else {
                String::new()
            };
            lines.push(format!(
                "context/rollouts/               FULL trajectories: {}{more}",
                shown.join(", ")
            ));
        }
        if !self.deliverables.is_empty() {
            if self.deliverables_mode == "names" {
                lines.push(
                    "context/deliverables/<label>/    INDEX.md lists WHICH files each rollout \
                     produced -- names only."
                        .to_string(),
                );
                lines.push(
                    "                                 File contents are deliberately not provided on \
                     this benchmark; work from the trajectories and the file set itself."
                        .to_string(),
                );
            } else {
                lines.push(
                    "context/deliverables/<label>/    the files each rollout produced, one per \
                     artefact (browse INDEX.md for the set)"
                        .to_string(),
                );
            }
        }
        if self.harness_files > 0 {
            lines.push(format!(
                "context/harness/                the harness you are editing ({} files)",
                self.harness_files
            ));
        }
        if !self.pool.is_empty() {
            lines.push(format!(
                "context/pool/                   {} candidates, each with its harness and its \
                 rollout",
                self.pool.len()
            ));
        }
        if self.library {
            lines.push(
                "context/library/                earlier tasks in this area -- browse INDEX.md \
                 first, then open what looks relevant"
                    .to_string(),
            );
        }
        lines.join("\n")
    }
}

/// Write the evidence tree; return what landed, so the mission describes only that.
///
/// `obs_trunc` applies per observation, but a trajectory as a whole is written in full.
#[allow(clippy::too_many_arguments)]
pub fn build(
    dest: impl AsRef<Path>,
    adapter: &dyn BenchmarkAdapter,
    task_id: &str,
    rollouts: &[RunView],
    harness_dir: Option<&Path>,
    library_dir: Option<&Path>,
    pool: &[(String, PathBuf, Option<RunView>)],
    decisions: &BTreeMap<String, String>,
    obs_trunc: Option<usize>,
) -> Result<ContextTree> {
    let dest = dest.as_ref();
    if dest.exists() {
        let _ = std::fs::remove_dir_all(dest);
    }
    std::fs::create_dir_all(dest)?;
    let trunc = obs_trunc.unwrap_or(adapter.spec().obs_trunc);

    std::fs::write(dest.join("task.md"), adapter.task_prompt(task_id))?;
    let source_files = copy_source(adapter, task_id, dest)?;

    if !decisions.is_empty() {
        for (label, notes) in decisions {
            let path = dest.join("decisions").join(format!("{label}.md"));
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(
                &path,
                if notes.trim().is_empty() {
                    "No decision notes returned.".to_string()
                } else {
                    notes.clone()
                },
            )?;
        }
    }

    let mut got_rollouts: Vec<String> = Vec::new();
    let mut got_deliverables: Vec<String> = Vec::new();
    let mut failed: Vec<String> = Vec::new();
    if !rollouts.is_empty() {
        std::fs::create_dir_all(dest.join("rollouts"))?;
        std::fs::create_dir_all(dest.join("deliverables"))?;
    }
    let names_only = adapter.spec().proposer_deliverables == "names";
    for rollout in rollouts {
        match write_rollout(dest, rollout, adapter, trunc, names_only) {
            Ok(failure) => {
                if failure.is_empty() {
                    got_rollouts.push(rollout.label.clone());
                } else {
                    failed.push(failure);
                }
            }
            Err(error) => {
                failed.push(format!("{}: {error}", rollout.label));
            }
        }
        got_deliverables.push(rollout.label.clone());
    }

    let mut harness_files = 0usize;
    if let Some(harness_dir) = harness_dir {
        if harness_dir.is_dir() {
            assert_no_leak_paths(harness_dir, &adapter.spec().leak_globs)?;
            harness_files = copy_tree(harness_dir, &dest.join("harness"))?;
        }
    }

    let pool_labels = write_pool(dest, pool, adapter, trunc, names_only)?;

    let mut library = false;
    if let Some(library_dir) = library_dir {
        if library_dir.is_dir() && std::fs::read_dir(library_dir)?.next().is_some() {
            assert_no_leak_paths(library_dir, &adapter.spec().leak_globs)?;
            copy_tree(library_dir, &dest.join("library"))?;
            library = true;
        }
    }

    assert_no_leak_paths(dest, &adapter.spec().leak_globs)?;
    assert_no_grader_verdicts(dest)?;

    if !rollouts.is_empty() && got_rollouts.is_empty() {
        return Err(HarnessError::Context(format!(
            "no trajectory could be rendered for ANY rollout -- the proposer would be adapting on \
             nothing: {}",
            failed
                .iter()
                .take(4)
                .cloned()
                .collect::<Vec<_>>()
                .join("; ")
        )));
    }

    Ok(ContextTree {
        root: dest.to_path_buf(),
        task_id: task_id.to_string(),
        rollouts: got_rollouts,
        deliverables: got_deliverables,
        harness_files,
        library,
        pool: pool_labels,
        failed,
        deliverables_mode: if names_only { "names" } else { "contents" }.to_string(),
        source_files,
        decisions: decisions.len(),
    })
}

/// Copy the task's source material under `root`, minus the answer-key paths.
pub fn copy_source(adapter: &dyn BenchmarkAdapter, task_id: &str, root: &Path) -> Result<usize> {
    let Some(src) = adapter.task_files(task_id) else {
        return Ok(0);
    };
    if !src.is_dir() {
        return Ok(0);
    }
    let dst = root.join("source");
    let mut count = 0usize;
    for entry in walkdir::WalkDir::new(&src).sort_by_file_name() {
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_file() {
            continue;
        }
        if entry
            .path()
            .components()
            .any(|c| c.as_os_str() == "__pycache__")
        {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(&src) else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        if adapter
            .spec()
            .leak_globs
            .iter()
            .any(|pattern| glob_matches(&rel, pattern))
        {
            continue;
        }
        let target = dst.join(&rel);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(entry.path(), &target)?;
        count += 1;
    }
    if count > 0 {
        assert_no_leak_paths(&dst, &adapter.spec().leak_globs)?;
    }
    Ok(count)
}

fn write_rollout(
    dest: &Path,
    rollout: &RunView,
    adapter: &dyn BenchmarkAdapter,
    trunc: usize,
    names_only: bool,
) -> Result<String> {
    let mut failure = String::new();
    let trajectory_path = dest.join("rollouts").join(format!("{}.md", rollout.label));
    match std::fs::write(
        &trajectory_path,
        adapter.trajectory(&rollout.run_dir, trunc),
    ) {
        Ok(()) => {}
        Err(error) => {
            let _ = std::fs::write(
                &trajectory_path,
                format!("(trajectory unavailable: {error})"),
            );
            failure = format!("{}: {error}", rollout.label);
        }
    }

    let deliverable_dir = dest.join("deliverables").join(&rollout.label);
    if names_only {
        std::fs::create_dir_all(&deliverable_dir)?;
        let names = adapter.deliverable_listing(&rollout.run_dir);
        std::fs::write(
            deliverable_dir.join("INDEX.md"),
            listing_markdown(&rollout.label, &names),
        )?;
        return Ok(failure);
    }

    let text = adapter.deliverable_text(&rollout.run_dir);
    let files = adapter.deliverable_files(&rollout.run_dir);
    std::fs::create_dir_all(dest.join("deliverables"))?;

    if files.len() > 1 {
        // A multi-artefact deliverable gets one entry per file, plus an index, so the
        // proposer reads the artefacts rather than a concatenation of them.
        let dir = dest.join("deliverables").join(&rollout.label);
        std::fs::create_dir_all(&dir)?;
        let mut index = vec![
            format!("# {} produced {} file(s)\n", rollout.label, files.len()),
            String::new(),
        ];
        for (name, body) in &files {
            let safe = name.replace('/', "__");
            let file_name = if safe.ends_with(".txt") {
                safe.clone()
            } else {
                format!("{safe}.txt")
            };
            let _ = std::fs::write(dir.join(&file_name), body);
            index.push(format!(
                "- `{name}` ({} chars extracted)",
                body.chars().count()
            ));
        }
        for image in adapter.deliverable_images(&rollout.run_dir).iter().take(8) {
            let target = dir.join("images").join(
                image
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "image".to_string()),
            );
            if let Some(parent) = target.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::copy(image, &target);
        }
        index.push(String::new());
        index.push(
            "Each `.txt` is the artefact converted to text by the SAME reader the work is \
             assessed through, so reason about correctness from these -- an artefact that does \
             not survive that conversion is treated as unreadable however good it looks. \
             `images/` holds any images from the same set."
                .to_string(),
        );
        let _ = std::fs::write(dir.join("INDEX.md"), index.join("\n"));
        return Ok(failure);
    }

    let body = if text.trim().is_empty() {
        "(no deliverable produced)".to_string()
    } else {
        text
    };
    let _ = std::fs::write(
        dest.join("deliverables")
            .join(format!("{}.md", rollout.label)),
        body,
    );
    Ok(failure)
}

const WITHHELD_NOTE: &str =
    "CONTENTS ARE WITHHELD ON THIS PATH, DELIBERATELY. You are shown WHICH \
files the rollout\nproduced and not what is inside them. This is not an oversight and not a size \
budget:\non this benchmark the extracted-deliverable tree lives inside the same trial directory \
as\nthe grader's own output, so serving file bodies here once served the grader's pass rate\nand \
failed-check names along with them. Reason about the work from the TRAJECTORY -- what\nwas \
attempted, what was observed, what the run did with what it saw -- and from the file\nset \
itself, which is evidence in its own right: the task names the artefacts it expects,\nso a \
missing or misnamed file is a finding. Do not ask for the contents and do not infer\nthat an \
unlisted file is empty.";

fn listing_markdown(label: &str, names: &[String]) -> String {
    let mut out = format!(
        "# {label} produced {} file(s)\n\n{label}: {names:?}\n\n",
        names.len()
    );
    for name in names {
        out.push_str(&format!("- `{name}`\n"));
    }
    out.push('\n');
    out.push_str(WITHHELD_NOTE);
    out
}

fn write_pool(
    dest: &Path,
    pool: &[(String, PathBuf, Option<RunView>)],
    adapter: &dyn BenchmarkAdapter,
    trunc: usize,
    names_only: bool,
) -> Result<Vec<String>> {
    let mut written: Vec<String> = Vec::new();
    let surface = adapter.substrate().surface();
    for (label, candidate_dir, rollout) in pool {
        let dir = dest.join("pool").join(label);
        std::fs::create_dir_all(&dir)?;
        if candidate_dir.is_dir() {
            assert_no_leak_paths(candidate_dir, &adapter.spec().leak_globs)?;
            copy_tree(candidate_dir, &dir.join("harness"))?;
            let reference = crate::tree::read_tree(surface, dest.join("harness"), None);
            let candidate = crate::tree::read_tree(surface, candidate_dir, None);
            std::fs::write(
                dir.join("harness.diff"),
                unified_diff(&reference, &candidate, label),
            )?;
        }
        if let Some(rollout) = rollout {
            let _ = std::fs::write(
                dir.join("rollout.md"),
                adapter.trajectory(&rollout.run_dir, trunc),
            );
            let produced = adapter.deliverable_text(&rollout.run_dir);
            let body = if names_only {
                let names: Vec<String> = produced
                    .lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .map(str::to_string)
                    .collect();
                listing_markdown(label, &names)
            } else if produced.trim().is_empty() {
                "(nothing produced)".to_string()
            } else {
                produced
            };
            let _ = std::fs::write(dir.join("produced.md"), body);
        }
        written.push(label.clone());
    }
    Ok(written)
}

/// A unified diff between the reference tree and a candidate tree.
fn unified_diff(reference: &HarnessTree, candidate: &HarnessTree, label: &str) -> String {
    let mut names: Vec<&String> = reference.keys().chain(candidate.keys()).collect();
    names.sort();
    names.dedup();
    let mut out = String::new();
    for name in names {
        let before = reference.get(name).map(String::as_str).unwrap_or("");
        let after = candidate.get(name).map(String::as_str).unwrap_or("");
        if before == after {
            continue;
        }
        out.push_str(&format!("--- current/{name}\n+++ {label}/{name}\n"));
        for line in before.lines() {
            out.push_str(&format!("-{line}\n"));
        }
        for line in after.lines() {
            out.push_str(&format!("+{line}\n"));
        }
    }
    out
}

/// Copy a tree, dropping byte-compiled files. Returns the file count.
fn copy_tree(src: &Path, dst: &Path) -> Result<usize> {
    let mut count = 0usize;
    for entry in walkdir::WalkDir::new(src).sort_by_file_name() {
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_file() {
            continue;
        }
        if entry
            .path()
            .components()
            .any(|c| c.as_os_str() == "__pycache__")
            || entry
                .path()
                .extension()
                .map(|ext| ext == "pyc")
                .unwrap_or(false)
        {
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
        count += 1;
    }
    Ok(count)
}

/// Reject benchmark-declared answer-key paths before a context reaches a model.
pub fn assert_no_leak_paths(root: impl AsRef<Path>, patterns: &[String]) -> Result<()> {
    let root = root.as_ref();
    if patterns.is_empty() || !root.is_dir() {
        return Ok(());
    }
    let mut hits: Vec<String> = Vec::new();
    for entry in walkdir::WalkDir::new(root).sort_by_file_name() {
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(root) else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        if patterns.iter().any(|pattern| glob_matches(&rel, pattern)) {
            hits.push(rel);
        }
    }
    if !hits.is_empty() {
        hits.sort();
        let shown = hits.iter().take(8).cloned().collect::<Vec<_>>().join(", ");
        return Err(HarnessError::Context(format!(
            "answer-key path(s) would enter model context: {shown}"
        )));
    }
    Ok(())
}

/// The strings that mark a grader's own output.
pub const GRADER_VERDICT_MARKERS: &[&str] = &[
    "deterministic_eval_summary",
    "deterministic_eval_result",
    "judge_scope_and_deterministic_status",
    "Judge findings on the rendered result",
    "\"passed_count\"",
    "\"pass_rate\"",
    "\"test_pass_rate\"",
];

const MARKER_SCAN_SUFFIXES: &[&str] = &[
    "md", "txt", "json", "csv", "tsv", "yaml", "yml", "html", "htm", "log", "py", "js", "sh",
    "xml", "ini", "toml", "patch", "diff", "",
];

/// Refuse a context tree containing the grader's own output, by file name and by content.
///
/// A tripwire on the adapters' read boundary, not the defence itself: if it fires, find the
/// read path that produced the match rather than widening the marker list.
pub fn assert_no_grader_verdicts(root: impl AsRef<Path>) -> Result<()> {
    let root = root.as_ref();
    if !root.is_dir() {
        return Ok(());
    }
    for entry in walkdir::WalkDir::new(root).sort_by_file_name() {
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(root) else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        for marker in GRADER_VERDICT_MARKERS {
            if rel.contains(marker) {
                return Err(HarnessError::Context(format!(
                    "grader verdict would enter model context: {rel:?} matched marker {marker:?} in \
                     its NAME. The tripwire fired -- this is a leak, not a false positive to widen \
                     around. Find the read path that produced it."
                )));
            }
        }
        let suffix = entry
            .path()
            .extension()
            .map(|ext| ext.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if !MARKER_SCAN_SUFFIXES.contains(&suffix.as_str()) {
            continue;
        }
        let Ok(body) = std::fs::read_to_string(entry.path()) else {
            continue;
        };
        for marker in GRADER_VERDICT_MARKERS {
            if let Some(offset) = body.find(marker) {
                let start = offset.saturating_sub(60);
                let end = (offset + 120).min(body.len());
                let window = &body[start..end];
                return Err(HarnessError::Context(format!(
                    "grader verdict would enter model context: {rel:?} contains marker \
                     {marker:?} at offset {offset} ({window:?}). The tripwire fired -- this is a \
                     leak, not a false positive to widen around. Find the read path that produced \
                     it."
                )));
            }
        }
    }
    Ok(())
}

/// The same tripwire on an agent-authored harness tree, before it can be rolled or stored.
pub fn assert_tree_has_no_grader_verdicts(tree: &HarnessTree) -> Result<()> {
    for rel in tree.keys() {
        for marker in GRADER_VERDICT_MARKERS {
            if rel.contains(marker) {
                return Err(HarnessError::Context(format!(
                    "harness file {rel:?} has grader-verdict marker {marker:?} in its NAME; rename \
                     it -- files carrying these strings cannot be served as evidence to later tasks"
                )));
            }
        }
        let suffix = Path::new(rel)
            .extension()
            .map(|ext| ext.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if !MARKER_SCAN_SUFFIXES.contains(&suffix.as_str()) {
            continue;
        }
        let body = &tree[rel];
        for marker in GRADER_VERDICT_MARKERS {
            if let Some(offset) = body.find(marker) {
                let start = offset.saturating_sub(60);
                let end = (offset + 120).min(body.len());
                let window = &body[start..end];
                return Err(HarnessError::Context(format!(
                    "harness file {rel:?} contains grader-verdict marker {marker:?} at offset \
                     {offset} ({window:?}); remove or rename that string -- files carrying it \
                     cannot be served as evidence to later tasks"
                )));
            }
        }
    }
    Ok(())
}

/// The short pointer to the evidence on disk: the job, where the evidence is, and the
/// instruction to open it.
pub fn mission(tree: &ContextTree, job: &str) -> String {
    let mut parts: Vec<String> = vec![
        job.trim().to_string(),
        String::new(),
        "# YOUR EVIDENCE".to_string(),
        String::new(),
        "It is on disk, in `context/`. Read it -- do not answer from this message alone."
            .to_string(),
        String::new(),
        tree.layout(),
        String::new(),
        "Every trajectory EVENT is present: the trajectory was not clipped to fit this mission. \
         An individual observation may contain an explicit renderer-truncation marker; that \
         marker is ours, not behaviour by the solver. Do not diagnose it as a solver failure."
            .to_string(),
        String::new(),
        "Read `task.md` and the current harness first. Inventory every available rollout or \
         candidate and inspect each at least once before deciding. For a candidate, compare what \
         changed from its editing baseline, what behaviour changed in its rollout, what improved, \
         and what regressed or remained unresolved. Then deep-read the evidence relevant to any \
         edit. Cite the specific trajectory moment behind every change; one you cannot trace to a \
         moment is speculation."
            .to_string(),
    ];
    parts.retain(|part| !part.is_empty() || true);
    parts.join("\n")
}

/// Match a path against a glob pattern.
///
/// Supports `*`, `?` and `[...]` character classes, and matches the pattern against the whole
/// path as well as against the last segment, so `answers/*.md` and `*.md` both work.
pub fn glob_matches(path: &str, pattern: &str) -> bool {
    let pattern = pattern.trim_start_matches("./").replace('\\', "/");
    if glob_match(path, &pattern) {
        return true;
    }
    let tail = path.rsplit('/').next().unwrap_or(path);
    glob_match(tail, &pattern) || glob_match(path, &format!("*/{pattern}"))
}

fn glob_match(text: &str, pattern: &str) -> bool {
    let text: Vec<char> = text.chars().collect();
    let pattern: Vec<char> = pattern.chars().collect();
    glob_match_at(&text, 0, &pattern, 0)
}

fn glob_match_at(text: &[char], mut ti: usize, pattern: &[char], mut pi: usize) -> bool {
    while pi < pattern.len() {
        match pattern[pi] {
            '*' => {
                // Collapse a run of stars, then try every split point.
                while pi < pattern.len() && pattern[pi] == '*' {
                    pi += 1;
                }
                if pi == pattern.len() {
                    return true;
                }
                for skip in ti..=text.len() {
                    if glob_match_at(text, skip, pattern, pi) {
                        return true;
                    }
                }
                return false;
            }
            '?' => {
                if ti >= text.len() {
                    return false;
                }
                ti += 1;
                pi += 1;
            }
            '[' => {
                let Some(close) = pattern[pi..].iter().position(|c| *c == ']') else {
                    if ti < text.len() && text[ti] == '[' {
                        ti += 1;
                        pi += 1;
                        continue;
                    }
                    return false;
                };
                if ti >= text.len() {
                    return false;
                }
                let mut class: Vec<char> = pattern[pi + 1..pi + close].to_vec();
                let negated = !class.is_empty() && (class[0] == '!' || class[0] == '^');
                if negated {
                    class.remove(0);
                }
                let mut hit = false;
                let mut index = 0usize;
                while index < class.len() {
                    if index + 2 < class.len() && class[index + 1] == '-' {
                        if text[ti] >= class[index] && text[ti] <= class[index + 2] {
                            hit = true;
                        }
                        index += 3;
                    } else {
                        if text[ti] == class[index] {
                            hit = true;
                        }
                        index += 1;
                    }
                }
                if hit == negated {
                    return false;
                }
                ti += 1;
                pi += close + 1;
            }
            literal => {
                if ti >= text.len() || text[ti] != literal {
                    return false;
                }
                ti += 1;
                pi += 1;
            }
        }
    }
    ti == text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs_match_the_way_the_method_expects() {
        assert!(glob_matches("answers/key.md", "answers/*.md"));
        assert!(glob_matches("answers/deep/key.md", "answers/*.md"));
        assert!(glob_matches("answers/key.md", "*.md"));
        assert!(!glob_matches("questions/key.md", "answers/*.md"));
        assert!(glob_matches("a/b.txt", "*.txt"));
    }

    #[test]
    fn a_grader_verdict_is_refused_by_name() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("deterministic_eval_result.json"), "{}").unwrap();
        let error = assert_no_grader_verdicts(dir.path()).unwrap_err();
        assert!(error.to_string().contains("its NAME"));
    }

    #[test]
    fn a_grader_verdict_is_refused_by_content() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("notes.md"),
            "the report ends with {\"pass_rate\": 0.5}",
        )
        .unwrap();
        let error = assert_no_grader_verdicts(dir.path()).unwrap_err();
        assert!(error.to_string().contains("pass_rate"));
    }

    #[test]
    fn a_clean_tree_passes() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("notes.md"), "the agent wrote a report").unwrap();
        assert_no_grader_verdicts(dir.path()).unwrap();
    }

    #[test]
    fn an_answer_key_path_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("answers")).unwrap();
        std::fs::write(dir.path().join("answers").join("key.md"), "x").unwrap();
        let error = assert_no_leak_paths(dir.path(), &["answers/*.md".to_string()]).unwrap_err();
        assert!(error.to_string().contains("answer-key path"));
    }
}
