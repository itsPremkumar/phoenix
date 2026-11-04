//! The pre-run projection and the specification lint.
//!
//! A swarm is registered before it runs, and the operator gets one chance to see what
//! they are about to start. The projection answers that: how deep the plan is, how wide it
//! is, what the critical path looks like and how much parallelism it buys. The lint
//! refuses a plan that could not succeed and warns about one that is merely vague.
//!
//! Both are computed from the persisted plan, with no model call: a projection that costs a
//! model call is a projection the operator cannot trust to be the same twice.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

/// The largest plan the projection will inspect.
pub const MAX_PROJECTED_TASKS: usize = 500;
/// A title shorter than this is treated as a placeholder rather than a directive.
pub const MIN_DIRECTIVE_CHARS: usize = 8;

/// One task of a plan, as the projection sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanTask {
    /// The task's identifier.
    pub id: String,
    /// The task's title.
    pub title: String,
    /// The tasks this one depends on.
    pub depends_on: Vec<String>,
    /// The role that should run the task.
    pub role: Option<String>,
    /// The acceptance criteria, when the task declares any.
    pub acceptance: Option<String>,
}

/// A projection of a plan before it runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanProjection {
    /// The number of tasks in the plan.
    pub task_count: usize,
    /// The length of the longest dependency chain.
    pub depth: usize,
    /// The tasks on the longest chain, in order.
    pub critical_path: Vec<String>,
    /// The widest layer of the plan.
    pub width: usize,
    /// The layers of the plan, each layer's tasks running together.
    pub layers: Vec<Vec<String>>,
    /// The number of steps the plan needs when every task may run at once.
    pub steps: usize,
    /// How much parallelism the plan buys: the tasks per step.
    pub speedup: f64,
    /// The tasks that no role would claim.
    pub unassigned: Vec<String>,
    /// The tasks that declare no acceptance criteria.
    pub without_acceptance: Vec<String>,
}

impl PlanProjection {
    /// Project a plan.
    ///
    /// The projection is exact for the plan it is given: the depth is the longest chain,
    /// the width is the largest layer, and the speedup is the tasks per step.
    pub fn of(tasks: &[PlanTask]) -> Result<PlanProjection, String> {
        if tasks.len() > MAX_PROJECTED_TASKS {
            return Err(format!(
                "the plan holds {} tasks, above the {MAX_PROJECTED_TASKS} the projection reads",
                tasks.len()
            ));
        }
        let known: BTreeSet<&str> = tasks.iter().map(|task| task.id.as_str()).collect();
        let mut dependencies: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for task in tasks {
            let mut deps = Vec::new();
            for dependency in &task.depends_on {
                if !known.contains(dependency.as_str()) {
                    return Err(format!(
                        "the task `{}` depends on `{}`, which is not in the plan",
                        task.id, dependency
                    ));
                }
                if dependency == &task.id {
                    return Err(format!("the task `{}` depends on itself", task.id));
                }
                deps.push(dependency.as_str());
            }
            dependencies.insert(task.id.as_str(), deps);
        }

        // The layers are the topological levels: every task sits one level below the
        // deepest task it depends on.
        let mut levels: BTreeMap<&str, usize> = BTreeMap::new();
        let mut remaining: Vec<&str> = tasks.iter().map(|task| task.id.as_str()).collect();
        while !remaining.is_empty() {
            let mut progressed = false;
            let mut next = Vec::new();
            for id in &remaining {
                let deps = &dependencies[*id];
                let ready = deps
                    .iter()
                    .all(|dependency| levels.contains_key(*dependency));
                if ready {
                    let level = deps
                        .iter()
                        .map(|dependency| levels[*dependency] + 1)
                        .max()
                        .unwrap_or(0);
                    levels.insert(id, level);
                    progressed = true;
                } else {
                    next.push(*id);
                }
            }
            if !progressed {
                return Err("the plan holds a dependency cycle".into());
            }
            remaining = next;
        }

        let depth = levels.values().copied().max().unwrap_or(0) + usize::from(!levels.is_empty());
        let mut layers: Vec<Vec<String>> = vec![Vec::new(); depth];
        for (id, level) in &levels {
            layers[*level].push((*id).to_string());
        }
        let width = layers.iter().map(|layer| layer.len()).max().unwrap_or(0);
        let steps = layers.len();

        // The critical path is the longest chain: follow the deepest task back through its
        // dependencies.
        let mut critical_path = Vec::new();
        if let Some((start, _)) = levels
            .iter()
            .max_by_key(|(id, level)| (**level, dependencies[*id].len()))
        {
            let mut cursor = *start;
            loop {
                critical_path.push(cursor.to_string());
                let deps = &dependencies[cursor];
                let Some(next) = deps
                    .iter()
                    .max_by_key(|dependency| levels[**dependency])
                    .copied()
                else {
                    break;
                };
                if critical_path.contains(&next.to_string()) {
                    break;
                }
                cursor = next;
            }
        }

        // The path is walked from the terminal back to the root; it is reversed here so it
        // reads the way the work happens.
        critical_path.reverse();

        let unassigned = tasks
            .iter()
            .filter(|task| {
                task.role
                    .as_deref()
                    .map(|role| role.trim().is_empty())
                    .unwrap_or(true)
            })
            .map(|task| task.id.clone())
            .collect();
        let without_acceptance = tasks
            .iter()
            .filter(|task| {
                task.acceptance
                    .as_deref()
                    .map(|acceptance| acceptance.trim().is_empty())
                    .unwrap_or(true)
            })
            .map(|task| task.id.clone())
            .collect();

        Ok(PlanProjection {
            task_count: tasks.len(),
            depth,
            critical_path,
            width,
            layers,
            steps,
            speedup: if steps == 0 {
                0.0
            } else {
                tasks.len() as f64 / steps as f64
            },
            unassigned,
            without_acceptance,
        })
    }
}

/// How serious a lint finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LintSeverity {
    /// The plan must not be registered as it stands.
    Refuse,
    /// The plan is allowed, but something about it is questionable.
    Warn,
}

/// One lint finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LintFinding {
    /// How serious the finding is.
    pub severity: LintSeverity,
    /// The task the finding is about.
    pub task: String,
    /// What is wrong.
    pub message: String,
    /// The rule that produced the finding.
    pub rule: String,
}

/// The specification lint for a plan.
///
/// The lint runs before the plan is registered. Two rules refuse a plan: an empty
/// directive, and a task that produces an artifact without saying what would make it
/// acceptable. Three rules warn: a vague directive, a duplicated directive, and a directive
/// that names a path that is not there.
pub fn lint_plan(tasks: &[PlanTask], workspace_root: Option<&Path>) -> Vec<LintFinding> {
    let mut findings = Vec::new();
    let mut titles: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for task in tasks {
        let title = task.title.trim();
        if title.is_empty() {
            findings.push(LintFinding {
                severity: LintSeverity::Refuse,
                task: task.id.clone(),
                message: "the directive is empty".into(),
                rule: "a task must say what it is for".into(),
            });
        } else {
            if title.len() < MIN_DIRECTIVE_CHARS {
                findings.push(LintFinding {
                    severity: LintSeverity::Warn,
                    task: task.id.clone(),
                    message: format!("the directive `{title}` is too short to be specific"),
                    rule: format!(
                        "a directive shorter than {MIN_DIRECTIVE_CHARS} characters is a placeholder"
                    ),
                });
            }
            titles
                .entry(title.to_lowercase())
                .or_default()
                .push(task.id.as_str());
        }
        if task
            .acceptance
            .as_deref()
            .map(|acceptance| acceptance.trim().is_empty())
            .unwrap_or(true)
        {
            findings.push(LintFinding {
                severity: LintSeverity::Refuse,
                task: task.id.clone(),
                message: "the task produces an artifact but declares no acceptance criteria".into(),
                rule: "a task that produces something must say what would make it acceptable"
                    .into(),
            });
        }
    }
    for (title, ids) in &titles {
        if ids.len() > 1 {
            findings.push(LintFinding {
                severity: LintSeverity::Warn,
                task: ids[0].to_string(),
                message: format!("{} tasks share the directive `{title}`", ids.len()),
                rule: "two tasks with the same directive are usually one task".into(),
            });
        }
    }
    if let Some(root) = workspace_root {
        for task in tasks {
            for path in mentioned_paths(&task.title) {
                if !root.join(&path).exists() {
                    findings.push(LintFinding {
                        severity: LintSeverity::Warn,
                        task: task.id.clone(),
                        message: format!(
                            "the directive names `{path}`, which is not in the workspace"
                        ),
                        rule: "a directive that names a path that is not there is probably stale"
                            .into(),
                    });
                }
            }
        }
    }
    findings
}

/// Whether the lint refuses the plan.
pub fn refuses(findings: &[LintFinding]) -> bool {
    findings
        .iter()
        .any(|finding| finding.severity == LintSeverity::Refuse)
}

/// The paths a directive names, if it names any.
fn mentioned_paths(text: &str) -> Vec<String> {
    let mut paths = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('/') {
        let tail = &rest[start..];
        let end = tail
            .find(|character: char| {
                character.is_whitespace() || character == ',' || character == ')'
            })
            .unwrap_or(tail.len());
        let candidate = tail[..end].trim_end_matches(['.', ':', ';']);
        if candidate.len() > 1 && !candidate.contains("://") {
            paths.push(candidate.to_string());
        }
        rest = &tail[end.min(tail.len())..];
        if rest.is_empty() {
            break;
        }
    }
    paths
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(id: &str, title: &str, depends_on: &[&str]) -> PlanTask {
        PlanTask {
            id: id.to_string(),
            title: title.to_string(),
            depends_on: depends_on.iter().map(|value| value.to_string()).collect(),
            role: Some("coder".to_string()),
            acceptance: Some("the tests pass".to_string()),
        }
    }

    #[test]
    fn the_projection_measures_the_critical_path_and_the_width() {
        let tasks = vec![
            task("a", "read the sources", &[]),
            task("b", "read the tests", &[]),
            task("c", "write the fix", &["a", "b"]),
        ];
        let projection = PlanProjection::of(&tasks).unwrap();
        assert_eq!(projection.task_count, 3);
        assert_eq!(projection.depth, 2);
        assert_eq!(projection.width, 2);
        assert_eq!(projection.steps, 2);
        assert_eq!(
            projection.critical_path.last().map(String::as_str),
            Some("c")
        );
        assert!((projection.speedup - 1.5).abs() < f64::EPSILON);
    }

    #[test]
    fn a_plan_with_a_cycle_is_refused() {
        let tasks = vec![
            task("a", "read the sources", &["b"]),
            task("b", "read the tests", &["a"]),
        ];
        assert!(PlanProjection::of(&tasks).is_err());
    }

    #[test]
    fn a_task_without_acceptance_criteria_refuses_the_plan() {
        let mut without = task("a", "read the sources", &[]);
        without.acceptance = None;
        let findings = lint_plan(&[without], None);
        assert!(refuses(&findings));
        assert!(findings
            .iter()
            .any(|finding| finding.rule.contains("acceptable")));
    }

    #[test]
    fn a_vague_directive_warns_but_does_not_refuse() {
        let mut vague = task("a", "fix", &[]);
        vague.title = "fix".into();
        let findings = lint_plan(&[vague], None);
        assert!(!refuses(&findings));
        assert!(findings
            .iter()
            .any(|finding| finding.severity == LintSeverity::Warn));
    }

    #[test]
    fn two_tasks_with_the_same_directive_warn() {
        let findings = lint_plan(
            &[
                task("a", "read the sources carefully", &[]),
                task("b", "read the sources carefully", &[]),
            ],
            None,
        );
        assert!(findings
            .iter()
            .any(|finding| finding.message.contains("share the directive")));
    }
}
