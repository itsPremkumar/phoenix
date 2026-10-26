//! The per-domain experience library `R`: what earlier tasks in this domain produced.
//!
//! ```text
//! <root>/<mode>/<domain>/INDEX.md
//! <root>/<mode>/<domain>/harnesses/<task>/harness/<rel>   the full adopted tree
//! <root>/<mode>/<domain>/harnesses/<task>/EXPERIENCE.md   why it was picked, and the lesson
//! ```
//!
//! Retrieval is by construction: a domain's directory only ever holds same-domain entries.
//! The whole tree is carried, never a summary.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{HarnessError, Result};
use crate::tree::{self, HarnessTree, SurfaceSpec};

/// The one lesson that transfers, plus the record of what each edit did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Experience {
    /// The shape of situation the lesson applies to.
    pub cue: String,
    /// The transferable operation, naming the component it concerns.
    pub lesson: String,
    /// The edit rows the lesson rests on.
    pub evidence: String,
    /// How sure the lesson is, and why.
    pub confidence: String,
    /// The per-component record of what each edit did.
    pub edits: String,
}

impl Experience {
    /// Whether the experience is complete enough to be stored.
    ///
    /// An incomplete record is not a lesson: a cue without evidence is a guess, and a guess
    /// in the library poisons every later task that reads it.
    pub fn is_complete(&self) -> bool {
        !self.cue.trim().is_empty()
            && !self.lesson.trim().is_empty()
            && !self.evidence.trim().is_empty()
    }
}

/// Whether an experience record is worth storing.
pub fn has_experience(experience: &Experience) -> bool {
    experience.is_complete()
}

/// One directory name for a domain, never a path: only the separators and the whitespace
/// around them collapse, so a domain without one maps to itself.
pub fn domain_dir(domain: &str) -> String {
    let mut out = String::new();
    let mut last_was_separator = false;
    for ch in domain.chars() {
        if ch == '/' || ch == '\\' {
            if !last_was_separator {
                out.push_str("__");
                last_was_separator = true;
            }
            continue;
        }
        last_was_separator = false;
        if ch.is_whitespace() {
            continue;
        }
        out.push(ch);
    }
    let trimmed = out.trim().to_string();
    if trimmed.is_empty() {
        "unknown".to_string()
    } else {
        trimmed
    }
}

/// The directory name of a task inside the library.
pub fn slug(task_id: &str) -> String {
    task_id.replace('/', "__")
}

/// One `(run, domain)` library: read before each task, appended after.
#[derive(Debug, Clone)]
pub struct Library {
    root: PathBuf,
    domain: String,
    surface: SurfaceSpec,
}

impl Library {
    /// Build a library rooted at `root` for one domain.
    pub fn new(root: impl Into<PathBuf>, domain: impl Into<String>, surface: SurfaceSpec) -> Self {
        Self {
            root: root.into(),
            domain: domain.into(),
            surface,
        }
    }

    /// The domain this library holds.
    pub fn domain(&self) -> &str {
        &self.domain
    }

    /// The root this library lives under.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The domain directory.
    pub fn dir(&self) -> PathBuf {
        self.root.join(domain_dir(&self.domain))
    }

    /// The index file.
    pub fn index(&self) -> PathBuf {
        self.dir().join("INDEX.md")
    }

    /// The directory of one task's entry.
    pub fn entry_dir(&self, task_id: &str) -> PathBuf {
        self.dir().join("harnesses").join(slug(task_id))
    }

    /// Whether the library has anything in it.
    pub fn exists(&self) -> bool {
        self.index().is_file()
    }

    /// The directory handed to an improving session, or `None` when this domain is empty.
    pub fn context_dir(&self) -> Option<PathBuf> {
        let dir = self.dir();
        if !self.exists() {
            return None;
        }
        let has_entries = walkdir::WalkDir::new(&dir)
            .into_iter()
            .filter_map(|entry| entry.ok())
            .any(|entry| entry.file_name() == "EXPERIENCE.md");
        if has_entries {
            Some(dir)
        } else {
            None
        }
    }

    /// The task ids this library holds.
    pub fn entries(&self) -> Vec<String> {
        let dir = self.dir().join("harnesses");
        let mut names: Vec<String> = match std::fs::read_dir(&dir) {
            Ok(entries) => entries
                .filter_map(|entry| entry.ok())
                .filter(|entry| entry.path().is_dir())
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect(),
            Err(_) => Vec::new(),
        };
        names.sort();
        names
    }

    /// The adopted tree of one task.
    pub fn tree_of(&self, task_id: &str) -> HarnessTree {
        tree::read_tree(&self.surface, self.entry_dir(task_id).join("harness"), None)
    }

    /// Drop the entries of these tasks and rebuild the index. Unknown tasks are ignored.
    pub fn forget(&mut self, task_ids: &[String]) {
        let mut removed = false;
        for task_id in task_ids {
            let dir = self.entry_dir(task_id);
            if dir.is_dir() {
                let _ = std::fs::remove_dir_all(&dir);
                removed = true;
            }
        }
        if removed {
            let _ = self.rebuild_index();
        }
    }

    /// Keep only the entries preceding the current task in this stream.
    pub fn retain(&mut self, task_ids: &[String]) {
        let keep: std::collections::BTreeSet<String> =
            task_ids.iter().map(|task| slug(task)).collect();
        let drop: Vec<String> = self
            .entries()
            .into_iter()
            .filter(|entry| !keep.contains(entry))
            .collect();
        self.forget(&drop);
    }

    /// Store one adopted harness plus why it was adopted, and rebuild the index from disk.
    ///
    /// The tree is checked for grader verdicts before anything is written: a tree that
    /// carries one could never afterwards be served as evidence to a later task.
    pub fn add(
        &mut self,
        task_id: &str,
        harness: &HarnessTree,
        why: &str,
        label: &str,
        run_id: &str,
        experience: &Experience,
    ) -> Result<Option<PathBuf>> {
        if !has_experience(experience) {
            return Ok(None);
        }
        crate::context::assert_tree_has_no_grader_verdicts(harness)?;
        let rendered = format!("{}\n{}", experience.edits, why);
        crate::context::assert_tree_has_no_grader_verdicts(&{
            let mut single = HarnessTree::new();
            single.insert("EXPERIENCE.md".to_string(), rendered.clone());
            single
        })?;

        let dir = self.entry_dir(task_id);
        let _ = std::fs::remove_dir_all(dir.join("harness"));
        std::fs::create_dir_all(dir.join("harness"))?;
        tree::write_tree(&self.surface, harness, dir.join("harness"), false)?;

        let mut lines = vec![
            format!("# {task_id}"),
            String::new(),
            format!("- adopted: `{label}`")
                + &if run_id.is_empty() {
                    String::new()
                } else {
                    format!("  (run `{run_id}`)")
                },
            format!("- components: {}", inventory(&self.surface, harness)),
            String::new(),
        ];
        if !why.trim().is_empty() {
            lines.push("## Why this was chosen".to_string());
            lines.push(why.trim().to_string());
            lines.push(String::new());
        }
        if !experience.edits.trim().is_empty() {
            lines.push("## What each edit did".to_string());
            lines.push(experience.edits.trim().to_string());
            lines.push(String::new());
        }
        if !experience.lesson.trim().is_empty() {
            lines.push("## Transferable lesson".to_string());
            for field in ["cue", "lesson", "evidence", "confidence"] {
                let value = match field {
                    "cue" => &experience.cue,
                    "lesson" => &experience.lesson,
                    "evidence" => &experience.evidence,
                    _ => &experience.confidence,
                };
                if !value.trim().is_empty() {
                    lines.push(format!("- **{field}**: {}", value.trim()));
                }
            }
            lines.push(String::new());
        }
        std::fs::write(dir.join("EXPERIENCE.md"), lines.join("\n"))?;
        self.rebuild_index()?;
        Ok(Some(dir))
    }

    /// Regenerate `INDEX.md` from what is on disk, strongest lessons first.
    ///
    /// Entries are ordered by their lesson's confidence tier (high, then medium and the
    /// unlabelled, then low), ties broken by task name. Retrieval reads the index first, so
    /// the strongest lessons should be what it opens with.
    pub fn rebuild_index(&self) -> Result<PathBuf> {
        let mut rows = vec![
            format!("# Library — {}", self.domain),
            String::new(),
            "Each entry is an earlier task in THIS domain whose harness was chosen, stored \
             with its FULL component tree and why it was picked. Browse this index, then open \
             the entries that look relevant to the matter in front of you."
                .to_string(),
            String::new(),
        ];
        let mut ordered: Vec<(String, String, String)> = Vec::new();
        for name in self.entries() {
            let entry_dir = self.dir().join("harnesses").join(name.clone());
            let cue = field(&entry_dir.join("EXPERIENCE.md"), "cue");
            let confidence = confidence_tier(&field(
                &entry_dir.join("EXPERIENCE.md"),
                "confidence",
            ));
            ordered.push((name, cue, confidence));
        }
        ordered.sort_by(|left, right| {
            tier_rank(&left.2)
                .cmp(&tier_rank(&right.2))
                .then_with(|| left.0.cmp(&right.0))
        });
        if ordered.is_empty() {
            rows.push("_(empty — this is the first task in this domain)_".to_string());
        }
        for (name, cue, confidence) in &ordered {
            let entry_dir = self.dir().join("harnesses").join(name);
            let tree = tree::read_tree(&self.surface, entry_dir.join("harness"), None);
            rows.push(format!("## `harnesses/{name}/`"));
            rows.push(format!(
                "- harness: `harnesses/{name}/harness/` — {}",
                inventory(&self.surface, &tree)
            ));
            rows.push(format!("- why:     `harnesses/{name}/EXPERIENCE.md`"));
            if !cue.is_empty() {
                rows.push(format!("- cue:     {cue}"));
            }
            if *confidence != "unknown" {
                rows.push(format!("- confidence: {confidence}"));
            }
            rows.push(String::new());
        }
        let dir = self.dir();
        std::fs::create_dir_all(&dir)?;
        let index = self.index();
        std::fs::write(&index, rows.join("\n"))?;
        Ok(index)
    }

    /// Retract one adopted entry whose grade later came in below its own base rollouts.
    ///
    /// A library that can only grow will keep a measured regression as if it were knowledge.
    /// The entry is dropped from the domain and the retraction is recorded, so the next task
    /// neither inherits the lesson nor silently loses the history.
    pub fn retract_regression(
        &mut self,
        task_id: &str,
        adopted_frac: f64,
        base_frac: f64,
    ) -> Result<bool> {
        let dir = self.entry_dir(task_id);
        if !dir.is_dir() {
            return Ok(false);
        }
        let _ = std::fs::remove_dir_all(&dir);
        let regression_file = self.dir().join("REGRESSIONS.md");
        let line = format!(
            "- `{}`: adopted harness graded {:.0}% against base {:.0}% -- entry retracted so \
             the domain does not inherit a measured regression.\n",
            task_id,
            100.0 * adopted_frac,
            100.0 * base_frac
        );
        let mut body = match std::fs::read_to_string(&regression_file) {
            Ok(existing) => existing,
            Err(_) => "# Library regressions\n\nAdopted harnesses that later graded below \
                       their own base rollouts. Entries are retracted, not kept.\n\n"
                .to_string(),
        };
        body.push_str(&line);
        std::fs::write(&regression_file, body)?;
        self.rebuild_index()?;
        Ok(true)
    }
}

/// The confidence tier a lesson's confidence line declares.
fn confidence_tier(confidence: &str) -> String {
    let lowered = confidence.to_ascii_lowercase();
    for tier in ["high", "medium", "low"] {
        if lowered.starts_with(tier) {
            return tier.to_string();
        }
    }
    "unknown".to_string()
}

/// The sort rank of a confidence tier: high first, then medium and unknown, then low.
fn tier_rank(tier: &str) -> u8 {
    match tier {
        "high" => 0,
        "low" => 2,
        _ => 1,
    }
}

/// A one-line census of the components actually in a harness.
fn inventory(surface: &SurfaceSpec, tree: &HarnessTree) -> String {
    let mut skills = 0usize;
    let mut sub_agents = 0usize;
    let mut scripts = 0usize;
    let mut plugins = 0usize;
    let mut hooks = 0usize;
    let skill_prefix = format!("{}/", surface.skill_dir);
    let plugin_prefix = surface.plugin_dir.as_ref().map(|dir| format!("{dir}/"));
    for rel in tree.keys() {
        if rel.starts_with(&skill_prefix) && rel.ends_with("SKILL.md") {
            skills += 1;
        } else if rel.starts_with("sub_agents/") {
            sub_agents += 1;
        } else if rel.starts_with("scripts/") {
            scripts += 1;
        } else if plugin_prefix
            .as_ref()
            .map(|prefix| rel.starts_with(prefix))
            .unwrap_or(false)
        {
            plugins += 1;
        } else if surface.hooks_file.as_deref() == Some(rel.as_str()) {
            hooks += 1;
        }
    }
    let always_on = tree::always_on_text(surface, tree).len();
    let mut bits: Vec<String> = Vec::new();
    if skills > 0 {
        bits.push(format!("{skills} skills"));
    }
    if sub_agents > 0 {
        bits.push(format!("{sub_agents} sub_agents"));
    }
    if scripts > 0 {
        bits.push(format!("{scripts} scripts"));
    }
    if plugins > 0 {
        bits.push(format!("{plugins} plugins"));
    }
    if hooks > 0 {
        bits.push(format!("{hooks} hooks"));
    }
    if bits.is_empty() {
        bits.push("always-on edits only".to_string());
    }
    format!("{}; {} always-on chars", bits.join(", "), always_on)
}

/// Read one `- **name**:` field out of an experience file.
fn field(path: &Path, name: &str) -> String {
    let Ok(body) = std::fs::read_to_string(path) else {
        return String::new();
    };
    for line in body.lines() {
        let prefix = format!("- **{name}**:");
        if let Some(rest) = line.strip_prefix(&prefix) {
            return rest.trim().to_string();
        }
    }
    String::new()
}

/// The per-run library root: `<base>/<benchmark>/k<k>-<variant>`.
pub fn root_for(
    base: impl AsRef<Path>,
    benchmark: &str,
    k: usize,
    variant: &str,
    tag: &str,
) -> PathBuf {
    if !tag.is_empty() {
        return base.as_ref().join(benchmark).join(tag);
    }
    let mut parts = vec![format!("k{k}")];
    if !variant.is_empty() {
        parts.push(variant.to_string());
    }
    base.as_ref().join(benchmark).join(parts.join("-"))
}

/// Refuse a library entry that carries a grader verdict.
pub fn assert_no_grader_verdicts(harness: &HarnessTree) -> Result<()> {
    crate::context::assert_tree_has_no_grader_verdicts(harness).map_err(HarnessError::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface::phoenix_surface;

    fn experience() -> Experience {
        Experience {
            cue: "when an instrument performs several sequential acts".to_string(),
            lesson: "order the terminating act last in skills/reconciliation".to_string(),
            evidence: "failed in 2/2 base rollouts".to_string(),
            confidence: "high: the contrast is in both rollouts".to_string(),
            edits: "component: skills/reconciliation/SKILL.md".to_string(),
        }
    }

    #[test]
    fn a_domain_becomes_one_directory() {
        assert_eq!(domain_dir("legal / compliance"), "legal__compliance");
        assert_eq!(domain_dir("finance"), "finance");
        assert_eq!(domain_dir("  "), "unknown");
    }

    #[test]
    fn an_incomplete_experience_is_not_stored() {
        let mut incomplete = experience();
        incomplete.evidence = String::new();
        assert!(!has_experience(&incomplete));
        assert!(has_experience(&experience()));
    }

    #[test]
    fn the_library_stores_a_tree_and_rebuilds_its_index() {
        let dir = tempfile::tempdir().unwrap();
        let mut library = Library::new(dir.path(), "legal", phoenix_surface());
        let harness = HarnessTree::from([(
            "systemprompt.md".to_string(),
            "You are Phoenix.".to_string(),
        )]);
        let stored = library
            .add(
                "task-1",
                &harness,
                "because it worked",
                "agg1",
                "run-1",
                &experience(),
            )
            .unwrap();
        assert!(stored.is_some());
        assert!(library.exists());
        let index = std::fs::read_to_string(library.index()).unwrap();
        assert!(index.contains("task-1"));
        assert!(index.contains("when an instrument performs"));
        assert_eq!(library.entries(), vec!["task-1".to_string()]);
        assert_eq!(
            library.tree_of("task-1").get("systemprompt.md").cloned(),
            Some("You are Phoenix.".to_string())
        );
    }

    #[test]
    fn an_incomplete_experience_is_not_stored_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let mut library = Library::new(dir.path(), "legal", phoenix_surface());
        let mut incomplete = experience();
        incomplete.lesson = String::new();
        let stored = library
            .add("task-2", &HarnessTree::new(), "", "agg1", "", &incomplete)
            .unwrap();
        assert!(stored.is_none());
        assert!(library.entries().is_empty());
    }

    #[test]
    fn a_regression_retracts_its_entry_and_is_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let mut library = Library::new(dir.path(), "legal", phoenix_surface());
        let harness = HarnessTree::from([(
            "systemprompt.md".to_string(),
            "You are Phoenix.".to_string(),
        )]);
        library
            .add("task-1", &harness, "why", "agg1", "run-1", &experience())
            .unwrap();
        let retracted = library
            .retract_regression("task-1", 0.25, 0.75)
            .unwrap();
        assert!(retracted);
        assert!(
            !library.entries().contains(&"task-1".to_string()),
            "the regressed entry is gone"
        );
        let index = std::fs::read_to_string(library.index()).unwrap();
        assert!(!index.contains("harnesses/task-1/"));
        let regressions =
            std::fs::read_to_string(library.dir().join("REGRESSIONS.md")).unwrap();
        assert!(regressions.contains("`task-1`"));
        assert!(regressions.contains("25%"));
        // An unknown task is not a regression; nothing is written for it.
        assert!(!library.retract_regression("task-never-run", 0.0, 1.0).unwrap());
    }

    #[test]
    fn the_index_orders_strong_confidence_first() {
        let dir = tempfile::tempdir().unwrap();
        let mut library = Library::new(dir.path(), "legal", phoenix_surface());
        let harness = HarnessTree::from([(
            "systemprompt.md".to_string(),
            "You are Phoenix.".to_string(),
        )]);
        let mut low = experience();
        low.confidence = "low: a single rollout stands behind it".to_string();
        library
            .add("task-a", &harness, "why", "agg1", "", &low)
            .unwrap();
        let mut high = experience();
        high.confidence = "high: the contrast is in every run".to_string();
        library
            .add("task-b", &harness, "why", "agg1", "", &high)
            .unwrap();
        library.rebuild_index().unwrap();
        let index = std::fs::read_to_string(library.index()).unwrap();
        let first = index.find("harnesses/task-b/").unwrap();
        let second = index.find("harnesses/task-a/").unwrap();
        assert!(first < second, "the high-confidence lesson is listed first");
    }
}
